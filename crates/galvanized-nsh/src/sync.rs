//! Peer-to-peer sync over Iroh + Subduction, with Keyhive access control.
//!
//! This is the NSH-native port of `plugin-subduction`, without GPUI
//! dependencies. It creates an Iroh `Endpoint` and builds a Subduction
//! engine whose storage policy is `subduction_keyhive`'s `HivePolicy`
//! (permissive connect; fetch ≥ `Relay`; put = requestor ≥ `Relay`).
//! The same connection multiplexes two message arms via [`NshWireMessage`]:
//!
//! - `Sync` — the sedimentree sync protocol (content).
//! - `Keyhive` — the SUK keyhive-event protocol (delegations, revocations,
//!   CGKA ops, contact cards). Grants only take effect once the signed
//!   certificates reach the other side's hive over this arm.
//!
//! The SUK side runs [`KeyhiveProtocol`] over the local [`Hive`] through
//! upstream's `KeyhiveAccess` impl, with `MemoryKeyhiveStorage` behind the
//! same replace-later seam as `MemorySigner`/`MemoryStorage`.
//!
//! Exposed:
//!
//! - [`SyncHandle`] — the sync state (endpoint + engine + signer).
//! - [`ConnectionCard`] — a shareable card combining an Iroh endpoint
//!   address with a Keyhive contact card.
//!
//! The accept loop (incoming connections) runs in a detached NSH task.
//! Dialing is async and called from `spawn_detached`.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, anyhow};
use automerge::{Automerge, ChangeHash};
use data_encoding::BASE32_NOPAD;
use future_form::{FutureForm, Sendable};
use futures::{
    FutureExt, StreamExt,
    future::{AbortHandle, Abortable, BoxFuture},
};
use galvanized_store::{FsKeyhiveStorage, StoreBundle};
use iroh::{
    Endpoint, EndpointAddr, EndpointId, SecretKey, Watcher,
    endpoint::{Incoming, presets::N0},
    protocol::{AcceptError, ProtocolHandler},
};
// `connection.close()` takes the wire-error code type from iroh's quic
// stack; upstream exposes `noq` directly, so we import it here rather than
// leaning on a patched iroh fork.
use keyhive_codec::traits::{Decode as KcDecode, Encode as KcEncode};
use keyhive_core::principal::document::{DecryptError, id::DocumentId};
use keyhive_crypto::identifier::Identifier;
use keyline::power::Power;
use noq::VarInt;
use sedimentree_core::{
    blob::{Blob, BlobMeta},
    codec::{
        decode::Decode,
        encode::Encode,
        error::{DecodeError, InvalidSchema},
    },
    depth::CountLeadingZeroBytes,
    id::SedimentreeId,
    loose_commit::{LooseCommit, id::CommitId},
    sedimentree::Sedimentree,
};
use serde::{Deserialize, Serialize};
use subduction_core::{
    authenticated::Authenticated,
    connection::message::{
        MESSAGE_SCHEMA, SyncMessage, TryAsBatchSyncResponse, TryAsSubscribeRequest,
    },
    effects::config::Config,
    handler::{Handler, sync::SyncHandler},
    handshake::{self, audience::Audience},
    nonce_cache::NonceCache,
    peer::id::PeerId,
    remote_heads::{RemoteHeads, RemoteHeadsNotifier, RemoteHeadsObserver},
    spawn::Spawn,
    stored::{StoredEvent, StoredItem},
    subduction::{Subduction, builder::SubductionBuilder, error::ListenError},
    timeout::{TimedOut, call::CallTimeout},
    timestamp::TimestampSeconds,
    transport::message::MessageTransport,
};
use subduction_crypto::signer::memory::MemorySigner;
use subduction_crypto::verified_author::VerifiedAuthor;
use subduction_iroh::{client, handshake::IrohHandshake, tasks, transport::IrohTransport};
use subduction_keyhive::{
    KeyhiveMessage, KeyhivePeerId,
    change_id::ChangeId,
    handler::{KeyhiveHandler, PeerConnections},
    storage::StorageHash,
    wire::KEYHIVE_SCHEMA,
};
use subduction_redb_storage::RedbStorage;

use crate::conn_telemetry::ConnTracker;
use crate::decompose;
use crate::keyhive::{Hive, HivePolicy};

// ============================================================================
// Runtime glue (tokio-based, same as plugin-subduction)
// ============================================================================

/// Spawner backed by `tokio::spawn`.
#[derive(Debug, Clone, Copy, Default)]
struct NshSpawn;

impl Spawn<Sendable> for NshSpawn {
    fn spawn(&self, fut: BoxFuture<'static, ()>) -> AbortHandle {
        let (handle, reg) = AbortHandle::new_pair();
        tokio::spawn(Abortable::new(fut, reg));
        handle
    }
}

/// Timeout backed by `tokio::time::timeout`.
#[derive(Debug, Clone, Copy, Default)]
struct NshTimeout;

impl subduction_core::timeout::Timeout<Sendable> for NshTimeout {
    fn timeout<'a, T: 'a>(
        &'a self,
        dur: Duration,
        fut: BoxFuture<'a, T>,
    ) -> BoxFuture<'a, Result<T, TimedOut>> {
        let boxed = fut.boxed();
        Box::pin(async move { tokio::time::timeout(dur, boxed).await.map_err(|_| TimedOut) })
    }
}

// ============================================================================
// RemoteHeadsObserver: bridges subduction push notifications to NSH
// ============================================================================

/// A [`RemoteHeadsObserver`] that sends notifications through a
/// `tokio::sync::mpsc` channel. This bridges subduction's push-based
/// incremental sync (on a tokio thread) to NSH's reactive signal system
/// (on the engine thread).
///
/// When a remote peer pushes a `LooseCommit` / `Fragment`, the
/// `SyncHandler` stores it and calls `on_remote_heads()`. This observer
/// sends the `(SedimentreeId, RemoteHeads)` through the channel. An NSH
/// `spawn_detached` task receives it and updates the matching `DocHandle`.
#[derive(Clone)]
struct NshRemoteHeadsObserver {
    tx: tokio::sync::mpsc::Sender<(SedimentreeId, RemoteHeads)>,
}

impl std::fmt::Debug for NshRemoteHeadsObserver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NshRemoteHeadsObserver")
            .finish_non_exhaustive()
    }
}

impl RemoteHeadsObserver for NshRemoteHeadsObserver {
    fn on_remote_heads(&self, id: SedimentreeId, _peer: PeerId, heads: RemoteHeads) {
        let _ = self.tx.try_send((id, heads));
    }
}

// ============================================================================
// Wire enum: Subduction sync + SUK keyhive frames on one connection
// ============================================================================

/// Composed wire message for NSH: subduction sync frames and SUK keyhive
/// frames multiplexed over one physical connection. Decode dispatches on
/// the 4-byte schema header baked into each frame's own encoding
/// (`SUM\x00` from [`MESSAGE_SCHEMA`], `SUK\x01` from [`KEYHIVE_SCHEMA`]),
/// mirroring `subduction_cli::wire::CliWireMessage`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NshWireMessage {
    /// A sync-protocol message (`SUM\x00`).
    Sync(Box<SyncMessage>),
    /// A keyhive-protocol message (`SUK\x01`).
    Keyhive(KeyhiveMessage),
}

impl From<SyncMessage> for NshWireMessage {
    fn from(msg: SyncMessage) -> Self {
        Self::Sync(Box::new(msg))
    }
}

impl From<KeyhiveMessage> for NshWireMessage {
    fn from(msg: KeyhiveMessage) -> Self {
        Self::Keyhive(msg)
    }
}

impl Encode for NshWireMessage {
    fn encode(&self) -> Vec<u8> {
        match self {
            Self::Sync(msg) => msg.encode(),
            Self::Keyhive(msg) => msg.encode(),
        }
    }

    fn encoded_size(&self) -> usize {
        match self {
            Self::Sync(msg) => msg.encoded_size(),
            Self::Keyhive(msg) => msg.encoded_size(),
        }
    }
}

impl Decode for NshWireMessage {
    const MIN_SIZE: usize = 8; // schema(4) + total_size(4)

    fn try_decode(buf: &[u8]) -> Result<Self, DecodeError> {
        if buf.len() < 4 {
            return Err(DecodeError::MessageTooShort {
                type_name: "NshWireMessage schema",
                need: 4,
                have: buf.len(),
            });
        }

        let schema: [u8; 4] =
            buf.get(0..4)
                .and_then(|s| s.try_into().ok())
                .ok_or(DecodeError::MessageTooShort {
                    type_name: "NshWireMessage schema",
                    need: 4,
                    have: buf.len(),
                })?;

        match schema {
            MESSAGE_SCHEMA => SyncMessage::try_decode(buf).map(|m| Self::Sync(Box::new(m))),
            KEYHIVE_SCHEMA => KeyhiveMessage::try_decode(buf).map(Self::Keyhive),
            _ => Err(InvalidSchema {
                expected: MESSAGE_SCHEMA,
                got: schema,
            }
            .into()),
        }
    }
}

impl TryAsBatchSyncResponse for NshWireMessage {
    fn try_as_batch_sync_response(
        &self,
    ) -> Option<&subduction_core::connection::message::BatchSyncResponse> {
        match self {
            Self::Sync(sync) => sync.try_as_batch_sync_response(),
            Self::Keyhive(_) => None,
        }
    }
}

impl TryAsSubscribeRequest for NshWireMessage {
    fn try_as_subscribe_request(&self) -> Option<SedimentreeId> {
        match self {
            Self::Sync(sync) => sync.try_as_subscribe_request(),
            Self::Keyhive(_) => None,
        }
    }
}

// ============================================================================
// Engine types + composite handler
// ============================================================================

type NshStore = RedbStorage;
type NshEffects = Config<NshStore, HivePolicy, MemorySigner, NshTimeout, NshSpawn>;
type NshConn = MessageTransport<IrohTransport>;
type NshSyncHandler =
    SyncHandler<Sendable, NshEffects, NshConn, CountLeadingZeroBytes, NshRemoteHeadsObserver>;
type NshKeyhiveProtocol = subduction_keyhive::protocol::KeyhiveProtocol<
    Hive,
    PeerConnections<NshConn, Sendable>,
    FsKeyhiveStorage,
    Sendable,
>;
type NshKeyhiveHandler = KeyhiveHandler<Sendable, Hive, FsKeyhiveStorage, NshConn>;

/// Errors from the composite handler: conversion of the sync arm's
/// [`ListenError`] (typed to `SyncMessage`) into the wire-typed one;
/// the keyhive arm's errors are logged and swallowed (non-fatal) like the
/// CLI does.
type NshListenError = ListenError<Sendable, NshStore, NshConn, NshWireMessage>;

/// The concrete Subduction engine instance.
///
/// The handler is [`NshHandler`]; the policy inside [`NshEffects`] is the
/// upstream Keyhive policy over the local [`Hive`].
pub type NshSubduction =
    Subduction<'static, Sendable, NshEffects, NshConn, NshHandler, CountLeadingZeroBytes>;

/// Message handler that dispatches subduction sync traffic to the
/// [`SyncHandler`] and SUK keyhive frames to subduction_keyhive's
/// [`KeyhiveHandler`], over [`NshWireMessage`].
struct NshHandler {
    sync: Arc<NshSyncHandler>,
    keyhive: NshKeyhiveHandler,
}

impl std::fmt::Debug for NshHandler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NshHandler").finish_non_exhaustive()
    }
}

/// Convert the sync arm's `SyncMessage`-typed [`ListenError`] into the
/// wire-typed one (all storage/conn error payloads are message-agnostic).
fn map_sync_listen_error(
    err: ListenError<Sendable, NshStore, NshConn, SyncMessage>,
) -> NshListenError {
    match err {
        ListenError::IoError(io_err) => ListenError::IoError(match io_err {
            subduction_core::subduction::error::IoError::Storage(e) => {
                subduction_core::subduction::error::IoError::Storage(e)
            }
            subduction_core::subduction::error::IoError::StorageInterrupted => {
                subduction_core::subduction::error::IoError::StorageInterrupted
            }
            subduction_core::subduction::error::IoError::Load(error) => {
                subduction_core::subduction::error::IoError::Load(error)
            }
            subduction_core::subduction::error::IoError::ConnSend(e) => {
                subduction_core::subduction::error::IoError::ConnSend(e)
            }
            subduction_core::subduction::error::IoError::ConnRecv(e) => {
                subduction_core::subduction::error::IoError::ConnRecv(e)
            }
            subduction_core::subduction::error::IoError::ConnCall(e) => {
                subduction_core::subduction::error::IoError::ConnCall(e)
            }
            subduction_core::subduction::error::IoError::BlobMismatch(e) => {
                subduction_core::subduction::error::IoError::BlobMismatch(e)
            }
        }),
        ListenError::TrySendError => ListenError::TrySendError,
    }
}

impl Handler<Sendable, NshConn> for NshHandler {
    type Message = NshWireMessage;
    type HandlerError = NshListenError;

    fn handle<'a>(
        &'a self,
        conn: &'a Authenticated<NshConn, Sendable>,
        message: NshWireMessage,
    ) -> <Sendable as FutureForm>::Future<'a, Result<(), Self::HandlerError>> {
        Box::pin(async move {
            match message {
                NshWireMessage::Sync(sync_msg) => {
                    Handler::<Sendable, NshConn>::handle(self.sync.as_ref(), conn, *sync_msg)
                        .await
                        .map_err(map_sync_listen_error)
                }
                NshWireMessage::Keyhive(keyhive_msg) => {
                    if let Err(e) =
                        Handler::<Sendable, NshConn>::handle(&self.keyhive, conn, keyhive_msg).await
                    {
                        tracing::error!(error = %e, "keyhive handler error (non-fatal)");
                    }
                    Ok(())
                }
            }
        })
    }

    fn on_peer_disconnect(&self, peer: PeerId) -> <Sendable as FutureForm>::Future<'_, ()> {
        Box::pin(async move {
            Handler::<Sendable, NshConn>::on_peer_disconnect(self.sync.as_ref(), peer).await;
            Handler::<Sendable, NshConn>::on_peer_disconnect(&self.keyhive, peer).await;
        })
    }
}

impl RemoteHeadsNotifier for NshHandler {
    fn notify_remote_heads(&self, id: SedimentreeId, peer: PeerId, heads: RemoteHeads) {
        RemoteHeadsNotifier::notify_remote_heads(self.sync.as_ref(), id, peer, heads);
    }
}

/// Build the Subduction engine: upstream Keyhive policy, and a composite
/// handler wrapping the default [`SyncHandler`] plus the SUK
/// [`KeyhiveHandler`]. Returns the engine and the keyhive handler (for
/// peer registration and periodic sync).
fn build_engine(
    signer: MemorySigner,
    hive: Hive,
    observer: NshRemoteHeadsObserver,
    sedimentree: NshStore,
    protocol: Arc<NshKeyhiveProtocol>,
) -> Result<(Arc<NshSubduction>, NshKeyhiveHandler)> {
    let policy = HivePolicy::new(hive);

    let (subduction, listener, manager, keyhive_handler) = SubductionBuilder::new()
        .signer(signer)
        .storage(sedimentree, Arc::new(policy))
        .spawner(NshSpawn)
        .timer(NshTimeout)
        .heads_observer(observer)
        .build_composed::<Sendable, NshConn, _, _>(|sync_handler| {
            let keyhive_handler =
                NshKeyhiveHandler::new(Arc::clone(&protocol), sync_handler.connections(), ());
            let handler = Arc::new(NshHandler {
                sync: Arc::clone(&sync_handler),
                keyhive: keyhive_handler.clone(),
            });
            (handler, keyhive_handler)
        });

    tokio::spawn(listener);
    tokio::spawn(manager);
    Ok((subduction, keyhive_handler))
}

