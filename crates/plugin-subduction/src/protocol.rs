//! The Iroh `ProtocolHandler` that drives Subduction over Galvanized's
//! shared `plugin-p2p` `Endpoint`.
//!
//! This is the seam where Subduction meets Galvanized's networking. It is
//! built on `subduction_iroh`'s public building blocks (`IrohHandshake`,
//! `IrohTransport`, `tasks::listener_task` / `tasks::sender_task`,
//! `handshake::respond`) rather than wrapping `server::accept_one`, because
//! `server::accept_one` calls `endpoint.accept()` itself and Galvanized's
//! `P2p` actor already owns the `endpoint.accept()` loop and dispatches by
//! ALPN to registered `ProtocolHandler`s (see
//! `crates/plugin-p2p/src/actor/mod.rs`). Two consumers of
//! `endpoint.accept()` on one `Endpoint` is impossible, so the handler
//! re-enters through the `ProtocolHandler::accept` trait method and runs
//! the post-`Connection` accept path that `accept_one` runs internally.
//!
//! The dial side reuses `subduction_iroh::client::connect` unchanged (it
//! already uses `endpoint.connect(addr, ALPN)`, which is what the dispatch
//! model expects).

use std::sync::Arc;
use std::time::Duration;

use future_form::Sendable;
use iroh::endpoint::Connection;
use iroh::protocol::{AcceptError, ProtocolHandler};
use sedimentree_core::depth::CountLeadingZeroBytes;
use subduction_core::{
    authenticated::Authenticated,
    effects::config::Config,
    handler::sync::SyncHandler,
    handshake::{self, audience::Audience},
    nonce_cache::NonceCache,
    peer::id::PeerId,
    storage::memory::MemoryStorage,
    subduction::{Subduction, builder::SubductionBuilder},
    timestamp::TimestampSeconds,
    transport::message::MessageTransport,
};
use subduction_crypto::signer::memory::MemorySigner;
use subduction_iroh::{handshake::IrohHandshake, tasks, transport::IrohTransport};

use crate::{policy::GalvanizedPolicy, runtime::GalvanizedSpawn, runtime::GalvanizedTimeout};

/// Max allowed clock drift between handshake challenge timestamps.
///
/// Mirrors `subduction_iroh`'s test constant. Generous enough for
/// disconnected peers; tighten when we have a real threat model.
const HANDSHAKE_MAX_DRIFT: Duration = Duration::from_secs(60);

/// The concrete effects (storage/policy/signer/timer/spawner) Galvanized
/// builds with.
type GalvanizedEffects =
    Config<MemoryStorage, GalvanizedPolicy, MemorySigner, GalvanizedTimeout, GalvanizedSpawn>;

/// The concrete connection type. The transport is byte-oriented; the
/// message codec is sync frames only for this transport-only crate.
type GalvanizedConn = MessageTransport<IrohTransport>;

/// The concrete `Subduction` engine instance Galvanized builds.
///
/// Held as `Arc` and shared between the [`SubductionProtocol`] (server
/// side, registered on `P2p`) and the [`crate::SubductionSync`] entity
/// (client side, `dial`). Both call `add_connection` on the same engine.
pub type GalvanizedSubduction = Subduction<
    'static,
    Sendable,
    GalvanizedEffects,
    GalvanizedConn,
    SyncHandler<Sendable, GalvanizedEffects, GalvanizedConn, CountLeadingZeroBytes>,
    CountLeadingZeroBytes,
>;

