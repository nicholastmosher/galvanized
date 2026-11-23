//! Peer-to-peer sync over Iroh + Subduction.
//!
//! This is the NSH-native port of `plugin-subduction`, without GPUI
//! dependencies. It creates an Iroh `Endpoint`, builds a Subduction
//! engine with a deny-all policy (transport works, data gating pending
//! a Keyhive-backed policy), and exposes:
//!
//! - [`SyncHandle`] — the sync state (endpoint + engine + signer)
//! - [`ConnectionCard`] — a shareable card combining an Iroh endpoint
//!   address with a Keyhive contact card
//!
//! The accept loop (incoming connections) runs in a detached NSH task.
//! Dialing is async and called from `spawn_detached`.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, anyhow};
use automerge::Automerge;
use data_encoding::BASE32_NOPAD;
use future_form::{FutureForm, Sendable, future_form};
use futures::{
    FutureExt,
    future::{AbortHandle, Abortable, BoxFuture},
};
use iroh::{
    Endpoint, EndpointAddr, Watcher,
    endpoint::{Incoming, presets::N0},
    protocol::{AcceptError, ProtocolHandler},
};
use sedimentree_core::depth::CountLeadingZeroBytes;
use sedimentree_core::{
    blob::{Blob, BlobMeta},
    id::SedimentreeId,
    loose_commit::{LooseCommit, id::CommitId},
    sedimentree::Sedimentree,
};
use serde::{Deserialize, Serialize};
use subduction_core::{
    authenticated::Authenticated,
    handler::sync::SyncHandler,
    handshake::{self, audience::Audience},
    nonce_cache::NonceCache,
    peer::id::PeerId,
    policy::{connection::ConnectionPolicy, storage::StoragePolicy},
    remote_heads::{RemoteHeads, RemoteHeadsObserver},
    spawn::Spawn,
    storage::memory::MemoryStorage,
    subduction::{Subduction, builder::SubductionBuilder},
    timeout::{TimedOut, call::CallTimeout},
    timestamp::TimestampSeconds,
    transport::message::MessageTransport,
};
use subduction_crypto::{signer::memory::MemorySigner, verified_author::VerifiedAuthor};
use subduction_iroh::{client, handshake::IrohHandshake, tasks, transport::IrohTransport};

use keyhive_core::principal::document::id::DocumentId;
use keyhive_crypto::identifier::Identifier;
use keyline::power::Power;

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
// KeyhivePolicy: gates fetch/put via Keyhive access_for_doc
// ============================================================================

/// A [`StoragePolicy`] that checks Keyhive access control on every
/// fetch/put. Since the same signing key is used for both Keyhive and
/// Subduction, `SubPeerId.as_bytes()` maps directly to a Keyhive
/// [`Identifier`], and `SedimentreeId.as_bytes()` maps directly to a
/// [`DocumentId`].
///
/// - `authorize_fetch`: requires at least `Power::Relay` (any access)
/// - `authorize_put`: requires at least `Power::Edit`
/// - `filter_authorized_fetch`: returns only IDs the peer has access to
#[derive(Clone)]
struct KeyhivePolicy {
    hive: crate::keyhive::Hive,
}

impl std::fmt::Debug for KeyhivePolicy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyhivePolicy").finish_non_exhaustive()
    }
}

/// Access denied by the Keyhive policy.
#[derive(Debug, Clone, Copy, thiserror::Error)]
#[error("access denied by Keyhive policy")]
struct AccessDenied;

impl KeyhivePolicy {
    fn new(hive: crate::keyhive::Hive) -> Self {
        Self { hive }
    }
}

#[future_form(Sendable)]
impl<Async: FutureForm> ConnectionPolicy<Async> for KeyhivePolicy {
    type ConnectionDisallowed = core::convert::Infallible;
    fn authorize_connect(
        &self,
        _peer: PeerId,
    ) -> Async::Future<'_, Result<(), Self::ConnectionDisallowed>> {
        Async::from_future(async { Ok(()) })
    }
}