// ============================================================================
// Protocol handler (accepts incoming subduction connections)
// ============================================================================

const HANDSHAKE_MAX_DRIFT: Duration = Duration::from_secs(60);
/// Cadence for the periodic SUK sync/cache-refresh task (per Q5-a: mirror
/// the CLI's 2s cache refresh and drive convergence).
const KEYHIVE_SYNC_INTERVAL: Duration = Duration::from_secs(2);

/// A remote event batch over this many events is written as one archive
/// in the SUK event storage instead of one file per event (Q2's
/// FsKeyhiveStorage copy was wired without it; a membership-heavy spell
/// would otherwise litter the store). The same hash the compaction folds
/// older archives and processed events into.
const KEYHIVE_ARCHIVE_THRESHOLD: usize = 24;
/// The `StorageHash` both the batch archive above and the periodic
/// compaction below write under: one stable file name, re-read by the
/// next boot's `ingest_from_storage`.
const KEYHIVE_ARCHIVE_STORAGE: StorageHash =
    StorageHash::new(*b"galvanized/keyhive-archive/v0\0\0\0");
/// Compaction cadence for the SUK event storage: exports the live
/// keyhive as one archive and removes the processed events. Runs beside
/// `ingest_from_storage` (startup), on this period after that.
const KEYHIVE_COMPACT_INTERVAL: Duration = Duration::from_secs(60);

/// How long `fetch_document` collects commit items before rendering.
/// `initial_load_complete` on the load stream is crate-private upstream, so
/// the window is the deadline; peers still finish their rounds later (the
/// heads observer re-renders on push).
const MATERIALIZE_COLLECT_WINDOW: Duration = Duration::from_secs(5);

/// Safety bound for the local materialization ([`CollectMode::Local`]):
/// the `StorageChecked` scan marker ends the collection, so this watchdog
/// only guards against a stream that never emits it. Local scans are
/// disk-speed and finish long before this.
const MATERIALIZE_LOCAL_WATCHDOG: Duration = Duration::from_secs(30);

/// How the shared materialization's collect loop ends. The same read-time
/// pipeline (filter → decrypt → causal render, tickets 006 + 007) runs for
/// live peer fetches and local sweeps; only the end condition differs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CollectMode {
    /// A live fetch: collect up to `MATERIALIZE_COLLECT_WINDOW`; break
    /// early once the local scan AND a peer round have both completed.
    Live,
    /// Local disk materialization (startup sweep): every on-disk item
    /// precedes the `StorageChecked` scan marker (`load_and_watch`'s
    /// contract), so stop there — no peer round, no collect window.
    Local,
}

// ============================================================================
// Peer connection state + the introduction gate
// ============================================================================

/// A peer's connection state, as shown in the address book.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnState {
    /// A dial is in flight.
    Connecting,
    /// The subduction handshake succeeded and the session transports are up.
    Connected,
    /// Not connected now (never connected, or the session transport ended).
    Disconnected,
}

/// A connection whose peer awaits an address-book decision.
///
/// The subduction handshake has already proven the dialing peer controls
/// the Keyhive identity it claimed, and the session is up (data access
/// stays gated by the Keyhive policy). The reply says whether the peer
/// joins the address book: `true` registers it; `false` closes the
/// connection with nothing registered.
#[derive(Debug)]
pub struct InviteRequest {
    /// The dialing peer's Keyhive identity, as hex.
    pub peer_id: String,
    /// The user's decision for this connection: `true` keeps the session
    /// and the peer joins the address book; `false` closes it.
    pub reply: tokio::sync::oneshot::Sender<bool>,
}

/// Iroh `ProtocolHandler` that accepts Subduction connections.
struct SubductionHandler {
    subduction: Arc<NshSubduction>,
    signer: MemorySigner,
    nonce_cache: Arc<NonceCache>,
    peer_id: PeerId,
    discovery_audience: Option<Audience>,
    keyhive: NshKeyhiveHandler,
    /// Notifies the UI when an incoming connection is accepted.
    on_connected: tokio::sync::mpsc::Sender<String>,
    /// Notifies the UI when a peer's session transport ends.
    on_disconnected: tokio::sync::mpsc::Sender<String>,
    /// The introduction gate: every accepted connection asks the UI
    /// whether the dialer may join the address book.
    on_invite: tokio::sync::mpsc::Sender<InviteRequest>,
    /// The wire-telemetry registry: accepted connections register here
    /// with the identity the handshake verified.
    tracker: Arc<ConnTracker>,
}

impl std::fmt::Debug for SubductionHandler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SubductionHandler")
            .field("peer_id", &self.peer_id)
            .finish_non_exhaustive()
    }
}

impl SubductionHandler {
    fn new(
        subduction: Arc<NshSubduction>,
        signer: MemorySigner,
        keyhive: NshKeyhiveHandler,
        on_connected: tokio::sync::mpsc::Sender<String>,
        on_disconnected: tokio::sync::mpsc::Sender<String>,
        on_invite: tokio::sync::mpsc::Sender<InviteRequest>,
        tracker: Arc<ConnTracker>,
    ) -> Self {
        let peer_id = PeerId::from(signer.verifying_key());
        Self {
            subduction,
            signer,
            nonce_cache: Arc::new(NonceCache::default()),
            peer_id,
            discovery_audience: Some(Audience::discover(b"galvanized-nsh")),
            keyhive,
            on_connected,
            on_disconnected,
            on_invite,
            tracker,
        }
    }

    /// Register the (already added) connection's peer with the SUK protocol
    /// and poke a sync round toward it, so certificates start flowing as
    /// soon as peer A accepts peer B (or vice versa). Errors are logged,
    /// never fatal: convergence is retried by the periodic task.
    fn register_keyhive_peer(&self, peer_id: PeerId) {
        let keyhive = self.keyhive.clone();
        tokio::spawn(async move {
            keyhive.add_peer(peer_id).await;
            let kh_peer = KeyhivePeerId::from_bytes(*peer_id.as_bytes());
            if let Err(e) = keyhive.protocol().sync_keyhive(Some(&kh_peer)).await {
                tracing::warn!(error = %e, "suk: initial sync request failed");
            }
        });
    }
}

impl ProtocolHandler for SubductionHandler {
    async fn accept(&self, connection: iroh::endpoint::Connection) -> Result<(), AcceptError> {
        tracing::info!(remote = %connection.remote_id(), "subduction: accept() called, opening bi stream");
        let (send_stream, recv_stream) = connection.accept_bi().await.map_err(|e| {
            tracing::error!(?e, "subduction: failed to accept bi stream");
            AcceptError::from_err(e)
        })?;
        tracing::info!("subduction: bi stream opened, starting handshake::respond");
        let now = TimestampSeconds::now();
        let connection_for_closure = connection.clone();

        let (authenticated, (listener_task, sender_task)) =
            handshake::respond::<Sendable, _, _, _, _>(
                IrohHandshake::new(send_stream, recv_stream),
                move |iroh_handshake, peer_id| {
                    let (send_stream, recv_stream) = iroh_handshake.into_parts();
                    let (conn, outbound_rx) =
                        IrohTransport::new(peer_id, connection_for_closure.clone());
                    let listener_conn = conn.clone();
                    let listener_task = Box::pin(tasks::listener_task(listener_conn, recv_stream));
                    let sender_task = Box::pin(tasks::sender_task(send_stream, outbound_rx));
                    (conn, (listener_task, sender_task))
                },
                &self.signer,
                self.nonce_cache.as_ref(),
                self.peer_id,
                self.discovery_audience,
                now,
                HANDSHAKE_MAX_DRIFT,
            )
            .await
            .map_err(|e| {
                tracing::error!(?e, "subduction: handshake::respond failed");
                AcceptError::from_err(e)
            })?;

        tracing::info!("subduction: handshake::respond succeeded");
        // Introduction consent: the handshake has proven the dialing peer
        // controls the Keyhive identity it claimed, and the session starts
        // right away — connect is permissive by ruling, and document
        // access is gated by the Keyhive policy on every fetch/put. The
        // UI decides asynchronously whether this peer joins the address
        // book; a decline closes the connection from here. Holding the
        // transport back while a human reads the prompt would let the
        // QUIC connection idle out and leave both peers grey.
        let peer_id = authenticated.peer_id();
        let peer_hex = peer_id.to_string();
        let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
        if let Err(e) = self.on_invite.try_send(InviteRequest {
            peer_id: peer_hex.clone(),
            reply: reply_tx,
        }) {
            tracing::error!(peer_hex, ?e, "subduction: invite notice unreachable");
            return Err(AcceptError::from_err(std::io::Error::other(
                "invite notice unreachable",
            )));
        }
        {
            let connection = connection.clone();
            tokio::spawn(async move {
                match reply_rx.await {
                    Ok(true) => {}
                    Ok(false) => {
                        tracing::info!(peer_hex, "subduction: contact invite declined; closing");
                        connection.close(VarInt::from_u32(0), b"contact invite declined");
                    }
                    Err(_) => {
                        tracing::warn!(peer_hex, "subduction: invite answer dropped; closing");
                        connection.close(VarInt::from_u32(0), b"invite answer dropped");
                    }
                }
            });
        }

        tracing::info!("subduction: spawning session tasks");
        // Register the wire telemetry first: the handshake proves the
        // dialer's Keyhive identity, so the row is attributed from birth.
        self.tracker.register(
            connection.clone(),
            subduction_iroh::ALPN,
            Some(hex::encode(peer_id.as_bytes())),
        );
        let listener = tokio::spawn(listener_task);
        tokio::spawn(sender_task);

        // The inbound transport task spans the session: when it ends, the
        // peer's subduction transport is gone. Await it so the UI can turn
        // the peer's status indicator off.
        let on_disconnected = self.on_disconnected.clone();
        tokio::spawn(async move {
            let _ = listener.await;
            let _ = on_disconnected.try_send(peer_id.to_string());
        });

        let auth = authenticated.map(MessageTransport::new);
        self.subduction.add_connection(auth).await.map_err(|e| {
            tracing::error!(?e, "subduction: add_connection failed");
            AcceptError::from_err(e)
        })?;

        tracing::info!(peer_id = %peer_id, "subduction: incoming connection accepted");
        self.register_keyhive_peer(peer_id);
        let _ = self.on_connected.try_send(peer_id.to_string());
        Ok(())
    }

    async fn shutdown(&self) {}
}

// ============================================================================
// Connection Card
// ============================================================================

/// A shareable **ticket**: how to reach this peer (Iroh endpoint
/// addresses) plus who this peer is (their Keyhive identity). It is the
/// ONLY card — the peer's contact card (prekey material) travels live
/// over the `galvanized/contacts/0` protocol after consent, not inside
/// the ticket (ticket 003; the 2026-11-24 ruling).
///
/// Encoded as lowercase base32 for easy copy/paste, mirroring
/// `plugin-form`'s `FormTicket`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectionCard {
    /// The sender's Keyhive identity (hex-encoded 32-byte verifying key).
    pub keyhive_id: String,
    /// Iroh endpoint addresses for reaching this peer.
    pub endpoints: Vec<EndpointAddr>,
}

impl ConnectionCard {
    /// Decode from base32.
    pub fn from_str(s: &str) -> Result<Self> {
        let bytes = BASE32_NOPAD
            .decode(s.to_ascii_uppercase().as_bytes())
            .map_err(|e| anyhow!("invalid base32: {e}"))?;
        serde_json::from_slice(&bytes).map_err(|e| anyhow!("invalid connection card: {e}"))
    }
}

impl std::fmt::Display for ConnectionCard {
    /// Encode as lowercase base32.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let bytes = serde_json::to_vec(self).expect("serde_json::to_vec is infallible");
        let mut text = BASE32_NOPAD.encode(&bytes);
        text.make_ascii_lowercase();
        f.write_str(&text)
    }
}

impl std::str::FromStr for ConnectionCard {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_str(s)
    }
}

// ============================================================================
// SyncHandle: the NSH-native sync state
// ============================================================================

/// The peer-to-peer sync state: Iroh endpoint + Subduction engine.
///
/// Created via [`SyncHandle::create`] (async). The accept loop runs
/// in a detached task for the lifetime of the process.
#[derive(Clone)]
pub struct SyncHandle {
    endpoint: Endpoint,
    subduction: Arc<NshSubduction>,
    signer: MemorySigner,
    peer_id: PeerId,
    /// SUK protocol + handler, for peer registration and manual sync pokes.
    keyhive_protocol: Arc<NshKeyhiveProtocol>,
    keyhive: NshKeyhiveHandler,
    /// The local Keyhive, shared with the SUK protocol. Read-time
    /// materialization consults it for every commit's author (ticket 006)
    /// and for sealing/decrypting content (ticket 007).
    hive: Arc<async_lock::Mutex<Hive>>,
    /// Ciphertext commits whose keys hadn't arrived when collected (007).
    /// Parked by sedimentree id and retried on every subsequent fetch of
    /// that document — a later SUK key-arrival revives them.
    pending_ciphertexts: Arc<std::sync::Mutex<HashMap<SedimentreeId, Vec<decompose::RenderItem>>>>,
    /// The wire-telemetry registry this endpoint feeds (dial + accept).
    tracker: Arc<ConnTracker>,
    /// The mDNS address lookup when LAN discovery is on (ticket 003/013).
    /// Held so a runtime opt-in can attach it once; iroh's registry tracks
    /// services that were added this session.
    lan_discovery: Arc<std::sync::Mutex<Option<iroh_mdns_address_lookup::MdnsAddressLookup>>>,
    /// Endpoints currently discovered on the LAN (mDNS `Discovered` minus
    /// `Expired`), polled by the Settings screen's LAN-peers list.
    lan_peers: Arc<std::sync::Mutex<BTreeSet<EndpointId>>>,
}