/// Build the Galvanized `Subduction` engine.
///
/// Constructs the engine via [`SubductionBuilder`] with the placeholder
/// `MemorySigner` (decision Q5 — to be replaced by a vault-backed
/// signer), [`GalvanizedPolicy`] (decision Q4 — permissive connect,
/// deny-all fetch/put), and Galvanized's own spawner/timer (decision
/// Q7 option b). Spawns the engine's `listener` and `manager` futures
/// on the tokio runtime the caller is inside.
///
/// Returns the `Arc<Subduction>` shared by the handler and the entity.
///
/// # Panics
///
/// Panics if `tokio::spawn` is called outside a tokio runtime. Galvanized's
/// `#[tokio::main]` entry satisfies this.
pub fn build_engine(signer: MemorySigner) -> Arc<GalvanizedSubduction> {
    let (subduction, _handler, listener, manager) = SubductionBuilder::new()
        .signer(signer.clone())
        .storage(MemoryStorage::default(), Arc::new(GalvanizedPolicy))
        .spawner(GalvanizedSpawn)
        .timer(GalvanizedTimeout)
        .build::<Sendable, MessageTransport<IrohTransport>>();

    // The listener and manager are the engine's own background work. They
    // run on the same tokio runtime the `P2p` actor uses. Dropping them
    // here is fine: tokio keeps a handle until they complete.
    tokio::spawn(listener);
    tokio::spawn(manager);

    subduction
}

/// An Iroh `ProtocolHandler` that accepts Subduction connections on the
/// `subduction/0` ALPN, runs the Subduction challenge-response handshake,
/// and registers the authenticated connection with the shared
/// [`GalvanizedSubduction`] engine.
///
/// Register one instance on `P2p` via
/// `p2p.register_protocol(subduction_iroh::ALPN.to_vec(), handler)`.
/// The same `Arc<Subduction>` is held by the [`crate::SubductionSync`]
/// entity for dialing out.
pub struct SubductionProtocol {
    subduction: Arc<GalvanizedSubduction>,
    signer: MemorySigner,
    nonce_cache: Arc<NonceCache>,
    peer_id: PeerId,
    discovery_audience: Option<Audience>,
}

impl std::fmt::Debug for SubductionProtocol {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SubductionHandler")
            .field("peer_id", &self.peer_id)
            .field("discovery_audience", &self.discovery_audience)
            .finish_non_exhaustive()
    }
}

impl SubductionProtocol {
    /// Construct a handler for the given shared engine.
    ///
    /// `signer` is the Subduction signing key (placeholder: vault-backed
    /// later). `discovery_audience` is `None` for the first deliverable
    /// (no discovery server); pass `Some(Audience::known(peer_id))` when
    /// pinning a peer is desired.
    #[must_use]
    pub fn new(
        subduction: Arc<GalvanizedSubduction>,
        signer: MemorySigner,
        nonce_cache: NonceCache,
        discovery_audience: Option<Audience>,
    ) -> Self {
        let peer_id = PeerId::from(signer.verifying_key());
        Self {
            subduction,
            signer,
            nonce_cache: Arc::new(nonce_cache),
            peer_id,
            discovery_audience,
        }
    }

    /// The Subduction peer id of this handler (derived from the signer).
    #[must_use]
    pub fn peer_id(&self) -> PeerId {
        self.peer_id
    }
}

impl ProtocolHandler for SubductionProtocol {
    async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
        let (send_stream, recv_stream) = connection.accept_bi().await?;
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
            .map_err(|e| AcceptError::from_err(e))?;

        // Drive the per-connection QUIC stream tasks on the tokio runtime.
        // They exit on peer close / EOF / error, tearing the connection down.
        tokio::spawn(listener_task);
        tokio::spawn(sender_task);

        let peer_id = authenticated.peer_id();
        let auth = authenticated.map(MessageTransport::new);
        self.subduction
            .add_connection(auth)
            .await
            .map_err(|e| AcceptError::from_err(e))?;

        tracing::info!(
            peer_id = %peer_id,
            "subduction: handshake complete, connection added to engine"
        );
        Ok(())
    }

    async fn shutdown(&self) {
        // The engine's own listener/manager are independent; shutting the
        // handler down just stops accepting new connections on this ALPN.
        // Full engine shutdown is owned by the `SubductionSync` entity.
    }
}

// /// Re-export the authenticated-connection type the engine consumes, for the
// /// dial side.
// pub type AuthenticatedIroh = Authenticated<IrohTransport, Sendable>;