#[future_form(Sendable)]
impl<Async: FutureForm> StoragePolicy<Async> for KeyhivePolicy {
    type FetchDisallowed = AccessDenied;
    type PutDisallowed = AccessDenied;

    fn authorize_fetch(
        &self,
        peer: PeerId,
        id: SedimentreeId,
    ) -> Async::Future<'_, Result<(), AccessDenied>> {
        Async::from_future(async move {
            let member = Identifier::from_bytes(*peer.as_bytes()).map_err(|_| AccessDenied)?;
            let doc =
                DocumentId::from(Identifier::from_bytes(*id.as_bytes()).map_err(|_| AccessDenied)?);
            match self.hive.access_for_doc(member, doc).await {
                Ok(Some(Power::Relay | Power::Read | Power::Edit | Power::Admin)) => Ok(()),
                Ok(None) => Err(AccessDenied),
                Err(_) => Err(AccessDenied),
            }
        })
    }

    fn authorize_put(
        &self,
        peer: PeerId,
        _author: VerifiedAuthor,
        id: SedimentreeId,
    ) -> Async::Future<'_, Result<(), AccessDenied>> {
        Async::from_future(async move {
            let member = Identifier::from_bytes(*peer.as_bytes()).map_err(|_| AccessDenied)?;
            let doc =
                DocumentId::from(Identifier::from_bytes(*id.as_bytes()).map_err(|_| AccessDenied)?);
            match self.hive.access_for_doc(member, doc).await {
                Ok(Some(Power::Edit | Power::Admin)) => Ok(()),
                Ok(None) | Ok(Some(Power::Read | Power::Relay)) => Err(AccessDenied),
                Err(_) => Err(AccessDenied),
            }
        })
    }

    fn filter_authorized_fetch(
        &self,
        peer: PeerId,
        ids: Vec<SedimentreeId>,
    ) -> Async::Future<'_, Vec<SedimentreeId>> {
        Async::from_future(async move {
            let Ok(member) = Identifier::from_bytes(*peer.as_bytes()) else {
                return Vec::new();
            };
            let mut authorized = Vec::new();
            for id in ids {
                let Ok(id_id) = Identifier::from_bytes(*id.as_bytes()) else {
                    continue;
                };
                let doc = DocumentId::from(id_id);
                if let Ok(Some(Power::Relay | Power::Read | Power::Edit | Power::Admin)) =
                    self.hive.access_for_doc(member, doc).await
                {
                    authorized.push(id);
                }
            }
            authorized
        })
    }
}

// ============================================================================
// Engine type + builder
// ============================================================================

/// The concrete Subduction engine instance.
///
/// Uses [`KeyhivePolicy`] which gates fetch/put via Keyhive
/// `access_for_doc`. Since the same signing key is used for both Keyhive
/// and Subduction, the mapping is direct.
pub type NshSubduction = Subduction<
    'static,
    Sendable,
    MemoryStorage,
    MessageTransport<IrohTransport>,
    SyncHandler<
        Sendable,
        MemoryStorage,
        MessageTransport<IrohTransport>,
        KeyhivePolicy,
        CountLeadingZeroBytes,
        NshSpawn,
        256,
        NshRemoteHeadsObserver,
    >,
    KeyhivePolicy,
    MemorySigner,
    NshTimeout,
    NshSpawn,
    CountLeadingZeroBytes,
>;

/// Build the Subduction engine with `KeyhivePolicy`.
fn build_engine(
    signer: MemorySigner,
    observer: NshRemoteHeadsObserver,
    hive: crate::keyhive::Hive,
) -> Arc<NshSubduction> {
    let (subduction, _handler, listener, manager) = SubductionBuilder::new()
        .signer(signer.clone())
        .storage(MemoryStorage::default(), Arc::new(KeyhivePolicy::new(hive)))
        .spawner(NshSpawn)
        .timer(NshTimeout)
        .heads_observer(observer)
        .build::<Sendable, MessageTransport<IrohTransport>>();

    tokio::spawn(listener);
    tokio::spawn(manager);
    subduction
}