impl SyncHandle {
    /// Create a new sync handle: Iroh endpoint + Subduction engine + SUK
    /// protocol over the Keyhive identity in `hive`, backed by the durable
    /// `StoreBundle` (ticket 008):
    ///
    /// - sedimentree commits/fragments/blobs → `RedbStorage` (Q1);
    /// - SUK archives/events → `FsKeyhiveStorage` (Q2);
    /// - keyhive state restored from the vault's archive snapshot by the
    ///   caller (`KeyhiveHandle::restore`) BEFORE this call, and from disk
    ///   via `ingest_from_storage()` here (Q2/Q3).
    ///
    /// Must be called from a tokio runtime context (NSH's `spawn` tasks
    /// enter one).
    ///
    /// The endpoint binds the secret the caller resolved from the vault
    /// (ticket 003 item C): the same "phone number" every session until the
    /// user rotates it. `on_peer_ticket` delivers a dialer's current line to
    /// the app on every contacts exchange, so the answering side of an
    /// introduction holds a redialable ticket too.
    pub async fn create(
        on_connected: tokio::sync::mpsc::Sender<String>,
        on_disconnected: tokio::sync::mpsc::Sender<String>,
        on_invite: tokio::sync::mpsc::Sender<InviteRequest>,
        on_peer_ticket: tokio::sync::mpsc::Sender<ConnectionCard>,
        signer_bytes: [u8; 32],
        endpoint_secret: [u8; 32],
        hive: crate::keyhive::Hive,
        stores: StoreBundle,
        lan_discovery: bool,
    ) -> Result<(
        Self,
        tokio::sync::mpsc::Receiver<(SedimentreeId, RemoteHeads)>,
    )> {
        let StoreBundle {
            root: _,
            sedimentree,
            keyhive,
        } = stores;
        tracing::info!("sync: creating Iroh endpoint");
        let secret_key = SecretKey::from_bytes(&endpoint_secret);
        let endpoint = Endpoint::builder(N0).secret_key(secret_key).bind().await?;
        tracing::info!(endpoint_id = %endpoint.id(), "sync: endpoint bound");
        // LAN discovery is OPT-IN (ticket 003/013, ruled 2026-12-13): the
        // mDNS lookup attaches only when the vault payload records the
        // opt-in, and the off state (nothing broadcast) is the boot default.
        let lan_discovery_handle: Arc<
            std::sync::Mutex<Option<iroh_mdns_address_lookup::MdnsAddressLookup>>,
        > = Arc::new(std::sync::Mutex::new(None));
        let lan_peers: Arc<std::sync::Mutex<BTreeSet<EndpointId>>> =
            Arc::new(std::sync::Mutex::new(BTreeSet::new()));
        if lan_discovery && let Err(e) = attach_lan_discovery(&endpoint, Arc::clone(&lan_peers)) {
            // Discovery failing is not fatal: relay + cards still work.
            tracing::warn!(error = %e, "sync: LAN discovery attach failed");
        }
        // Relay connectivity is NOT a boot gate: the engine, the durable
        // stores and the startup sweep all work without it, so unlocking
        // renders documents immediately; dialing needs the endpoint only
        // when the user dials (a detached task logs when online). One
        // tradeoff: a connection card generated in the first seconds may
        // miss the relay'd addresses until the endpoint is online.
        let online_endpoint = endpoint.clone();
        tokio::spawn(async move {
            online_endpoint.online().await;
            tracing::info!("sync: endpoint is online (relay connected)");
        });
        let signer = MemorySigner::from_bytes(&signer_bytes);
        // Wire telemetry: a tracker over this endpoint's live connections,
        // cross-checked (in debug builds) against the endpoint's own socket
        // counters. The 1s sampler task below publishes the readout.
        let tracker = Arc::new(ConnTracker::new(Some(endpoint.metrics().socket.clone())));
        tokio::spawn(Arc::clone(&tracker).run_sampler());
        // Channel for remote heads notifications (SyncHandler → NSH).
        let (heads_tx, heads_rx) = tokio::sync::mpsc::channel::<(SedimentreeId, RemoteHeads)>(32);
        let observer = NshRemoteHeadsObserver { tx: heads_tx };

        // The local KeyhivePeerId + contact card (KH frame) for the SUK
        // protocol. Generated once per handle; regeneration would rotate the
        // prekey mid-session, so this card is the stable one.
        let kh_peer_id = KeyhivePeerId::from_bytes(*hive.id().as_bytes());
        let contact_card = hive
            .generate_contact_card()
            .await
            .map_err(|e| anyhow!("contact card generation failed: {e}"))?
            .to_bytes();
        let hive_shared: Arc<async_lock::Mutex<Hive>> =
            Arc::new(async_lock::Mutex::new(hive.clone()));
        let protocol = Arc::new(
            NshKeyhiveProtocol::new(Arc::clone(&hive_shared), keyhive, kh_peer_id, contact_card)
                // A remote batch over the threshold writes one archive file
                // instead of one file per event, and the compaction task below
                // keeps consolidating archives + processed events into it. Both
                // write the same stable `StorageHash` the next boot re-reads.
                .with_archive_threshold(KEYHIVE_ARCHIVE_THRESHOLD, KEYHIVE_ARCHIVE_STORAGE),
        );

        // Restore the SUK event history from disk BEFORE the engine builds
        // (ticket 008 Q2): archives first, then events; undecodable entries
        // are logged and skipped upstream.
        if let Err(e) = protocol.ingest_from_storage().await {
            tracing::warn!(error = %e, "sync: keyhive ingest_from_storage failed");
        }

        let (subduction, keyhive_handler) = build_engine(
            signer.clone(),
            hive.clone(),
            observer,
            sedimentree,
            Arc::clone(&protocol),
        )?;
        let peer_id = PeerId::from(signer.verifying_key());

        // The ALPNs this endpoint serves: subduction sync, and the
        // contacts key-exchange protocol, composed on one endpoint.
        endpoint.set_alpns(vec![
            subduction_iroh::ALPN.to_vec(),
            crate::contacts::ALPN.to_vec(),
        ]);

        // Run the accept loop in a detached task, routing by ALPN.
        let handler = Arc::new(SubductionHandler::new(
            subduction.clone(),
            signer.clone(),
            keyhive_handler.clone(),
            on_connected,
            on_disconnected.clone(),
            on_invite,
            Arc::clone(&tracker),
        ));
        let contacts_handler = Arc::new(crate::contacts::CardResponder {
            endpoint: endpoint.clone(),
            hive: hive.clone(),
            peer_tickets: on_peer_ticket,
            tracker: Arc::clone(&tracker),
        });
        let accept_endpoint = endpoint.clone();
        tokio::spawn(async move {
            while let Some(incoming) = accept_endpoint.accept().await {
                let handler = handler.clone();
                let contacts_handler = contacts_handler.clone();
                tokio::spawn(async move {
                    match handle_incoming(incoming, handler, contacts_handler).await {
                        Ok(()) => {}
                        Err(e) => tracing::warn!(?e, "subduction accept error"),
                    }
                });
            }
        });

        // Periodic SUK sync: refresh the per-pair event cache and send sync
        // requests to every registered peer (Q5-a). Convergence is
        // asynchronous; grants only take effect once they arrive.
        let sync_protocol = Arc::clone(&protocol);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(KEYHIVE_SYNC_INTERVAL);
            tick.tick().await; // first tick fires immediately; skip it
            loop {
                tick.tick().await;
                if let Err(e) = sync_protocol.refresh_cache().await {
                    tracing::warn!(error = %e, "suk: cache refresh failed");
                }
                if let Err(e) = sync_protocol.sync_keyhive(None).await {
                    tracing::warn!(error = %e, "suk: periodic sync failed");
                }
            }
        });

        // Periodic SUK storage compaction (Q2): fold the processed events
        // and older archives into the archive the batch threshold writes,
        // so the event store stays small. `ingest_from_storage` above read
        // whatever this has written at boot.
        let compact_protocol = Arc::clone(&protocol);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(KEYHIVE_COMPACT_INTERVAL);
            tick.tick().await; // first tick fires immediately; skip it
            loop {
                tick.tick().await;
                if let Err(e) = compact_protocol.compact(KEYHIVE_ARCHIVE_STORAGE).await {
                    tracing::warn!(error = %e, "suk: storage compaction failed");
                }
            }
        });

        tracing::info!(peer_id = %peer_id, "subduction: sync handle created");
        Ok((
            Self {
                endpoint,
                subduction,
                signer,
                peer_id,
                keyhive_protocol: protocol,
                keyhive: keyhive_handler,
                hive: hive_shared,
                pending_ciphertexts: Arc::new(std::sync::Mutex::new(HashMap::new())),
                tracker,
                lan_discovery: lan_discovery_handle,
                lan_peers: Arc::clone(&lan_peers),
            },
            heads_rx,
        ))
    }

    /// This peer's Subduction peer ID.
    #[must_use]
    pub fn peer_id(&self) -> PeerId {
        self.peer_id
    }

    /// The ids of every sedimentree this node knows from durable storage —
    /// the startup materialization sweep's doc list (ticket 008 Q4).
    pub async fn sedimentree_ids(&self) -> Vec<SedimentreeId> {
        self.subduction.sedimentree_ids().await
    }

    /// The wire-telemetry registry this endpoint feeds: the dial and
    /// accept sites register live connections into it, and its sampler
    /// publishes the per-peer, per-ALPN readout on the watch the caller
    /// forwards into its UI state.
    #[must_use]
    pub fn telemetry(&self) -> Arc<ConnTracker> {
        Arc::clone(&self.tracker)
    }

    /// This peer's Iroh endpoint address (for the connection card).
    ///
    /// Includes relay URLs and direct addresses so remote peers can
    /// actually reach this endpoint.
    #[must_use]
    pub fn endpoint_addr(&self) -> EndpointAddr {
        endpoint_addr_of(&self.endpoint)
    }

    /// This endpoint's Iroh id — the public half of the endpoint secret,
    /// the "phone number" a peer dials (ticket 003 item C). Stable across
    /// restarts until the user rotates the secret; unrelated to the
    /// Keyhive identity, which rotating never touches.
    #[must_use]
    pub fn endpoint_id(&self) -> String {
        self.endpoint.id().to_string()
    }

    /// Dial a remote peer by Iroh endpoint address.
    ///
    /// Runs the Subduction handshake and returns the remote's
    /// verified `PeerId`.
    pub async fn dial(&self, addr: EndpointAddr) -> Result<PeerId> {
        tracing::info!(addr = ?addr, "sync: dial starting");
        // Use discovery audience: we know the endpoint but not the remote's
        // subduction peer ID (it's a separate key from the Iroh endpoint ID).
        // Both sides use the same service identifier so the audience matches.
        let audience = Audience::discover(b"galvanized-nsh");
        tracing::info!("sync: calling client::connect");
        let result = client::connect(&self.endpoint, addr, &self.signer, audience)
            .await
            .map_err(|e| {
                tracing::error!(?e, "sync: client::connect failed");
                e
            })?;
        tracing::info!("sync: client::connect succeeded, spawning tasks");
        tokio::spawn(result.listener_task);
        tokio::spawn(result.sender_task);

        let peer_id = result.authenticated.peer_id();
        // Wire telemetry: the transport wraps the QUIC connection, so the
        // `Authenticated` proof hands it over on the map — the row is
        // attributed from birth (the handshake verified `peer_id`).
        let auth = result.authenticated.map(|transport| {
            self.tracker.register(
                transport.quic_connection().clone(),
                subduction_iroh::ALPN,
                Some(hex::encode(peer_id.as_bytes())),
            );
            MessageTransport::new(transport)
        });
        self.subduction.add_connection(auth).await?;

        // Register the peer with SUK and poke a sync round, so certificates
        // (and any pending grants) start flowing immediately.
        self.register_keyhive_peer(peer_id).await;

        tracing::info!(peer_id = %peer_id, "subduction: dial complete");
        Ok(peer_id)
    }

    /// Publish an Automerge document to connected peers via subduction as
    /// **change-level commits, delta-only, E2EE-sealed** (tickets 004 + 007):
    ///
    /// - `since` empty (fresh doc): full history — one sealed block per
    ///   automerge change (`try_encrypt_content`, content ref = the change
    ///   hash, `pred_refs` = its deps); if the document has zero changes,
    ///   publish the **sealed anchor** instead (Q3: the anchor commit is
    ///   the document's seeded content head) so peers can fetch the
    ///   document before the first edit. Every published blob is
    ///   ciphertext; nothing is unsealed.
    /// - `since` = the publisher's last-published heads: only the changes
    ///   after them (nothing new → no-op), sealed identically.
    ///
    /// The `EncryptedContent` KHE bytes are the commit's blob; the commit
    /// head stays the automerge change hash (Q2 — refs name the plaintext
    /// version and are stable across re-encryption). On success, real
    /// content heads are recorded via `set_content_heads` (Q3) so
    /// revocation watermarks name actual commits. Publish-issued key
    /// rotation ops are recorded in the hive and gossip via SUK
    /// automatically.
    pub async fn publish_document(
        &self,
        doc: &Automerge,
        sed_id: SedimentreeId,
        since: &[ChangeHash],
    ) -> Result<()> {
        tracing::info!(?sed_id, "sync: publishing document (delta-only, sealed)");
        let doc_id = DocumentId::from(
            Identifier::from_bytes(*sed_id.as_bytes())
                .map_err(|e| anyhow!("sedimentree id is not a keyhive identifier: {e}"))?,
        );
        let (sedimentree, blobs) = if since.is_empty() {
            if doc.get_changes_meta(&[]).is_empty() {
                // Fresh, never-edited document: the SEALED anchor — every
                // published blob is ciphertext, including this one (007).
                self.seal_anchor(doc, sed_id).await?
            } else {
                self.decompose_sealed(doc, sed_id, doc_id, &[]).await?
            }
        } else {
            self.decompose_sealed(doc, sed_id, doc_id, since).await?
        };
        if blobs.is_empty() {
            tracing::info!(?sed_id, "sync: nothing new since last publish");
            return Ok(());
        }
        self.subduction
            .add_sedimentree(sed_id, sedimentree, blobs, CallTimeout::Uncapped)
            .await
            .map_err(|e| anyhow!("add_sedimentree error: {e}"))?;

        // Q3: record real content heads after success, so revocation
        // watermarks name actual commits. Skip when the publish was the
        // sealed ANCHOR: the document's seeded watermark (the anchor commit)
        // stands, and an empty set here would wipe it.
        let is_anchor_only = since.is_empty() && doc.get_changes_meta(&[]).is_empty();
        if !is_anchor_only {
            let heads = doc.get_heads();
            if let Err(e) = self
                .hive
                .lock()
                .await
                .set_content_heads(
                    doc_id,
                    heads.iter().map(|h| ChangeId::new(CommitId::new(h.0))),
                )
                .await
            {
                tracing::warn!(error = %e, ?sed_id, "sync: set_content_heads failed");
            }
        }
        tracing::info!("sync: document published");
        Ok(())
    }

    /// Seal the **empty-snapshot anchor**: the fresh document's `save()`
    /// bytes sealed under the document's CGKA group, with the content ref =
    /// the anchor commit id (blake3 of those same plaintext bytes — the id
    /// the create-flow seeded as the document's initial content head). This
    /// keeps "every published blob is ciphertext" uniform (007) while
    /// preserving the fetch-before-first-edit flow.
    async fn seal_anchor(
        &self,
        doc: &Automerge,
        sed_id: SedimentreeId,
    ) -> Result<(Sedimentree, Vec<Blob>)> {
        let doc_id = DocumentId::from(
            Identifier::from_bytes(*sed_id.as_bytes())
                .map_err(|e| anyhow!("sedimentree id is not a keyhive identifier: {e}"))?,
        );
        let plaintext = doc.save();
        let head = CommitId::new(*blake3::hash(&plaintext).as_bytes());
        let sealed = {
            let hive = self.hive.lock().await;
            hive.try_encrypt_content(doc_id, &ChangeId::new(head), &[], &plaintext)
                .await
                .map_err(|e| anyhow!("seal anchor failed: {e}"))?
        };
        let blob = Blob::new(KcEncode::encode(sealed.encrypted_content()).into_bytes());
        let meta = BlobMeta::new(&blob);
        let commit = LooseCommit::new(sed_id, head, BTreeSet::new(), meta)
            .map_err(|e| anyhow!("anchor loose commit error: {e}"))?;
        Ok((Sedimentree::new(vec![], vec![commit]), vec![blob]))
    }

    /// Seal each change after `since` into one encrypted block per change,
    /// producing the delta sedimentree. The blob is the ciphertext's KHE
    /// encoding; the commit head stays the automerge change hash (Q2).
    async fn decompose_sealed(
        &self,
        doc: &Automerge,
        sed_id: SedimentreeId,
        doc_id: DocumentId,
        since: &[ChangeHash],
    ) -> Result<(Sedimentree, Vec<Blob>)> {
        let mut commits = Vec::new();
        let mut blobs = Vec::new();
        for mut change in doc.get_changes(since) {
            let (commit, blob) = self.seal_change(doc_id, sed_id, &mut change).await?;
            commits.push(commit);
            blobs.push(blob);
        }
        Ok((Sedimentree::new(vec![], commits), blobs))
    }

    /// Seal ONE automerge change: content ref = the change hash, `pred_refs`
    /// = the change's deps, payload = the raw change chunk. The commit head
    /// and parents stay in the automerge domain (Q2). Key-rotation ops (if
    /// the write required one) are already recorded in the hive and gossip
    /// via SUK.
    async fn seal_change(
        &self,
        doc_id: DocumentId,
        sed_id: SedimentreeId,
        change: &mut automerge::Change,
    ) -> Result<(LooseCommit, Blob)> {
        let hash = change.hash();
        let pred_refs: Vec<ChangeId> = change
            .deps()
            .iter()
            .map(|h| ChangeId::new(CommitId::new(h.0)))
            .collect();
        let payload = change.bytes().to_vec();
        let sealed = {
            let hive = self.hive.lock().await;
            hive.try_encrypt_content(
                doc_id,
                &ChangeId::new(CommitId::new(hash.0)),
                &pred_refs,
                &payload,
            )
            .await
            .map_err(|e| anyhow!("seal failed for change {:?}: {e}", hash.0))?
        };
        if sealed.update_op().is_some() {
            tracing::info!(
                head = ?hash.0,
                "sync: seal rotated the CGKA key; rotation op rides SUK events"
            );
        }
        let encrypted = sealed.encrypted_content();
        let blob = Blob::new(KcEncode::encode(encrypted).into_bytes());
        let meta = BlobMeta::new(&blob);
        let parents: BTreeSet<CommitId> =
            change.deps().iter().map(|h| CommitId::new(h.0)).collect();
        let commit = LooseCommit::new(sed_id, CommitId::new(hash.0), parents, meta)
            .map_err(|e| anyhow!("loose commit error: {e}"))?;
        Ok((commit, blob))
    }

    /// Fetch a document from connected peers and reconstruct it with
    /// **read-time materialization** (tickets 006 + 007). Each stored item
    /// carries a SEALED change chunk: the transport filter (publisher ≥
    /// Edit) drops unauthorized ciphertext, then the local hive decrypts —
    /// ciphertext whose keys haven't arrived over SUK parks and retries on
    /// the next fetch. Decrypted chunks render causally (Kahn order; a
    /// stalled chunk takes its causal future with it).
    pub async fn fetch_document(&self, sed_id: SedimentreeId) -> Result<Option<Automerge>> {
        tracing::info!(?sed_id, "sync: fetching document (materialized)");
        // Poke the keyhive event sync first: grants (and the CGKA ops they
        // imply) that landed moments ago must be in the local keyline for
        // decrypt/render to work. Best-effort; the periodic sync task also
        // runs.
        if let Err(e) = self.keyhive_protocol.sync_keyhive(None).await {
            tracing::warn!(error = %e, "sync: keyhive event poke failed; continuing");
        }
        self.materialize(sed_id, CollectMode::Live).await
    }

    /// Materialize a document from LOCAL durable storage only — the startup
    /// sweep's primitive (immediate boot): no SUK poke, no peer-round wait,
    /// no collect window. `load_and_watch`'s local replay works without the
    /// network, and every on-disk item precedes the `StorageChecked` scan
    /// marker (upstream contract), which is the end of the collection.
    /// Documents render as fast as redb plus decrypt allow — seconds
    /// instead of the live fetch window.
    ///
    /// Ciphertext is filtered exactly as in a live fetch (author ≥ Edit;
    /// decrypt-or-park), so nothing renders that a live fetch wouldn't.
    pub async fn materialize_local(&self, sed_id: SedimentreeId) -> Result<Option<Automerge>> {
        tracing::info!(?sed_id, "sync: materializing local document");
        self.materialize(sed_id, CollectMode::Local).await
    }

    /// The shared materialization: collect SEALED items (parking
    /// undecryptable ciphertexts per [`CollectMode`]'s end condition), then
    /// render causally into an Automerge doc.
    async fn materialize(
        &self,
        sed_id: SedimentreeId,
        collect: CollectMode,
    ) -> Result<Option<Automerge>> {
        let doc_id = DocumentId::from(
            Identifier::from_bytes(*sed_id.as_bytes())
                .map_err(|e| anyhow!("sedimentree id is not a keyhive identifier: {e}"))?,
        );
        let mut updates = self.subduction.load_and_watch(sed_id);
        let started = std::time::Instant::now();
        let mut items: Vec<decompose::RenderItem> = Vec::new();
        let mut scan_checked = false;
        let mut peer_round_done = false;

        // Retry parked ciphertexts first: keys may have arrived over SUK
        // since the last fetch.
        let parked = self
            .pending_ciphertexts
            .lock()
            .expect("pending ciphertexts mutex")
            .remove(&sed_id)
            .unwrap_or_default();
        for ciphertext in parked {
            if let Some(render_item) = self.decrypt_render_item(&doc_id, sed_id, ciphertext).await {
                items.push(render_item);
            }
        }

        loop {
            let remaining = match collect {
                CollectMode::Live => MATERIALIZE_COLLECT_WINDOW.saturating_sub(started.elapsed()),
                CollectMode::Local => MATERIALIZE_LOCAL_WATCHDOG.saturating_sub(started.elapsed()),
            };
            if remaining.is_zero() {
                if collect == CollectMode::Local {
                    tracing::warn!(
                        ?sed_id,
                        "sync: local materialization watchdog elapsed; rendering what we have"
                    );
                } else {
                    tracing::info!(?sed_id, "sync: materialization collect window elapsed");
                }
                break;
            }
            let event = match tokio::time::timeout(remaining, updates.next()).await {
                Ok(event) => event,
                Err(_) => {
                    if collect == CollectMode::Local {
                        tracing::warn!(
                            ?sed_id,
                            "sync: local materialization watchdog elapsed; rendering what we have"
                        );
                    } else {
                        tracing::info!(?sed_id, "sync: materialization collect window elapsed");
                    }
                    break;
                }
            };

            match event {
                Some(Ok(StoredEvent::Item(StoredItem::Commit(item)))) => {
                    // Level-0: one SEALED automerge change per item (007).
                    // Transport filter (006) first, then decrypt; a
                    // ciphertext whose keys haven't arrived parks for retry.
                    if self
                        .authorize_render(&item.verified_author(), item.blob(), &doc_id, "commit")
                        .await
                        .is_none()
                    {
                        continue;
                    }
                    let ciphertext = decompose::RenderItem {
                        blob: item.blob().clone(),
                        head: item.payload().head(),
                        parents: item.payload().parents().clone(),
                    };
                    if let Some(render_item) =
                        self.decrypt_render_item(&doc_id, sed_id, ciphertext).await
                    {
                        items.push(render_item);
                    }
                }
                Some(Ok(StoredEvent::Item(StoredItem::Fragment(item)))) => {
                    // Level-1+: bundled spans. Kept in sync for bandwidth
                    // dedup; rendering reads change-level (level-0) items.
                    tracing::debug!(
                        head = ?item.payload().head(),
                        "sync: received bundle fragment (not used for rendering)"
                    );
                }
                Some(Ok(StoredEvent::RescanRequired)) => items.clear(),
                Some(Ok(StoredEvent::StorageChecked)) => {
                    if collect == CollectMode::Local {
                        break; // Every on-disk item has been collected.
                    }
                    scan_checked = true;
                    if scan_checked && peer_round_done {
                        break;
                    }
                }
                Some(Ok(StoredEvent::PeerSynced { .. })) => {
                    peer_round_done = true;
                    if scan_checked && peer_round_done {
                        break;
                    }
                }
                Some(Err(e)) => {
                    tracing::warn!(error = %e, ?sed_id, "sync: load stream error; rendering what we have");
                    break;
                }
                None => {
                    tracing::warn!(?sed_id, "sync: stream ended; rendering what we have");
                    break;
                }
            }
        }
        drop(updates); // cancels this observation scope; subscriptions persist node-side

        if items.is_empty() {
            tracing::info!(?sed_id, "sync: no authorized commits to render");
            return Ok(None);
        }
        let Some(doc) = decompose::render(&items) else {
            tracing::info!(
                ?sed_id,
                "sync: authorized set rendered nothing (all stalls)"
            );
            return Ok(None);
        };
        tracing::info!(?sed_id, "sync: materialized document rendered");
        Ok(Some(doc))
    }

    /// Pass a commit/fragment blob through the render filter: the author
    /// must hold at least [`Power::Edit`] on the local hive. Returns the
    /// blob to render, or `None` (with a warn) when the author lacks Edit.
    async fn authorize_render(
        &self,
        author: &VerifiedAuthor,
        blob: &Blob,
        doc: &DocumentId,
        kind: &str,
    ) -> Option<Blob> {
        render_filter(&*self.hive.lock().await, author, blob, doc, kind).await
    }

    /// [`fetch_document`](Self::fetch_document) with retries (Q5-a:
    /// convergence is asynchronous — the grant's certificates may still be
    /// in flight when the first fetch fires).
    pub async fn fetch_document_with_retry(
        &self,
        sed_id: SedimentreeId,
        attempts: usize,
        delay: Duration,
    ) -> Result<Option<Automerge>> {
        for attempt in 0..attempts {
            match self.fetch_document(sed_id).await {
                Ok(Some(doc)) => return Ok(Some(doc)),
                Ok(None) if attempt + 1 < attempts => {
                    tracing::info!(
                        attempt = attempt + 1,
                        ?sed_id,
                        "sync: not found yet; retrying after delay (suk may still be converging)"
                    );
                    tokio::time::sleep(delay).await;
                }
                other => return other,
            }
        }
        Ok(None)
    }

    /// Build this peer's ticket: the Keyhive identity this peer controls,
    /// plus the Iroh endpoint to reach it on. The ONLY card (ticket 003).
    #[must_use]
    pub fn connection_card(&self) -> ConnectionCard {
        ConnectionCard {
            keyhive_id: hex::encode(self.peer_id.as_bytes()),
            endpoints: vec![self.endpoint_addr()],
        }
    }

    /// Dial a remote peer from their ticket, verifying the handshake's
    /// identity against the ticket's claim.
    ///
    /// The subduction handshake proves the remote controls the signing
    /// key of the `PeerId` they answer with; comparing it with the
    /// ticket's claim binds the ticket to a live key before the caller
    /// registers the ticket's identity.
    ///
    /// After the verified dial, the contacts protocol exchanges both
    /// sides' keyhive contact cards AND current endpoint lines (dialer
    /// sends its card + line on a second connection, the dialed peer
    /// answers with its own) so both keyhives know both peers' prekey
    /// material and each side holds the other's current address. A dial
    /// made against a peer's stale card therefore returns their fresh
    /// line: the caller re-aims its stored ticket onto it (ticket 003
    /// item C). Exchange failures are logged, not fatal: the session is
    /// already live, and the exchange can succeed on a later dial.
    pub async fn connect_from_card(
        &self,
        card: &ConnectionCard,
    ) -> Result<(PeerId, Option<ConnectionCard>)> {
        // Dial the first available endpoint.
        let addr = card
            .endpoints
            .first()
            .ok_or_else(|| anyhow!("connection card has no endpoints"))?
            .clone();
        let verified = self.dial(addr).await?;
        if hex::encode(verified.as_bytes()) != card.keyhive_id {
            return Err(anyhow!(
                "connection card claims Keyhive identity {}, but the handshake verified {}",
                card.keyhive_id,
                hex::encode(verified.as_bytes())
            ));
        }

        // Introduction step 2: compose the contacts protocol.
        let peer_line = match self.exchange_cards(card).await {
            Ok(line) => line,
            Err(e) => {
                tracing::error!(
                    ?e,
                    "card exchange failed; document grants to this peer may fail until a later exchange succeeds"
                );
                None
            }
        };
        Ok((verified, peer_line))
    }

    /// The endpoint ids discovered on this LAN right now (ticket 003/013):
    /// mDNS `Discovered` minus `Expired`, as maintained by the
    /// [`MdnsAddressLookup`](iroh_mdns_address_lookup::MdnsAddressLookup)
    /// subscription task. Empty when LAN discovery is off.
    #[must_use]
    pub fn lan_peers(&self) -> Vec<EndpointId> {
        self.lan_peers
            .lock()
            .expect("lan_peers mutex poisoned")
            .iter()
            .copied()
            .collect()
    }

    /// Attach or detach the mDNS address lookup at runtime (ticket 003/013;
    /// opt-in ruled 2026-12-13). Turning it on attaches immediately.
    /// Turning it off CAN NOT detach this session: iroh's lookup registry
    /// supports adding services but not removing them, and clearing it
    /// would also drop the n0 pkarr/DNS lookups (whose publishers need the
    /// endpoint's secret and are built at bind time). So off persists and
    /// takes effect at the next launch — the same "applies next time you
    /// open Galvanized" contract as address rotation.
    /// The caller persists the opt-in (`record_lan_discovery` + a snapshot
    /// reseal) so the next boot binds accordingly.
    #[must_use]
    pub fn set_lan_discovery(&self, on: bool) -> LanDiscoveryChange {
        let mut slot = self
            .lan_discovery
            .lock()
            .expect("lan_discovery mutex poisoned");
        match (slot.is_some(), on) {
            (false, true) => {
                match attach_lan_discovery(&self.endpoint, Arc::clone(&self.lan_peers)) {
                    Ok(mdns) => {
                        *slot = Some(mdns);
                        LanDiscoveryChange::AttachedNow
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "sync: LAN discovery attach failed");
                        LanDiscoveryChange::AttachFailed
                    }
                }
            }
            (true, false) => {
                // The mDNS service stays until the endpoint is rebuilt at
                // the next launch; stop surfacing the LAN-peers list so the
                // UI reflects the user's choice.
                LanDiscoveryChange::StopsNextLaunch
            }
            _ => LanDiscoveryChange::Noop,
        }
    }

    /// Connect to an endpoint discovered on this LAN (ticket 003/013):
    /// run the Subduction handshake against `addr`, then the contacts
    /// exchange so both sides land in each other's directories with fresh
    /// tickets. The handshake cryptographically verifies the peer, so the
    /// synthetic card built afterwards carries the *verified* Keyhive
    /// identity — the same shape `connect_from_card` returns.
    pub async fn connect_discovered(
        &self,
        addr: EndpointAddr,
    ) -> Result<(PeerId, Option<ConnectionCard>)> {
        tracing::info!(addr = ?addr, "sync: dialing a LAN-discovered endpoint");
        let verified = self.dial(addr.clone()).await?;
        // The handshake verified the peer, so the card's identity claim is
        // true by construction; the exchange needs it to route both sides.
        let verified_card = ConnectionCard {
            keyhive_id: hex::encode(verified.as_bytes()),
            endpoints: vec![addr],
        };
        let peer_line = match self.exchange_cards(&verified_card).await {
            Ok(line) => line,
            Err(e) => {
                tracing::error!(
                    ?e,
                    "card exchange failed; document grants to this peer may fail until a later exchange succeeds"
                );
                None
            }
        };
        Ok((verified, peer_line))
    }

    /// Connect to an endpoint discovered on this LAN by its id string (the
    /// Settings screen's LAN-peers list): parse the id, then
    /// [`Self::connect_discovered`]. The mDNS lookup resolves the id to
    /// direct LAN addresses during the dial.
    ///
    /// # Errors
    /// Errors when `endpoint_id` does not parse, or the dial/exchange
    /// fails.
    pub async fn connect_lan_peer(
        &self,
        endpoint_id: &str,
    ) -> Result<(PeerId, Option<ConnectionCard>)> {
        let id: EndpointId = endpoint_id
            .parse()
            .map_err(|e| anyhow!("invalid endpoint id: {e}"))?;
        self.connect_discovered(EndpointAddr::new(id)).await
    }

    /// Runs the contacts-protocol exchange with the peer named by
    /// `card`, so this keyhive knows their prekey material and they learn
    /// this endpoint's current address (ticket 003 item C). Returns the
    /// peer's current endpoint line when they traded one back.
    async fn exchange_cards(&self, card: &ConnectionCard) -> Result<Option<ConnectionCard>> {
        let addr = card
            .endpoints
            .first()
            .ok_or_else(|| anyhow!("connection card has no endpoints"))?
            .clone();
        // Keyhive clones share state (Arc'd); lock only as long as the
        // clone takes, so the contacts exchange doesn't hold the UI out.
        let hive = self.hive.lock().await.clone();
        crate::contacts::exchange(
            &self.endpoint,
            &addr,
            &hive,
            &self.connection_card(),
            &self.tracker,
        )
        .await
        .map(Some)
        .map_err(|e| anyhow!(e.to_string()))
    }
}

impl SyncHandle {
    async fn register_keyhive_peer(&self, peer_id: PeerId) {
        self.keyhive.add_peer(peer_id).await;
        let kh_peer = KeyhivePeerId::from_bytes(*peer_id.as_bytes());
        if let Err(e) = self.keyhive_protocol.sync_keyhive(Some(&kh_peer)).await {
            tracing::warn!(error = %e, "suk: sync request after dial failed");
        }
    }
}

/// This endpoint's current Iroh address (relay + direct candidates), used
/// for connection cards: the SyncHandle's own ticket and the contacts
/// responder's reply line both ride it (ticket 003 item C).
pub(crate) fn endpoint_addr_of(endpoint: &Endpoint) -> EndpointAddr {
    let mut watcher = endpoint.watch_addr();
    let addr = watcher.get();
    tracing::info!(addr = ?addr, "sync: endpoint_addr");
    addr
}

/// What a runtime [`SyncHandle::set_lan_discovery`] call did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LanDiscoveryChange {
    /// The mDNS lookup attached this session; discovery is live now.
    AttachedNow,
    /// The service remains until the next launch rebuilds the endpoint
    /// (iroh's lookup registry cannot remove services); persisted off,
    /// so the advertisement stops at restart.
    StopsNextLaunch,
    /// Nothing to do — already in the requested state.
    Noop,
    /// Turning on failed (e.g. the network disallows multicast);
    /// discovery stays off this session.
    AttachFailed,
}