// ============================================================================
// Protocol handler (accepts incoming subduction connections)
// ============================================================================

const HANDSHAKE_MAX_DRIFT: Duration = Duration::from_secs(60);

/// Iroh `ProtocolHandler` that accepts Subduction connections.
struct SubductionHandler {
    subduction: Arc<NshSubduction>,
    signer: MemorySigner,
    nonce_cache: Arc<NonceCache>,
    peer_id: PeerId,
    discovery_audience: Option<Audience>,
    /// Notifies the UI when an incoming connection is accepted.
    on_connected: tokio::sync::mpsc::Sender<String>,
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
        on_connected: tokio::sync::mpsc::Sender<String>,
    ) -> Self {
        let peer_id = PeerId::from(signer.verifying_key());
        Self {
            subduction,
            signer,
            nonce_cache: Arc::new(NonceCache::default()),
            peer_id,
            discovery_audience: Some(Audience::discover(b"galvanized-nsh")),
            on_connected,
        }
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

        tracing::info!("subduction: handshake::respond succeeded, spawning tasks");
        tokio::spawn(listener_task);
        tokio::spawn(sender_task);

        let peer_id = authenticated.peer_id();
        let auth = authenticated.map(MessageTransport::new);
        self.subduction.add_connection(auth).await.map_err(|e| {
            tracing::error!(?e, "subduction: add_connection failed");
            AcceptError::from_err(e)
        })?;

        tracing::info!(peer_id = %peer_id, "subduction: incoming connection accepted");
        let _ = self.on_connected.try_send(peer_id.to_string());
        Ok(())
    }

    async fn shutdown(&self) {}
}

// ============================================================================
// Connection Card
// ============================================================================

/// A shareable connection card: how to reach this peer (Iroh endpoint
/// address) plus who this peer is (Keyhive contact card).
///
/// Encoded as lowercase base32 for easy copy/paste, mirroring
/// `plugin-form`'s `FormTicket`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectionCard {
    /// Iroh endpoint addresses for reaching this peer.
    pub endpoints: Vec<EndpointAddr>,
    /// Hex-encoded Keyhive contact card.
    pub contact_card: String,
}

impl ConnectionCard {
    /// Encode as lowercase base32.
    #[must_use]
    pub fn to_string(&self) -> String {
        let bytes = serde_json::to_vec(self).expect("serde_json::to_vec is infallible");
        let mut text = BASE32_NOPAD.encode(&bytes);
        text.make_ascii_lowercase();
        text
    }

    /// Decode from base32.
    pub fn from_str(s: &str) -> Result<Self> {
        let bytes = BASE32_NOPAD
            .decode(s.to_ascii_uppercase().as_bytes())
            .map_err(|e| anyhow!("invalid base32: {e}"))?;
        serde_json::from_slice(&bytes).map_err(|e| anyhow!("invalid connection card: {e}"))
    }
}

impl std::fmt::Display for ConnectionCard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_string())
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
}