/// Build and attach the mDNS address lookup (ticket 003/013), and spawn
/// the subscription task that keeps `lan_peers` current (`Discovered`/
/// `Expired`). Returns the lookup handle so runtime opt-in can track it.
fn attach_lan_discovery(
    endpoint: &Endpoint,
    lan_peers: Arc<std::sync::Mutex<BTreeSet<EndpointId>>>,
) -> Result<iroh_mdns_address_lookup::MdnsAddressLookup> {
    // The CALLER owns the option-slot lock (`set_lan_discovery` or the boot
    // path) — this function must not re-lock it: std Mutex is not reentrant
    // and the runtime-on path self-deadlocked on exactly this (003/013).
    let mdns = iroh_mdns_address_lookup::MdnsAddressLookup::builder()
        .build(endpoint.id())
        .map_err(|e| anyhow!("mDNS lookup build failed: {e}"))?;
    endpoint.address_lookup()?.add(mdns.clone());

    // Keep the discovered set current for the Settings screen's LAN-peers
    // list; this task lives as long as the lookup handle does.
    let mdns_task = mdns.clone();
    tokio::spawn(async move {
        let mut events = mdns_task.subscribe().await;
        while let Some(event) = events.next().await {
            match event {
                iroh_mdns_address_lookup::DiscoveryEvent::Discovered { endpoint_info, .. } => {
                    let id = endpoint_info.endpoint_id;
                    tracing::info!(endpoint_id = %id, "mdns: peer discovered");
                    lan_peers
                        .lock()
                        .expect("lan_peers mutex poisoned")
                        .insert(id);
                }
                iroh_mdns_address_lookup::DiscoveryEvent::Expired { endpoint_id } => {
                    tracing::info!(endpoint_id = %endpoint_id, "mdns: peer expired");
                    lan_peers
                        .lock()
                        .expect("lan_peers mutex poisoned")
                        .remove(&endpoint_id);
                }
                _ => {}
            }
        }
    });
    Ok(mdns)
}

/// Handle an incoming Iroh connection: read its negotiated ALPN and
/// hand it to the right protocol, composed on this endpoint.
///
/// `on_accepting` only converts `Accepting` -> `Connection`; it does NOT
/// call `accept`. We must call `accept` ourselves to run the protocol's
/// exchange. Without this, the dialing side's challenge is never
/// answered and the connection is lost.
async fn handle_incoming(
    incoming: Incoming,
    subduction: Arc<SubductionHandler>,
    contacts: Arc<crate::contacts::CardResponder>,
) -> Result<()> {
    tracing::info!("incoming connection received");
    let mut accepting = incoming.accept().map_err(|e| {
        tracing::error!(?e, "incoming.accept() failed");
        anyhow!(e.to_string())
    })?;
    let alpn = accepting.alpn().await.map_err(|e| {
        tracing::error!(?e, "ALPN negotiation failed");
        anyhow!(e.to_string())
    })?;
    tracing::info!(alpn = ?alpn, "incoming connection routed");
    if alpn == Vec::from(crate::contacts::ALPN) {
        let connection = contacts.on_accepting(accepting).await?;
        // Wire telemetry: the dialer's identity is not knowable here — the
        // card registration inside the exchange learns it, and the
        // responder labels the row then.
        contacts
            .tracker
            .register(connection.clone(), crate::contacts::ALPN, None);
        contacts.accept(connection).await?;
        tracing::info!("contacts protocol exchange complete");
        return Ok(());
    }
    let connection = subduction.on_accepting(accepting).await?;
    subduction.accept(connection).await?;
    tracing::info!("subduction: incoming connection fully handled");
    Ok(())
}

/// The render filter (ticket 006, Option 1): the item's author must hold
/// at least [`Power::Edit`] on `doc` in `hive`, else the blob is dropped
/// (logged). Storage keeps everything; every replica applies the same
/// filter because certificates are SUK-synced.
async fn render_filter(
    hive: &Hive,
    author: &VerifiedAuthor,
    blob: &Blob,
    doc: &DocumentId,
    kind: &str,
) -> Option<Blob> {
    let author_id = match Identifier::from_bytes(author.verifying_key().to_bytes()) {
        Ok(id) => id,
        Err(e) => {
            tracing::warn!(error = %e, kind, "sync: dropping item with unusable author key");
            return None;
        }
    };
    let access = hive
        .access_for_doc(author_id, *doc)
        .await
        .unwrap_or_else(|e| {
            tracing::warn!(error = %e, kind, "sync: access query failed; dropping item");
            None
        });
    if matches!(access, Some(power) if power >= Power::Edit) {
        Some(blob.clone())
    } else {
        tracing::warn!(
            author = %hex::encode(author.verifying_key().to_bytes()),
            access = ?access,
            doc = %hex::encode(doc.as_bytes()),
            kind,
            "sync: dropping item (author holds < Edit on the document)"
        );
        None
    }
}

impl SyncHandle {
    /// Decrypt one parked-or-streamed **ciphertext** `RenderItem` into a
    /// plaintext one (same head/parents, blob = the raw automerge change
    /// chunk), via the local hive (007).
    ///
    /// Ciphertext whose decryption key material hasn't arrived over SUK yet
    /// (`NotFound` — the doc's events aren't ingested — or `KeyNotFound`)
    /// is parked under the document's `SedimentreeId` and retried on the
    /// next fetch of that document. All other failures are logged and
    /// dropped (the causal renderer stalls the chunk and its future).
    async fn decrypt_render_item(
        &self,
        doc_id: &DocumentId,
        sed_id: SedimentreeId,
        ciphertext: decompose::RenderItem,
    ) -> Option<decompose::RenderItem> {
        let encrypted = match KcDecode::decode(ciphertext.blob.as_slice()) {
            Ok(encrypted) => encrypted,
            Err(e) => {
                tracing::warn!(
                    error = %e,
                    head = ?ciphertext.head,
                    "fetch: undecodable ciphertext blob; dropping"
                );
                return None;
            }
        };
        let decrypted = {
            let hive = self.hive.lock().await;
            hive.try_decrypt_content(doc_id.clone(), &encrypted).await
        };
        match decrypted {
            Ok(envelope) => Some(decompose::RenderItem {
                blob: Blob::new(envelope.plaintext),
                head: ciphertext.head,
                parents: ciphertext.parents,
            }),
            Err(DecryptError::NotFound(_)) | Err(DecryptError::KeyNotFound) => {
                // Key material (or the doc's membership events) haven't
                // arrived over SUK yet. Park and retry on the next fetch.
                tracing::info!(
                    head = ?ciphertext.head,
                    ?sed_id,
                    "fetch: ciphertext parked; decryption keys not available yet"
                );
                self.pending_ciphertexts
                    .lock()
                    .expect("pending ciphertexts mutex")
                    .entry(sed_id)
                    .or_default()
                    .push(ciphertext);
                None
            }
            Err(e) => {
                tracing::warn!(
                    error = %e,
                    head = ?ciphertext.head,
                    "fetch: decrypt failed; dropping (its causal future stalls)"
                );
                None
            }
        }
    }
}

/// Convert a hex-encoded 32-byte document ID to a [`SedimentreeId`].
#[must_use]
pub fn hex_to_sed_id(hex_id: &str) -> SedimentreeId {
    let bytes = hex::decode(hex_id).unwrap_or_default();
    let mut arr = [0u8; 32];
    if bytes.len() == 32 {
        arr.copy_from_slice(&bytes);
    }
    SedimentreeId::new(arr)
}

#[cfg(test)]
mod materialize_tests {
    use super::*;
    use crate::keyhive::KeyhiveHandle;
    use sedimentree_core::{
        blob::BlobMeta,
        id::SedimentreeId,
        loose_commit::{LooseCommit, id::CommitId},
    };
    use subduction_crypto::{signed::Signed, verified_meta::VerifiedMeta};
    use subduction_keyhive::change_id::ChangeId;

    /// Sign a `LooseCommit` payload as `signer_bytes` and pair it with
    /// `blob`, producing a verified item like the ones the load stream
    /// yields (author extracted from a verified signature).
    async fn signed_item(
        signer_bytes: &[u8; 32],
        sed_id: SedimentreeId,
        blob: Blob,
    ) -> VerifiedMeta<LooseCommit> {
        let signer = MemorySigner::from_bytes(signer_bytes);
        let meta = BlobMeta::new(&blob);
        // Use a hash of the blob as the commit ID (same as publish_document).
        let hash = blake3::hash(blob.as_slice());
        let mut commit_bytes = [0u8; 32];
        commit_bytes.copy_from_slice(hash.as_bytes());
        let commit_id = CommitId::new(commit_bytes);
        let loose = LooseCommit::new(sed_id, commit_id, std::collections::BTreeSet::new(), meta)
            .expect("loose commit is valid");
        let verified = Signed::seal::<Sendable, _>(&signer, loose).await;
        VerifiedMeta::new(verified, blob).expect("blob matches metadata")
    }

    #[test]
    fn render_filter_gates_by_power() {
        let runtime = tokio::runtime::Runtime::new().expect("start tokio runtime");
        runtime.block_on(async {
            // The document owner's hive.
            let (owner, _) = KeyhiveHandle::create().await.expect("owner keyhive");
            // Authors: an Admin-granted peer, a Read-granted peer, and an
            // unknown peer (no contact card exchanged).
            let (admin, admin_signer_bytes) = KeyhiveHandle::create().await.expect("admin");
            let (reader, reader_signer_bytes) = KeyhiveHandle::create().await.expect("reader");
            let (outsider, outsider_signer_bytes) =
                KeyhiveHandle::create().await.expect("outsider");

            let doc_hex = owner
                .create_document(&[ChangeId::new(CommitId::new([7u8; 32]))])
                .await
                .expect("create document");
            let sed_id = hex_to_sed_id(&doc_hex);
            let doc = DocumentId::from(
                Identifier::from_bytes(*sed_id.as_bytes()).expect("doc id is an identifier"),
            );

            // The owner learns the authors' identities via contact cards.
            let admin_card = admin.generate_contact_card().await.expect("admin card");
            let reader_card = reader.generate_contact_card().await.expect("reader card");
            owner
                .receive_contact_card(&admin_card)
                .await
                .expect("admin known");
            owner
                .receive_contact_card(&reader_card)
                .await
                .expect("reader known");
            // Grants: Admin for one, Read for the other.
            owner
                .add_member(
                    &admin.identity_hex(),
                    &doc_hex,
                    keyline::power::Power::Admin,
                )
                .await
                .expect("admin grant");
            owner
                .add_member(
                    &reader.identity_hex(),
                    &doc_hex,
                    keyline::power::Power::Read,
                )
                .await
                .expect("read grant");

            let blob = Blob::new(b"snapshot bytes".to_vec());
            let admin_item = signed_item(&admin_signer_bytes, sed_id, blob.clone()).await;
            let reader_item = signed_item(&reader_signer_bytes, sed_id, blob.clone()).await;
            let outsider_item = signed_item(&outsider_signer_bytes, sed_id, blob).await;

            let hive = owner.hive();
            // Admin ≥ Edit renders.
            let rendered = render_filter(
                &hive,
                &admin_item.verified_author(),
                admin_item.blob(),
                &doc,
                "commit",
            )
            .await;
            assert!(rendered.is_some(), "an Admin author renders");
            // Read < Edit is dropped at render.
            let dropped = render_filter(
                &hive,
                &reader_item.verified_author(),
                reader_item.blob(),
                &doc,
                "commit",
            )
            .await;
            assert!(dropped.is_none(), "a Read author is dropped");
            // An unknown author is dropped.
            let unknown = render_filter(
                &hive,
                &outsider_item.verified_author(),
                outsider_item.blob(),
                &doc,
                "commit",
            )
            .await;
            assert!(unknown.is_none(), "an unknown author is dropped");

            // Sanity: the author extracted from the verified signature is the
            // same identity the hive granted (the shared-signer mapping).
            let _ = outsider; // silence unused for readability
        });
    }

    #[test]
    fn editor_grant_levels_order_admin_over_edit() {
        // The filter keys on Power::Edit; Admin implies Edit. Guard the
        // ordering against upstream changes.
        assert!(keyline::power::Power::Admin >= keyline::power::Power::Edit);
        assert!(keyline::power::Power::Edit >= keyline::power::Power::Read);
        assert!(keyline::power::Power::Read >= keyline::power::Power::Relay);
    }
}

#[cfg(test)]
mod restart_tests {
    //! The ticket-008 headless restart test: the app's create flow → a
    //! document → quit → next-session unlock → the startup sweep
    //! re-materializes the document. Mirrors the exact call sequence of the
    //! vault screens and `spawn_session_boot`.
    //!
    //! SyncHandle::create binds a real Iroh endpoint (relay connect), so
    //! these tests need network like the app does.

    use nsh_core::prelude::*;

    use super::{ConnectionCard, InviteRequest, SyncHandle, hex_to_sed_id};
    use crate::directory::{self, DirectoryBinding, DirectoryStore};
    use crate::keyhive::KeyhiveHandle;
    use crate::onomancy::{NameEntry, NameStoreBinding};
    use crate::{SpecialSwept, ensure_special_documents};
    use automerge::{Automerge, ReadDoc, transaction::Transactable};
    use galvanized_store::StoreBundle;
    use galvanized_vault::{UnlockedVault, Vault as IdentityVault, VaultPayload};
    use iroh::SecretKey;
    use sedimentree_core::{id::SedimentreeId, loose_commit::id::CommitId};
    use subduction_keyhive::change_id::ChangeId;

    /// The vault-screen password all restart-shaped tests share.
    pub(crate) const PASSWORD: &str = "restart-test-password";

    /// Everything the vault screens hold after a successful create/unlock.
    /// Dropping it (plus the test runtime) stands in for app exit.
    pub(crate) struct BootedSession {
        /// The app's `stores` signal — the bundle it opened at boot.
        pub(crate) bundle: StoreBundle,
        pub(crate) vault_db: IdentityVault,
        pub(crate) vault_session: UnlockedVault,
        /// The app's `keyhive` signal — the restored handle.
        pub(crate) handle: KeyhiveHandle,
        pub(crate) sync: SyncHandle,
        pub(crate) peer_rx: tokio::sync::mpsc::Receiver<String>,
    }

    /// The vault-CREATE screen flow: open the stores, mint an identity,
    /// persist the vault row, unlock, restore, build the SyncHandle.
    pub(crate) async fn boot_create(root: &std::path::Path, password: &str) -> BootedSession {
        let bundle = StoreBundle::open(root.to_path_buf()).expect("stores open");
        let vault_db = IdentityVault::open(&bundle.vault_path())
            .await
            .expect("vault open");
        let (handle, signer_bytes) = KeyhiveHandle::create().await.expect("identity mint");
        let snapshot = handle.archive_snapshot().await.unwrap_or_default();
        let payload = VaultPayload {
            signer_key: signer_bytes,
            archive: snapshot,
            namestore_doc: None,
            directory_doc: None,
            endpoint_secret: None,
            endpoint_next: None,
            libp2p_secret: None,
            libp2p_next: None,
            lan_discovery: false,
            discovery: false,
        };
        vault_db
            .create(&handle.identity_hex(), password, &payload)
            .await
            .expect("vault row create");
        let (tx, peer_rx) = tokio::sync::mpsc::channel(16);
        boot_after_unlock(vault_db, password, bundle, tx, peer_rx).await
    }

    /// The vault-UNLOCK screen flow (the NEXT session): reopen the stores and
    /// registry, unlock the row, restore, build the SyncHandle.
    pub(crate) async fn boot_unlock(root: &std::path::Path, password: &str) -> BootedSession {
        let bundle = StoreBundle::open(root.to_path_buf()).expect("stores reopen");
        let vault_db = IdentityVault::open(&bundle.vault_path())
            .await
            .expect("vault reopen");
        let (tx, peer_rx) = tokio::sync::mpsc::channel(16);
        boot_after_unlock(vault_db, password, bundle, tx, peer_rx).await
    }

    /// The shared post-unlock flow (`spawn_session_boot`): unlock the row,
    /// restore the handle from the vaulted archive, build the SyncHandle
    /// over the durable bundle.
    async fn boot_after_unlock(
        vault_db: IdentityVault,
        password: &str,
        bundle: StoreBundle,
        tx: tokio::sync::mpsc::Sender<String>,
        peer_rx: tokio::sync::mpsc::Receiver<String>,
    ) -> BootedSession {
        let Some(vault_id) = vault_db.first_id().await.expect("registry read") else {
            panic!("no vault row exists after the unlock flow began");
        };
        let vault_session = vault_db.unlock(&vault_id, password).await.expect("unlock");
        let handle = KeyhiveHandle::restore(
            vault_session.payload().signer_key,
            &vault_session.payload().archive,
        )
        .await
        .expect("keyhive restore");
        let signer_key = vault_session.payload().signer_key;
        // Endpoint identity (ticket 003 item C): the same resolve the app
        // boot runs — mint+record on first boot, promote a queued rotation,
        // or bind the stored secret.
        let mut vault_session = vault_session;
        let (endpoint_secret, endpoint_changed) =
            crate::resolve_endpoint_secret(&mut vault_session);
        let (connected_tx, _connected_rx) = tokio::sync::mpsc::channel::<String>(16);
        let (disconnected_tx, _disconnected_rx) = tokio::sync::mpsc::channel::<String>(16);
        let (invite_tx, mut invite_rx) = tokio::sync::mpsc::channel::<InviteRequest>(16);
        // Auto-accept every invite: the tests pair with themselves.
        tokio::spawn(async move {
            while let Some(request) = invite_rx.recv().await {
                let _ = request.reply.send(true);
            }
        });
        let (peer_ticket_tx, _peer_ticket_rx) = tokio::sync::mpsc::channel::<ConnectionCard>(16);
        let (sync, _heads_rx) = SyncHandle::create(
            connected_tx,
            disconnected_tx,
            invite_tx,
            peer_ticket_tx,
            signer_key,
            endpoint_secret,
            handle.hive(),
            bundle.clone(),
            false,
        )
        .await
        .expect("sync create");
        if endpoint_changed {
            let archive = handle.archive_snapshot().await.unwrap_or_default();
            vault_session
                .store_snapshot(&archive)
                .await
                .expect("persist the endpoint secret");
        }
        BootedSession {
            bundle,
            vault_db,
            vault_session,
            handle,
            sync,
            peer_rx,
        }
    }

    /// The documents-view "Generate Document" flow: a fresh empty Automerge
    /// doc's `save()` bytes seed the keyhive doc; the sealed anchor publishes
    /// before the first edit.
    pub(crate) async fn create_doc_like_documents_view(
        session: &BootedSession,
        doc: &Automerge,
    ) -> SedimentreeId {
        let anchor_bytes = doc.save();
        let digest = blake3::hash(&anchor_bytes);
        let seed = ChangeId::new(CommitId::new(*digest.as_bytes()));
        let doc_hex = session
            .handle
            .create_document(&[seed])
            .await
            .expect("create document");
        let sed_id = hex_to_sed_id(&doc_hex);
        session
            .sync
            .publish_document(doc, sed_id, &[])
            .await
            .expect("publish the sealed anchor");
        sed_id
    }

    /// `spawn_vault_snapshot`: re-seal the vault row with a fresh archive
    /// snapshot from the live handle.
    pub(crate) async fn refresh_vault_snapshot(session: &BootedSession) {
        let bytes = session
            .handle
            .archive_snapshot()
            .await
            .expect("archive export");
        session
            .vault_session
            .store_snapshot(&bytes)
            .await
            .expect("snapshot stored");
    }

    #[test]
    fn created_document_persists_across_restart() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();

        let sed_id = {
            let runtime = tokio::runtime::Runtime::new().expect("session-1 runtime");
            let session = runtime.block_on(boot_create(&root, PASSWORD));
            let sed_id = runtime.block_on(async {
                let sed_id = create_doc_like_documents_view(&session, &Automerge::new()).await;
                refresh_vault_snapshot(&session).await;
                sed_id
            });
            drop(session);
            sed_id
            // The runtime drops here, cancelling the engine tasks — the
            // stand-in for the app exiting.
        };

        // Give the OS a beat to release the redb/sqlite file locks.
        std::thread::sleep(std::time::Duration::from_millis(500));