impl SyncHandle {
    /// Create a new sync handle: Iroh endpoint + Subduction engine.
    ///
    /// Must be called from a tokio runtime context (NSH's `spawn` tasks
    /// enter one).
    pub async fn create(
        on_connected: tokio::sync::mpsc::Sender<String>,
        signer_bytes: [u8; 32],
        hive: crate::keyhive::Hive,
    ) -> Result<(
        Self,
        tokio::sync::mpsc::Receiver<(SedimentreeId, RemoteHeads)>,
    )> {
        tracing::info!("sync: creating Iroh endpoint");
        let endpoint = Endpoint::builder(N0).bind().await?;
        tracing::info!(endpoint_id = %endpoint.id(), "sync: endpoint bound, waiting for relay");
        // Wait for at least one relay to be connected.
        endpoint.online().await;
        tracing::info!("sync: endpoint is online (relay connected)");
        let signer = MemorySigner::from_bytes(&signer_bytes);
        // Channel for remote heads notifications (SyncHandler → NSH).
        let (heads_tx, heads_rx) = tokio::sync::mpsc::channel::<(SedimentreeId, RemoteHeads)>(32);
        let observer = NshRemoteHeadsObserver { tx: heads_tx };
        let subduction = build_engine(signer.clone(), observer, hive);
        let peer_id = PeerId::from(signer.verifying_key());

        // Set the ALPN so the endpoint accepts subduction connections.
        endpoint.set_alpns(vec![subduction_iroh::ALPN.to_vec()]);

        // Run the accept loop in a detached task.
        let handler = Arc::new(SubductionHandler::new(
            subduction.clone(),
            signer.clone(),
            on_connected,
        ));
        let accept_endpoint = endpoint.clone();
        tokio::spawn(async move {
            while let Some(incoming) = accept_endpoint.accept().await {
                let handler = handler.clone();
                tokio::spawn(async move {
                    match handle_incoming(incoming, handler).await {
                        Ok(()) => {}
                        Err(e) => tracing::warn!(?e, "subduction accept error"),
                    }
                });
            }
        });

        tracing::info!(peer_id = %peer_id, "subduction: sync handle created");
        Ok((
            Self {
                endpoint,
                subduction,
                signer,
                peer_id,
            },
            heads_rx,
        ))
    }

    /// This peer's Subduction peer ID.
    #[must_use]
    pub fn peer_id(&self) -> PeerId {
        self.peer_id
    }

    /// This peer's Iroh endpoint address (for the connection card).
    ///
    /// Includes relay URLs and direct addresses so remote peers can
    /// actually reach this endpoint.
    #[must_use]
    pub fn endpoint_addr(&self) -> EndpointAddr {
        let mut watcher = self.endpoint.watch_addr();
        let addr = watcher.get();
        tracing::info!(addr = ?addr, "sync: endpoint_addr");
        addr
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
        let auth = result.authenticated.map(MessageTransport::new);
        self.subduction.add_connection(auth).await?;

        tracing::info!(peer_id = %peer_id, "subduction: dial complete");
        Ok(peer_id)
    }

    /// Publish an Automerge document to connected peers via subduction.
    ///
    /// Saves the doc as a single blob in a sedimentree and calls
    /// `add_sedimentree`. Connected peers receive it through the
    /// subduction sync engine.
    pub async fn publish_document(&self, doc: &Automerge, sed_id: SedimentreeId) -> Result<()> {
        tracing::info!(?sed_id, "sync: publishing document");
        let doc_bytes = doc.save();
        let blob = Blob::new(doc_bytes);
        let meta = BlobMeta::new(&blob);
        // Use a hash of the blob as the commit ID.
        let hash = blake3::hash(blob.as_slice());
        let mut commit_bytes = [0u8; 32];
        commit_bytes.copy_from_slice(hash.as_bytes());
        let commit_id = CommitId::new(commit_bytes);
        let loose = LooseCommit::new(sed_id, commit_id, std::collections::BTreeSet::new(), meta)
            .map_err(|e| anyhow!("loose commit error: {e}"))?;
        let sedimentree = Sedimentree::new(vec![], vec![loose]);
        let blobs = vec![blob];
        self.subduction
            .add_sedimentree(sed_id, sedimentree, blobs, CallTimeout::Uncapped)
            .await
            .map_err(|e| anyhow!("add_sedimentree error: {e}"))?;
        tracing::info!("sync: document published");
        Ok(())
    }