        let runtime = tokio::runtime::Runtime::new().expect("session-2 runtime");
        runtime.block_on(async {
            let session = boot_unlock(&root, PASSWORD).await;

            // STARTUP SWEEP (the heart of the test): the restarted node
            // sees the created document in durable storage.
            let ids = session.sync.sedimentree_ids().await;
            assert!(
                ids.contains(&sed_id),
                "created document missing from the restarted store: ids={ids:?}",
            );
            match session.sync.materialize_local(sed_id).await {
                Ok(Some(doc)) => {
                    // The created (never-edited) doc renders empty.
                    assert!(doc.get_heads().is_empty());
                }
                Ok(None) => panic!("materialize_local returned None after restart"),
                Err(e) => panic!("materialize_local failed after restart: {e}"),
            }
            // A live peer-window fetch agrees with the local sweep path.
            match session.sync.fetch_document(sed_id).await {
                Ok(Some(doc)) => assert!(doc.get_heads().is_empty()),
                Ok(None) => panic!("fetch_document returned None after restart"),
                Err(e) => panic!("fetch_document failed after restart: {e}"),
            }
            drop(session);
        });
    }

    #[test]
    fn doc_commits_without_a_vault_snapshot_do_not_materialize() {
        // The trap the snapshot hooks fix: commits land in durable redb
        // storage immediately, but the document's CONTENT KEYS reach the
        // next session only through the vault's archive snapshot. With the
        // snapshot left stale (pre-doc create-time state), the restarted
        // node enumerates the sedimentree id yet renders nothing — exactly
        // the observed "created documents do not survive a restart".
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();

        let sed_id = {
            let runtime = tokio::runtime::Runtime::new().expect("session-1 runtime");
            let session = runtime.block_on(boot_create(&root, PASSWORD));
            let sed_id = runtime.block_on(async {
                // NO refresh_vault_snapshot: the archive stays pre-doc.
                create_doc_like_documents_view(&session, &Automerge::new()).await
            });
            drop(session);
            sed_id
        };

        std::thread::sleep(std::time::Duration::from_millis(500));

        let runtime = tokio::runtime::Runtime::new().expect("session-2 runtime");
        runtime.block_on(async {
            let session = boot_unlock(&root, PASSWORD).await;
            let ids = session.sync.sedimentree_ids().await;
            assert!(
                ids.contains(&sed_id),
                "the commits did persist to redb: ids={ids:?}"
            );
            match session.sync.materialize_local(sed_id).await {
                Ok(None) => {
                    // Expected: the content key was never sealed into the
                    // archive, the ciphertext parks, and nothing renders.
                    // The doc therefore never appears after restart.
                }
                Ok(Some(_)) => panic!(
                    "materialized WITHOUT its keys being snapshotted — the snapshot gap is not the mechanism"
                ),
                Err(e) => panic!("materialize_local errored instead of returning None: {e}"),
            }
            drop(session);
        });
    }

    #[test]
    fn edited_document_content_persists_across_restart() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();

        // Session 1: create the doc, type an edit (the auto-republish effect:
        // delta publish since the anchor heads, which are empty), snapshot.
        {
            let runtime = tokio::runtime::Runtime::new().expect("session-1 runtime");
            let session = runtime.block_on(boot_create(&root, PASSWORD));
            runtime.block_on(async {
                let mut doc = Automerge::new();
                let sed_id = create_doc_like_documents_view(&session, &doc).await;

                // The typed editor's write (title = "hello"), then the
                // auto-republish effect: published heads after the anchor
                // publish are EMPTY, so the delta publishes since [].
                {
                    let mut tx = doc.transaction();
                    tx.put(automerge::ROOT, "title", "hello");
                    tx.commit();
                }
                session
                    .sync
                    .publish_document(&session_doc_clone(&doc), sed_id, &[])
                    .await
                    .expect("delta publish after the first edit");
                refresh_vault_snapshot(&session).await;
                drop(session);
            });
        }

        std::thread::sleep(std::time::Duration::from_millis(500));

        // Session 2: unlock; the sweep re-materializes the EDITED doc.
        let runtime = tokio::runtime::Runtime::new().expect("session-2 runtime");
        runtime.block_on(async {
            let session = boot_unlock(&root, PASSWORD).await;
            let ids = session.sync.sedimentree_ids().await;
            assert_eq!(ids.len(), 1, "one sedimentree persisted: {ids:?}");
            let sed_id = ids[0];
            let doc = session
                .sync
                .materialize_local(sed_id)
                .await
                .expect("materialize_local")
                .expect("edited document materializes after restart");
            let value = doc
                .get(automerge::ROOT, "title")
                .expect("get title")
                .map(|(value, _obj)| value);
            match value {
                Some(automerge::Value::Scalar(s)) => {
                    assert_eq!(s.to_str(), Some("hello"), "the edit survived the restart");
                }
                other => panic!("title missing after restart: {other:?}"),
            }
            drop(session);
        });
    }

    /// The Q5-a end-to-end: the namestore + directory documents mint on
    /// first boot, their records (petnames, contact cards) survive the
    /// restart via the synced documents' own content, and the vault's
    /// pointers adopt the SAME ids (no re-mint).
    #[test]
    fn namestore_and_directory_persist_across_restart() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();

        // The NSH reactive runtime hosts the bindings' signals across both
        // sessions; the tokio runtime drives the sync calls (same thread).
        let reactive = nsh_core::element::reactive::Runtime::default();
        let _reactive_guard = reactive.enter();
        let owner = Owner::detached();

        let (namestore_hex, directory_hex, pinned, contact) = owner.run(|| {
            let rt = tokio::runtime::Runtime::new().expect("session-1 runtime");
            rt.block_on(async {
                let mut boot = boot_create(&root, PASSWORD).await;
                let specials = ensure_special_documents(
                    &mut boot.vault_session,
                    &boot.handle,
                    &boot.sync,
                    SpecialSwept {
                        namestore: None,
                        directory: None,
                    },
                )
                .await
                .expect("special documents mint");
                let namestore = specials.namestore.expect("namestore bound");
                let directory = specials.directory.expect("directory bound");
                let namestore_hex = namestore.doc_hex.clone();
                let directory_hex = directory.doc_hex.clone();

                // Bind into reactive state, then record: a petname on a real
                // app doc, and a contact with both card fields.
                let mut ns = NameStoreBinding::new(signal(Vec::new()));
                ns.set_doc(namestore);
                let mut dir = DirectoryBinding::new(signal(Vec::new()));
                dir.set_doc(directory);

                let sed_id = create_doc_like_documents_view(&boot, &Automerge::new()).await;
                let target_hex = hex::encode(sed_id.as_bytes());
                let anchor = crate::onomancy::hex_to_doc_anchor(&target_hex).expect("doc anchor");
                ns.pin("work", &anchor).expect("pin");

                boot.sync
                    .publish_document(
                        &ns.doc().unwrap().handle.read(|d| d.clone()),
                        crate::sync::hex_to_sed_id(&namestore_hex),
                        &[],
                    )
                    .await
                    .expect("publish the named namestore");
                let record = directory::ContactRecord {
                    identity_hex: "cc".repeat(32),
                    ticket: Some(
                        super::ConnectionCard {
                            keyhive_id: "cc".repeat(32),
                            endpoints: vec![],
                        }
                        .to_string(),
                    ),
                    display_name: None,
                    petname: None,
                    phone: None,
                    email: None,
                    notes: None,
                    pending_shares: None,
                };
                dir.upsert_contact(&record).expect("add contact");
                let dir_hex = directory_hex.clone();
                boot.sync
                    .publish_document(
                        &dir.doc().unwrap().handle.read(|d| d.clone()),
                        crate::sync::hex_to_sed_id(&dir_hex),
                        &[],
                    )
                    .await
                    .expect("publish the directory");

                refresh_vault_snapshot(&boot).await;
                drop(boot);
                (
                    namestore_hex,
                    directory_hex,
                    format!("automerge:{anchor}"),
                    record,
                )
            })
        });

        // Give the OS a beat to release the redb/sqlite file locks.
        std::thread::sleep(std::time::Duration::from_millis(500));

        owner.run(|| {
            let rt = tokio::runtime::Runtime::new().expect("session-2 runtime");
            rt.block_on(async {
                let mut boot = boot_unlock(&root, PASSWORD).await;
                // The vault pointers SURVIVED: the same two ids come back.
                assert_eq!(
                    boot.vault_session.namestore_doc().as_deref(),
                    Some(namestore_hex.as_str()),
                    "the namestore pointer persisted"
                );
                assert_eq!(
                    boot.vault_session.directory_doc().as_deref(),
                    Some(directory_hex.as_str()),
                    "the directory pointer persisted"
                );
                let specials = ensure_special_documents(
                    &mut boot.vault_session,
                    &boot.handle,
                    &boot.sync,
                    SpecialSwept {
                        namestore: None,
                        directory: None,
                    },
                )
                .await
                .expect("special documents adopt");
                // No re-mint: the pointers identify the SAME documents.
                assert_eq!(
                    specials.namestore.as_ref().expect("ns").doc_hex,
                    namestore_hex
                );
                assert_eq!(
                    specials.directory.as_ref().expect("dir").doc_hex,
                    directory_hex
                );

                // Adopt into bindings and read: the petname and the contact
                // record survived via the synced documents' own content.
                let mut ns = NameStoreBinding::new(signal(Vec::new()));
                ns.set_doc(specials.namestore.expect("ns bound"));
                let mut dir = DirectoryBinding::new(signal(Vec::new()));
                dir.set_doc(specials.directory.expect("dir bound"));
                assert_eq!(
                    ns.entries().get(),
                    vec![NameEntry {
                        path: "work".to_string(),
                        target: pinned,
                    }],
                    "the pinned petname survived the restart"
                );
                assert_eq!(dir.contacts().get(), vec![contact]);

                // The stored ticket parses back into the combined card.
                let record = &dir.contacts().get()[0];
                let parsed =
                    super::ConnectionCard::from_str(record.ticket.as_deref().expect("ticket"))
                        .expect("stored ticket parses");
                assert_eq!(parsed.keyhive_id, "cc".repeat(32));
                drop(boot);
            });
        });
    }

    /// Persistence of directory contacts through the effect body's exact
    /// steps (delta-publish since the publish pointer, re-seal), but run
    /// sequentially: the reactive executor this bare test runtime hosts
    /// cannot run the UI's `spawn_detached` effect spawns (ambient
    /// executor panic in nsh-core), so the effect *firing* in the app is
    /// not observable here — this isolates the store/adopt path instead.
    #[test]
    fn contacts_persist_across_restart_after_a_delta_publish_and_reseal() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();

        let reactive = nsh_core::element::reactive::Runtime::default();
        let _reactive_guard = reactive.enter();
        let owner = Owner::detached();

        let (directory_hex, contact) = owner.run(|| {
            let rt = tokio::runtime::Runtime::new().expect("session-1 runtime");
            rt.block_on(async {
                let mut boot = boot_create(&root, PASSWORD).await;
                let specials = ensure_special_documents(
                    &mut boot.vault_session,
                    &boot.handle,
                    &boot.sync,
                    SpecialSwept {
                        namestore: None,
                        directory: None,
                    },
                )
                .await
                .expect("special documents mint");
                let directory = specials.directory.expect("directory bound");
                let directory_hex = directory.doc_hex.clone();

                let mut dir = DirectoryBinding::new(signal(Vec::new()));
                dir.set_doc(directory);

                let record = directory::ContactRecord {
                    identity_hex: "cc".repeat(32),
                    ticket: Some(
                        super::ConnectionCard {
                            keyhive_id: "cc".repeat(32),
                            endpoints: vec![],
                        }
                        .to_string(),
                    ),
                    display_name: None,
                    petname: None,
                    phone: None,
                    email: None,
                    notes: None,
                    pending_shares: None,
                };
                dir.upsert_contact(&record).expect("add contact");

                // The republish effect's body, sequentially (the app does
                // this per version bump): delta-publish since the publish
                // pointer, then advance the pointer and re-seal the vault.
                let doc = dir.doc().expect("bound").clone();
                let since = doc.handle.published_heads();
                let doc_data = doc.handle.read(|d| d.clone());
                let sed_id = crate::sync::hex_to_sed_id(&doc.doc_hex);
                boot.sync
                    .publish_document(&doc_data, sed_id, &since)
                    .await
                    .expect("delta publish");
                doc.handle
                    .set_published_heads(doc.handle.read(|d| d.get_heads()));
                refresh_vault_snapshot(&boot).await;
                drop(boot);
                (directory_hex, record)
            })
        });

        // Give the OS a beat to release the redb/sqlite file locks.
        std::thread::sleep(std::time::Duration::from_millis(500));

        owner.run(|| {
            let rt = tokio::runtime::Runtime::new().expect("session-2 runtime");
            rt.block_on(async {
                let mut boot = boot_unlock(&root, PASSWORD).await;
                assert_eq!(
                    boot.vault_session.directory_doc().as_deref(),
                    Some(directory_hex.as_str()),
                    "the directory pointer persisted"
                );
                let specials = ensure_special_documents(
                    &mut boot.vault_session,
                    &boot.handle,
                    &boot.sync,
                    SpecialSwept {
                        namestore: None,
                        directory: None,
                    },
                )
                .await
                .expect("special documents adopt");
                let mut dir = DirectoryBinding::new(signal(Vec::new()));
                dir.set_doc(specials.directory.expect("dir bound"));
                assert_eq!(
                    dir.contacts().get(),
                    vec![contact],
                    "the contact record survived the restart through the effect path"
                );
                drop(boot);
            });
        });
    }

    /// The auto-republish effect reads a clone of the handle's doc; mirror
    /// that (publish takes `&Automerge`).
    fn session_doc_clone(doc: &Automerge) -> Automerge {
        doc.clone()
    }

    /// The introduction flow end to end (port of the `yto` `pkol` test):
    /// A generates its ticket, B pastes it — B verifies the handshake
    /// against the ticket's claim, the contacts protocol exchanges both
    /// sides' cards so either side can grant the other, and A's invite
    /// gate sees the dialer's identity and admits. Run explicitly:
    /// `cargo test -p galvanized-nsh dial_flow -- --ignored --nocapture`.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "dials over the real N0 relay; run explicitly with --ignored"]
    async fn dial_flow_two_peer_gate_admits() {
        let _ = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
            .try_init();
        let (a_keyhive, a_signer) = KeyhiveHandle::create().await.expect("sender keyhive");
        let (b_keyhive, b_signer) = KeyhiveHandle::create().await.expect("dialer keyhive");

        // Sender A: the ticket source + dial target; its gate records the
        // request and admits, as the UI bridge would.
        let (a_conn_tx, mut a_conn_rx) = tokio::sync::mpsc::channel::<String>(16);
        let (a_disc_tx, mut a_disc_rx) = tokio::sync::mpsc::channel::<String>(16);
        let (invite_tx, mut invite_rx) = tokio::sync::mpsc::channel::<InviteRequest>(16);
        let (a_line_tx, mut a_line_rx) = tokio::sync::mpsc::channel::<ConnectionCard>(16);
        let dir_a = tempfile::tempdir().expect("a stores");
        let bundle_a = StoreBundle::open(dir_a.path().to_path_buf()).expect("a bundle");
        let (a, _heads_rx) = SyncHandle::create(
            a_conn_tx,
            a_disc_tx,
            invite_tx,
            a_line_tx,
            a_signer,
            SecretKey::generate().to_bytes(),
            a_keyhive.hive(),
            bundle_a,
            false,
        )
        .await
        .expect("sender sync handle");
        let (seen_tx, mut seen_rx) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Some(request) = invite_rx.recv().await {
                let _ = seen_tx.send(request.peer_id.clone());
                let _ = request.reply.send(true);
            }
        });

        // Dialer B: just dials the one received ticket.
        let (b_conn_tx, _b_conn_rx) = tokio::sync::mpsc::channel::<String>(16);
        let (b_disc_tx, mut b_disc_rx) = tokio::sync::mpsc::channel::<String>(16);
        let (b_invite_tx, mut b_invite_rx) = tokio::sync::mpsc::channel::<InviteRequest>(16);
        let (b_line_tx, _b_line_rx) = tokio::sync::mpsc::channel::<ConnectionCard>(16);
        let dir_b = tempfile::tempdir().expect("b stores");
        let bundle_b = StoreBundle::open(dir_b.path().to_path_buf()).expect("b bundle");
        let (b, _b_heads_rx) = SyncHandle::create(
            b_conn_tx,
            b_disc_tx,
            b_invite_tx,
            b_line_tx,
            b_signer,
            SecretKey::generate().to_bytes(),
            b_keyhive.hive(),
            bundle_b,
            false,
        )
        .await
        .expect("dialer sync handle");
        tokio::spawn(async move {
            while let Some(request) = b_invite_rx.recv().await {
                let _ = request.reply.send(true);
            }
        });

        // One ticket from A to B; B pastes it.
        let card = a.connection_card();
        assert_eq!(
            card.keyhive_id,
            a_keyhive.identity_hex(),
            "the ticket claims the sender's Keyhive identity"
        );
        let (verified, a_reply) = tokio::time::timeout(
            std::time::Duration::from_secs(30),
            b.connect_from_card(&card),
        )
        .await
        .expect("dial completes")
        .expect("dial succeeds");
        assert_eq!(
            hex::encode(verified.as_bytes()),
            card.keyhive_id,
            "the handshake binds the ticket's Keyhive identity"
        );

        // A's accept-completion event carries the DIALER's identity.
        let admitted = tokio::time::timeout(std::time::Duration::from_secs(10), a_conn_rx.recv())
            .await
            .expect("accept completes")
            .expect("peer reported");
        assert_eq!(
            admitted,
            b_keyhive.identity_hex(),
            "A reports the dialer's Keyhive identity"
        );

        // The gate saw the invite for that identity.
        let seen = seen_rx.recv().await.expect("invite seen");
        assert_eq!(
            seen,
            b_keyhive.identity_hex(),
            "the gate sees the dialer's identity"
        );

        // The symmetric endpoint-line trade (ticket 003 item C): the
        // responder A received B's current line for its address book, and
        // the dialer B holds A's reply line (same identity the pasted
        // ticket claimed).
        let a_got = tokio::time::timeout(std::time::Duration::from_secs(10), a_line_rx.recv())
            .await
            .expect("exchange delivered B's line")
            .expect("line present");
        assert_eq!(
            a_got.keyhive_id,
            b_keyhive.identity_hex(),
            "A (responder) holds B's fresh line"
        );
        assert!(!a_got.endpoints.is_empty(), "B's line dials somewhere");
        let a_reply = a_reply.expect("the exchange returned A's line to the dialer");
        assert_eq!(
            a_reply.keyhive_id,
            a_keyhive.identity_hex(),
            "B (dialer) holds A's fresh line"
        );
        assert_eq!(
            a_reply.keyhive_id, card.keyhive_id,
            "the reply line matches the pasted ticket's identity"
        );

        // The card exchange makes both keyhives know both peers, so
        // either side can grant the other.
        let doc_b = b_keyhive
            .create_document(&[ChangeId::new(
                sedimentree_core::loose_commit::id::CommitId::new([1u8; 32]),
            )])
            .await
            .expect("B creates a doc");
        b_keyhive
            .add_member(
                &a_keyhive.identity_hex(),
                &doc_b,
                keyline::power::Power::Admin,
            )
            .await
            .expect("B grants A after the card exchange");
        let doc_a = a_keyhive
            .create_document(&[ChangeId::new(
                sedimentree_core::loose_commit::id::CommitId::new([2u8; 32]),
            )])
            .await
            .expect("A creates a doc");
        a_keyhive
            .add_member(
                &b_keyhive.identity_hex(),
                &doc_a,
                keyline::power::Power::Admin,
            )
            .await
            .expect("A grants B after the card exchange");

        // The session stays up on both ends: no transport-end events.
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        assert!(b_disc_rx.try_recv().is_err(), "dialer session stable");
        assert!(a_disc_rx.try_recv().is_err(), "sender session stable");
    }

    /// The LAN dial flow (ticket 003/013): both sides boot with the mDNS
    /// address lookup attached (the opt-in), B waits until A is discovered
    /// on the network, then dials A by its *endpoint id* string — without
    /// any ticket having been exchanged — and the handshake verifies A's
    /// Keyhive identity while the contacts exchange trades both lines.
    /// Run explicitly on a machine on a real network with multicast:
    /// `cargo test -p galvanized-nsh lan_dial -- --ignored --nocapture`.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs real multicast on the LAN; run explicitly with --ignored"]
    async fn lan_dial_by_discovered_endpoint_id() {
        let _ = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
            .try_init();
        let (a_keyhive, a_signer) = KeyhiveHandle::create().await.expect("sender keyhive");
        let (b_keyhive, b_signer) = KeyhiveHandle::create().await.expect("dialer keyhive");

        let (a_conn_tx, mut a_conn_rx) = tokio::sync::mpsc::channel::<String>(16);
        let (a_disc_tx, mut a_disc_rx) = tokio::sync::mpsc::channel::<String>(16);
        let (invite_tx, mut invite_rx) = tokio::sync::mpsc::channel::<InviteRequest>(16);
        let (a_line_tx, mut a_line_rx) = tokio::sync::mpsc::channel::<ConnectionCard>(16);
        let dir_a = tempfile::tempdir().expect("a stores");
        let bundle_a = StoreBundle::open(dir_a.path().to_path_buf()).expect("a bundle");
        let (a, _heads_rx) = SyncHandle::create(
            a_conn_tx,
            a_disc_tx,
            invite_tx,
            a_line_tx,
            a_signer,
            SecretKey::generate().to_bytes(),
            a_keyhive.hive(),
            bundle_a,
            true,
        )
        .await
        .expect("a sync handle");
        {
            // A's gate admits (as the UI bridge would).
            tokio::spawn(async move {
                while let Some(request) = invite_rx.recv().await {
                    let _ = request.reply.send(true);
                }
            });
        }

        let (b_conn_tx, _b_conn_rx) = tokio::sync::mpsc::channel::<String>(16);
        let (b_disc_tx, mut b_disc_rx) = tokio::sync::mpsc::channel::<String>(16);
        let (b_invite_tx, mut b_invite_rx) = tokio::sync::mpsc::channel::<InviteRequest>(16);
        let (b_line_tx, _b_line_rx) = tokio::sync::mpsc::channel::<ConnectionCard>(16);
        let dir_b = tempfile::tempdir().expect("b stores");
        let bundle_b = StoreBundle::open(dir_b.path().to_path_buf()).expect("b bundle");
        let (b, _b_heads_rx) = SyncHandle::create(
            b_conn_tx,
            b_disc_tx,
            b_invite_tx,
            b_line_tx,
            b_signer,
            SecretKey::generate().to_bytes(),
            b_keyhive.hive(),
            bundle_b,
            true,
        )
        .await
        .expect("b sync handle");
        tokio::spawn(async move {
            while let Some(request) = b_invite_rx.recv().await {
                let _ = request.reply.send(true);
            }
        });

        // B discovers A on the LAN (mDNS), the opt-in doing the work no
        // ticket exchange needed.
        let a_endpoint_id = a.endpoint_id();
        let mut a_seen_by_b = false;
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(60);
        while tokio::time::Instant::now() < deadline {
            if b.lan_peers()
                .iter()
                .any(|id| id.to_string() == a_endpoint_id)
            {
                a_seen_by_b = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
        assert!(a_seen_by_b, "B discovers A over mDNS within the deadline");

        // B dials A by the discovered endpoint id — no ticket involved.
        let (verified, a_reply) = tokio::time::timeout(
            std::time::Duration::from_secs(30),
            b.connect_lan_peer(&a_endpoint_id),
        )
        .await
        .expect("lan dial completes")
        .expect("lan dial succeeds");
        assert_eq!(
            hex::encode(verified.as_bytes()),
            a_keyhive.identity_hex(),
            "the handshake binds the right Keyhive identity"
        );
        let a_reply = a_reply.expect("the exchange returned A's line to B");
        assert_eq!(
            a_reply.keyhive_id,
            a_keyhive.identity_hex(),
            "B holds A's fresh line after the LAN dial"
        );

        // A's side sees the dial completion and B's line.
        let admitted = tokio::time::timeout(std::time::Duration::from_secs(10), a_conn_rx.recv())
            .await
            .expect("accept completes")
            .expect("peer reported");
        assert_eq!(admitted, b_keyhive.identity_hex());
        let a_got = tokio::time::timeout(std::time::Duration::from_secs(10), a_line_rx.recv())
            .await
            .expect("exchange delivered B's line")
            .expect("line present");
        assert_eq!(a_got.keyhive_id, b_keyhive.identity_hex());

        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        assert!(b_disc_rx.try_recv().is_err(), "dialer session stable");
        assert!(a_disc_rx.try_recv().is_err(), "sender session stable");
    }

    /// The endpoint id is the public half of the vaulted endpoint secret
    /// (ticket 003 item C): the same "phone number" binds every session
    /// until the user rotates it.
    #[test]
    fn endpoint_id_is_stable_across_restart() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();

        let first_id = {
            let runtime = tokio::runtime::Runtime::new().expect("session-1 runtime");
            let session = runtime.block_on(boot_create(&root, PASSWORD));
            assert!(
                session.vault_session.endpoint_secret().is_some(),
                "first boot mints and records the endpoint secret"
            );
            let id = session.sync.endpoint_id();
            drop(session);
            id
        };

        // Give the OS a beat to release the redb/sqlite file locks.
        std::thread::sleep(std::time::Duration::from_millis(500));

        let runtime = tokio::runtime::Runtime::new().expect("session-2 runtime");
        runtime.block_on(async move {
            let session = boot_unlock(&root, PASSWORD).await;
            assert_eq!(
                session.sync.endpoint_id(),
                first_id,
                "the endpoint id survived the restart"
            );
            assert_eq!(
                session.vault_session.endpoint_next(),
                None,
                "no rotation is queued"
            );
        });
    }

    /// A user-requested rotation (the connections view's "Get a New
    /// Address" flow) queues into the vault and applies at the next
    /// launch: boot binds the queued key and promotes it over the old
    /// secret, clearing the queue.
    #[test]
    fn endpoint_rotation_applies_at_next_boot() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();

        let (original_id, queued_key) = {
            let runtime = tokio::runtime::Runtime::new().expect("session-1 runtime");
            let mut session = runtime.block_on(boot_create(&root, PASSWORD));
            let id = session.sync.endpoint_id();
            let queued = SecretKey::generate();
            runtime.block_on(async {
                session
                    .vault_session
                    .request_endpoint_rotation(queued.to_bytes());
                let archive = session.handle.archive_snapshot().await.unwrap_or_default();
                session
                    .vault_session
                    .store_snapshot(&archive)
                    .await
                    .expect("seal the queued rotation");
            });
            drop(session);
            (id, queued)
        };

        std::thread::sleep(std::time::Duration::from_millis(500));

        let runtime = tokio::runtime::Runtime::new().expect("session-2 runtime");
        runtime.block_on(async move {
            let session = boot_unlock(&root, PASSWORD).await;
            assert_eq!(
                session.vault_session.endpoint_secret(),
                Some(queued_key.to_bytes()),
                "boot promoted the queued rotation over the old secret"
            );
            assert_eq!(session.vault_session.endpoint_next(), None);
            assert_ne!(
                session.sync.endpoint_id(),
                original_id,
                "the endpoint id rotated"
            );
        });
    }
}