    /// Fetch a document from connected peers and reconstruct it.
    ///
    /// Calls `fetch_blobs` to pull from remote peers, then `get_blobs`
    /// to read the local storage. Concatenates blob bytes and
    /// loads with `Automerge::load`.
    pub async fn fetch_document(&self, sed_id: SedimentreeId) -> Result<Option<Automerge>> {
        tracing::info!(?sed_id, "sync: fetching document");
        self.subduction
            .clone()
            .fetch_blobs(sed_id, CallTimeout::Uncapped)
            .await
            .map_err(|e| anyhow!("fetch_blobs error: {e}"))?;
        let blobs = self
            .subduction
            .get_blobs(sed_id)
            .await
            .map_err(|e| anyhow!("get_blobs error: {e}"))?;
        let Some(blobs) = blobs else {
            tracing::info!("sync: no blobs found for document");
            return Ok(None);
        };
        tracing::info!(
            count = blobs.len(),
            "sync: reconstructing document from blobs"
        );
        let mut all_bytes = Vec::new();
        for blob in blobs.iter() {
            all_bytes.extend_from_slice(blob.as_slice());
        }
        let doc = Automerge::load(&all_bytes).map_err(|e| anyhow!("Automerge::load error: {e}"))?;
        tracing::info!("sync: document reconstructed");
        Ok(Some(doc))
    }

    /// Build a connection card from this peer's endpoint address
    /// and a Keyhive contact card (hex).
    #[must_use]
    pub fn connection_card(&self, contact_card_hex: &str) -> ConnectionCard {
        ConnectionCard {
            endpoints: vec![self.endpoint_addr()],
            contact_card: contact_card_hex.to_string(),
        }
    }

    /// Dial a remote peer from a connection card.
    ///
    /// Receives the remote's contact card (registers their identity),
    /// dials their Iroh endpoint, runs the Subduction handshake, and
    /// returns the remote's verified `PeerId`.
    pub async fn dial_from_card(
        &self,
        card: &ConnectionCard,
        receive_contact_card: impl FnOnce(&str) -> Result<()>,
    ) -> Result<PeerId> {
        // Register the remote's keyhive identity.
        receive_contact_card(&card.contact_card)?;

        // Dial the first available endpoint.
        let addr = card
            .endpoints
            .first()
            .ok_or_else(|| anyhow!("connection card has no endpoints"))?
            .clone();

        let audience = Audience::discover(b"galvanized-nsh");

        let result = client::connect(&self.endpoint, addr, &self.signer, audience).await?;
        tokio::spawn(result.listener_task);
        tokio::spawn(result.sender_task);

        let peer_id = result.authenticated.peer_id();
        let auth = result.authenticated.map(MessageTransport::new);
        self.subduction.add_connection(auth).await?;

        tracing::info!(peer_id = %peer_id, "subduction: dial complete");
        Ok(peer_id)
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

/// Handle an incoming Iroh connection: accept the QUIC handshake,
/// then run the subduction handshake (challenge-response).
///
/// `on_accepting` only converts `Accepting` -> `Connection`; it does NOT call
/// `accept`. We must call `accept` ourselves to run the subduction
/// handshake. Without this, the dialing side's challenge is never
/// answered and the connection is lost.
async fn handle_incoming(incoming: Incoming, handler: Arc<SubductionHandler>) -> Result<()> {
    tracing::info!("subduction: incoming connection received");
    let mut accepting = incoming.accept().map_err(|e| {
        tracing::error!(?e, "subduction: incoming.accept() failed");
        anyhow!(e.to_string())
    })?;
    let alpn = accepting.alpn().await.map_err(|e| {
        tracing::error!(?e, "subduction: alpn negotiation failed");
        anyhow!(e.to_string())
    })?;
    tracing::info!(alpn = ?alpn, "subduction: ALPN negotiated, calling on_accepting");
    let connection = handler.on_accepting(accepting).await.map_err(|e| {
        tracing::error!(?e, "subduction: on_accepting failed");
        anyhow!(e.to_string())
    })?;
    tracing::info!("subduction: QUIC connection established, calling accept");
    handler.accept(connection).await.map_err(|e| {
        tracing::error!(?e, "subduction: accept failed");
        anyhow!(e.to_string())
    })?;
    tracing::info!("subduction: incoming connection fully handled");
    Ok(())
}