#[cfg(test)]
mod two_peer_tests {
    //! The relay-gated two-peer tests: the wire-telemetry readout over a
    //! live connection, and the restarted-peer warm redial — the headless
    //! frame the multi-peer restart smoke mirrors, with two peers on their
    //! own data dirs. Both dial over the real N0 relay, like
    //! `restart_tests::dial_flow_two_peer_gate_admits`.

    use std::time::Duration;

    use super::restart_tests::{
        BootedSession, PASSWORD, boot_create, boot_unlock, create_doc_like_documents_view,
        refresh_vault_snapshot,
    };
    use super::{ConnectionCard, InviteRequest, SyncHandle, hex_to_sed_id};
    use crate::conn_telemetry::{AlpnTelemetry, ConnTracker, ContactTelemetry, TelemetrySnapshot};
    use crate::keyhive::KeyhiveHandle;
    use automerge::transaction::Transactable as _;
    use galvanized_store::StoreBundle;
    use iroh::SecretKey;
    use keyline::power::Power;
    use sedimentree_core::{id::SedimentreeId, loose_commit::id::CommitId};
    use subduction_keyhive::change_id::ChangeId;

    /// The subduction sync ALPN, as the readout names it.
    const SYNC_ALPN: &str = "subduction/0";
    /// The contacts-protocol ALPN, as the readout names it.
    const CONTACTS_ALPN: &str = "galvanized/contacts/0";

    /// Poll a tracker's readout for one contact's row for `alpn` until
    /// `predicate` holds; panic on timeout with `what`.
    async fn wait_for_row(
        tracker: &ConnTracker,
        identity: &str,
        alpn: &str,
        timeout: Duration,
        what: &str,
        mut predicate: impl FnMut(&ContactTelemetry, &AlpnTelemetry) -> bool,
    ) -> (ContactTelemetry, AlpnTelemetry) {
        let rx = tracker.watch();
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let snapshot: TelemetrySnapshot = rx.borrow().clone();
            if let Some(rows) = snapshot.contacts.get(identity)
                && let Some(row) = rows.by_alpn.get(alpn)
                && predicate(rows, row)
            {
                return (rows.clone(), row.clone());
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for the telemetry row: {what}"
            );
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    /// Dial `handle` against `card`, retrying across the relay's
    /// onboarding window: a freshly bound endpoint's relay path can take
    /// tens of seconds on a cold network, and one attempt's own timeout
    /// then lapses just before the relay links — a retry lands right
    /// after.
    async fn dial_until_relay_ready(
        handle: &SyncHandle,
        card: &ConnectionCard,
        overall: Duration,
        what: &str,
    ) -> anyhow::Result<()> {
        let deadline = tokio::time::Instant::now() + overall;
        let mut last_error = None;
        loop {
            let attempt =
                tokio::time::timeout(Duration::from_secs(35), handle.connect_from_card(card)).await;
            match attempt {
                Ok(Ok(_)) => return Ok(()),
                Ok(Err(e)) => last_error = Some(format!("{e:#}")),
                Err(_) => last_error = None,
            }
            if tokio::time::Instant::now() >= deadline {
                anyhow::bail!(
                    "dial never got through the relay ({what}): last error {last_error:?}"
                );
            }
            tracing::warn!(what, last_error, "dialing again while the relay onboards");
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }

    /// One boot-shaped SyncHandle for the smoke: fresh identity, its own
    /// stores, and auto-accepted invitations (the UI's bridge stands in).
    async fn boot_sync_handle(
        dir: &tempfile::TempDir,
        keyhive: &KeyhiveHandle,
        signer: [u8; 32],
    ) -> SyncHandle {
        let bundle = StoreBundle::open(dir.path().to_path_buf()).expect("bundle opens");
        let (a_conn_tx, mut a_conn_rx) = tokio::sync::mpsc::channel::<String>(16);
        tokio::spawn(async move { while a_conn_rx.recv().await.is_some() {} });
        let (a_disc_tx, mut a_disc_rx) = tokio::sync::mpsc::channel::<String>(16);
        tokio::spawn(async move { while a_disc_rx.recv().await.is_some() {} });
        let (invite_tx, mut invite_rx) = tokio::sync::mpsc::channel::<InviteRequest>(16);
        tokio::spawn(async move {
            while let Some(request) = invite_rx.recv().await {
                let _ = request.reply.send(true);
            }
        });
        let (line_tx, mut line_rx) = tokio::sync::mpsc::channel::<ConnectionCard>(16);
        tokio::spawn(async move { while line_rx.recv().await.is_some() {} });
        SyncHandle::create(
            a_conn_tx,
            a_disc_tx,
            invite_tx,
            line_tx,
            signer,
            SecretKey::generate().to_bytes(),
            keyhive.hive(),
            bundle,
            false,
        )
        .await
        .expect("sync handle creates")
        .0
    }

    /// The two-peer telemetry smoke: after B dials A and a granted
    /// document's round trip, A's serving side reports nonzero wire bytes
    /// received on the right (peer, ALPN) key, B's dialing side reports
    /// nonzero bytes sent, both rows carry the identity the exchange
    /// proved, tracker totals sit below the endpoint socket counters, and
    /// the contacts row leaves the readout once its connection ended.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "dials over the real N0 relay; run explicitly with --ignored"]
    async fn telemetry_wire_rows_track_the_live_connection() {
        let _ = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
            .try_init();
        let (a_keyhive, a_signer) = KeyhiveHandle::create().await.expect("sender keyhive");
        let (b_keyhive, b_signer) = KeyhiveHandle::create().await.expect("dialer keyhive");
        let dir_a = tempfile::tempdir().expect("a stores");
        let dir_b = tempfile::tempdir().expect("b stores");
        let a = boot_sync_handle(&dir_a, &a_keyhive, a_signer).await;
        let b = boot_sync_handle(&dir_b, &b_keyhive, b_signer).await;

        let a_hex = a_keyhive.identity_hex();
        let b_hex = b_keyhive.identity_hex();

        // B pastes A's ticket: dial + handshake + contacts-card exchange,
        // with retries while the fresh endpoints' relay paths onboard.
        let card = a.connection_card();
        tokio::time::timeout(
            Duration::from_secs(150),
            dial_until_relay_ready(&b, &card, Duration::from_secs(120), "the smoke's dial"),
        )
        .await
        .expect("dial completes in time")
        .expect("dial succeeds");

        // The dialer's row toward A: nonzero wire bytes on the subduction
        // row, attributed to A's identity.
        let (_, _b_row) = wait_for_row(
            &b.telemetry(),
            a_hex.as_str(),
            SYNC_ALPN,
            Duration::from_secs(30),
            "the dialer's live subduction row",
            |_rows, row| row.sent_bytes > 0 && row.recv_bytes > 0,
        )
        .await;

        // Real content traffic, in the grant-then-write order the CGKA
        // group admission needs (a grant followed by no write never
        // issues the Add — KNOWN_TRAPS): B creates the document, grants
        // A, then publishes the sealed anchor — that write issues the
        // group Add carrying A's certificate — and A fetches it over the
        // live connection.
        let automerge_doc = automerge::Automerge::new();
        let seed = {
            let anchor = automerge_doc.save();
            let digest = blake3::hash(&anchor);
            ChangeId::new(CommitId::new(*digest.as_bytes()))
        };
        let doc_hex = b_keyhive
            .create_document(&[seed])
            .await
            .expect("B creates a doc");
        b_keyhive
            .add_member(&a_hex, &doc_hex, Power::Admin)
            .await
            .expect("B grants A");
        let sed_id: SedimentreeId = hex_to_sed_id(&doc_hex);
        b.publish_document(&automerge_doc, sed_id, &[])
            .await
            .expect("B publishes the anchored, granted doc");
        // A fetches with patience: the grant's certificates must ride the
        // SUK event sync before A's fetch is authorized (KNOWN_TRAPS: an
        // unknown document never fetches).
        let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
        loop {
            match a.fetch_document(sed_id).await {
                Ok(Some(_)) => break,
                Ok(None) | Err(_) => {
                    assert!(
                        tokio::time::Instant::now() < deadline,
                        "A never fetched the granted document"
                    );
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
        }

        // Serving side (A): nonzero received wire bytes on the right
        // (peer, ALPN) key, attributed to B's identity.
        let (_, _a_row) = wait_for_row(
            &a.telemetry(),
            b_hex.as_str(),
            SYNC_ALPN,
            Duration::from_secs(30),
            "the serving side's received-bytes row",
            |_rows, row| row.recv_bytes > 0,
        )
        .await;

        // The contacts connection ended with the explicit close: its row
        // leaves both readouts once the close record lands (one grace
        // period + one sample round at most).
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        loop {
            let gone = a
                .telemetry()
                .watch()
                .borrow()
                .contacts
                .get(b_hex.as_str())
                .is_none_or(|rows| !rows.by_alpn.contains_key(CONTACTS_ALPN));
            if gone {
                break;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "the contacts row never left the readout after the exchange"
            );
            tokio::time::sleep(Duration::from_millis(500)).await;
        }

        // The invariant, explicitly: both trackers' totals sit at or below
        // the endpoint socket counters (not only the sampler's debug
        // assert).
        let a_snapshot = a.telemetry().watch().borrow().clone();
        a.telemetry().assert_below_socket(&a_snapshot);
        let b_snapshot = b.telemetry().watch().borrow().clone();
        b.telemetry().assert_below_socket(&b_snapshot);
    }

    /// The restarted-peer frame for the multi-peer restart smoke: two
    /// peers on their own data dirs; B dials A, creates + publishes a
    /// document (A granted); B's runtime exits (the stand-in for quitting
    /// the app); B re-boots from ITS dir, sees the document, and warm
    /// re-dials the still-live A, whose readout row lights up again.
    #[test]
    #[ignore = "dials over the real N0 relay; run explicitly with --ignored"]
    fn restarted_peer_redials_the_live_peer_and_recovers_their_state() {
        let _ = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
            .try_init();
        let dir_a = tempfile::tempdir().expect("a data dir");
        let dir_b = tempfile::tempdir().expect("b data dir");

        // Session A boots on its own data dir and its runtime is never
        // dropped (leaked): B's whole lifecycle runs while A stays up.
        let card_a = {
            let runtime_a = tokio::runtime::Runtime::new().expect("session-A runtime");
            let session_a = runtime_a.block_on(boot_create(dir_a.path(), PASSWORD));
            let card_a = session_a.sync.connection_card();
            assert!(!card_a.endpoints.is_empty(), "A's ticket dials somewhere");
            std::mem::forget(runtime_a);
            card_a
        };
        let a_hex = card_a.keyhive_id.clone();

        // Session B (its only life): dial A, publish + snapshot, exit.
        let (b_doc_id, b_endpoint_before) = {
            let runtime_b = tokio::runtime::Runtime::new().expect("session-B runtime");
            runtime_b.block_on(async {
                let session_b: BootedSession = boot_create(dir_b.path(), PASSWORD).await;
                dial_until_relay_ready(
                    &session_b.sync,
                    &card_a,
                    Duration::from_secs(120),
                    "session B's dial",
                )
                .await
                .expect("B dials A in time");
                let sed_id: SedimentreeId =
                    create_doc_like_documents_view(&session_b, &automerge::Automerge::new()).await;
                session_b
                    .handle
                    .add_member(&a_hex, &hex::encode(sed_id.as_bytes()), Power::Admin)
                    .await
                    .expect("B grants A");
                // The post-grant write: it issues the group Add that admits
                // A's certificates (a grant followed by no write never
                // admits — KNOWN_TRAPS), published as the delta since the
                // anchor publish.
                let mut edit = automerge::Automerge::new();
                let mut tx = edit.transaction();
                tx.put(automerge::ROOT, "title", "written-for-the-grant")
                    .expect("title put");
                tx.commit();
                session_b
                    .sync
                    .publish_document(&edit, sed_id, &[])
                    .await
                    .expect("the post-grant edit publishes");
                refresh_vault_snapshot(&session_b).await;
                let endpoint = session_b.sync.endpoint_id();
                drop(session_b);
                (sed_id, endpoint)
            })
            // The runtime drops here: B exits.
        };

        // The OS releases the redb/sqlite file locks.
        std::thread::sleep(Duration::from_millis(500));

        // Session B': unlocked from ITS dir; the document re-materializes
        // and the warm re-dial reaches the still-live A.
        let runtime = tokio::runtime::Runtime::new().expect("session-B' runtime");
        runtime.block_on(async move {
            let session = boot_unlock(dir_b.path(), PASSWORD).await;
            assert_eq!(
                session.sync.endpoint_id(),
                b_endpoint_before,
                "the restarted peer holds its endpoint"
            );
            let ids = session.sync.sedimentree_ids().await;
            assert!(
                ids.contains(&b_doc_id),
                "the restarted peer sees the published document: {ids:?}"
            );
            // The warm re-dial: the restarted peer holds the SAME ticket
            // for A (its stored card from the first dial), and A — whose
            // runtime never dropped — accepts it again.
            dial_until_relay_ready(
                &session.sync,
                &card_a,
                Duration::from_secs(120),
                "the re-dial",
            )
            .await
            .expect("B' warm re-dials the live A");
            let (_, row) = wait_for_row(
                &session.sync.telemetry(),
                a_hex.as_str(),
                SYNC_ALPN,
                Duration::from_secs(60),
                "the re-dial's live row",
                |_rows, row| row.sent_bytes > 0,
            )
            .await;
            let _ = row;
            drop(session);
        });
    }
}
