//! GPUI-entity API for Subduction sync.
//!
//! [`SubductionSync`] is the entity a Galvanized plugin holds (or reads via
//! [`SyncExt`] / `cx.sync()`) to drive Subduction. It owns the shared
//! [`GalvanizedSubduction`] engine and the Iroh `Endpoint` (normally
//! `plugin-p2p`'s), and exposes a [`SyncCx::dial`] method that
//! establishes an authenticated connection to a remote peer.
//!
//! This is the seed of the easy-to-use, GPUI-entity-based API. The
//! transport-only first deliverable (decision Q8) only needs `dial`; the
//! document-sync surface (`publish`, `subscribe`, `sync_with`) layers on
//! top once the Keyhive policy replaces [`GalvanizedPolicy`].
//!
//! Construction is split from `plugin-p2p` wiring on purpose: the `P2p`
//! endpoint is per-Profile today, so the caller (Profile setup or a
//! future wiring ticket) supplies the `Endpoint`, receives both the
//! entity and the [`SubductionHandler`], and registers the handler on
//! `P2p` for `subduction_iroh::ALPN` itself. `galvanized-sync` does
//! not depend on `plugin-p2p`.

use std::sync::Arc;

use anyhow::Result;
use gpui::{App, AppContext, Entity, Global, Task};
use subduction_core::{
    handshake::audience::Audience, peer::id::PeerId, transport::message::MessageTransport,
};
use subduction_crypto::signer::memory::MemorySigner;
use subduction_iroh::{self, client};

use crate::{
    SubductionProtocol,
    protocol::{GalvanizedSubduction, build_engine},
};

/// Initialize the Galvanized Subduction sync layer.
///
/// Builds the engine with a placeholder [`MemorySigner`] (decision Q5 —
/// to be replaced by a vault-backed signer in a follow-up), creates the
/// [`SubductionSync`] entity, installs the `cx.sync()` global, and returns
/// the entity plus the [`SubductionHandler`] to register on `P2p` for
/// `subduction_iroh::ALPN`.
///
/// `endpoint` is the shared Iroh `Endpoint` (normally `plugin-p2p`'s).
///
/// The caller is responsible for registering the returned handler on `P2p`,
/// e.g. `p2p.register_protocol(subduction_iroh::ALPN.to_vec(), handler)`.
/// Keeping that step in the caller avoids a `plugin-p2p` dependency from
/// this crate.
///
/// # Panics
///
/// Panics outside a tokio runtime context (the engine's listener/manager
/// are spawned via `tokio::spawn`). Galvanized's `#[tokio::main]` entry
/// satisfies this.
pub fn init(
    endpoint: iroh::Endpoint,
    cx: &mut App,
) -> (Entity<SubductionSync>, SubductionProtocol) {
    // PLACEHOLDER: vault-backed signer pending. A random in-memory key
    // is a real, functioning mechanism for the transport-only milestone,
    // not a mock — but it is non-persistent and must be replaced before
    // any identity-sensitive work lands.
    let signer = MemorySigner::generate();
    let subduction = build_engine(signer.clone());

    let handler = SubductionProtocol::new(
        subduction.clone(),
        signer.clone(),
        subduction_core::nonce_cache::NonceCache::default(),
        None,
    );

    let entity = cx.new(|_cx| SubductionSync {
        subduction,
        signer,
        endpoint,
    });
    cx.set_global(GlobalSubductionSync(entity.clone()));
    (entity, handler)
}

struct GlobalSubductionSync(Entity<SubductionSync>);
impl Global for GlobalSubductionSync {}

/// Extension trait giving any [`AppContext`] a `cx.sync()` accessor,
/// mirroring `cx.willow()` / `cx.vaults()`.
pub trait SyncExt {
    type Context: AppContext;
    fn sync(&mut self) -> SyncCx<'_, Self::Context>;
}

impl<C: AppContext> SyncExt for C {
    type Context = C;
    fn sync(&mut self) -> SyncCx<'_, Self::Context> {
        let entity = self.read_global::<GlobalSubductionSync, _>(|g, _cx| g.0.clone());
        SyncCx { cx: self, entity }
    }
}

/// The sync state entity.
///
/// Holds the shared engine, the placeholder signer, and the Iroh
/// endpoint. Does not render — it is a state hub, like
/// `plugin-vault`'s `VaultsCxState`.
pub struct SubductionSync {
    subduction: Arc<GalvanizedSubduction>,
    signer: MemorySigner,
    endpoint: iroh::Endpoint,
}

impl SubductionSync {
    /// This peer's Subduction id (derived from the signer).
    #[must_use]
    pub fn peer_id(&self) -> PeerId {
        PeerId::from(self.signer.verifying_key())
    }

    /// The shared Subduction engine handle (e.g. for a future
    /// `publish`/`sync_with` API).
    #[must_use]
    pub fn engine(&self) -> &Arc<GalvanizedSubduction> {
        &self.subduction
    }
}

/// Borrowing accessor returned by `cx.sync()`.
pub struct SyncCx<'a, C: AppContext> {
    cx: &'a mut C,
    entity: Entity<SubductionSync>,
}

impl<'a, C: AppContext> SyncCx<'a, C> {
    /// This peer's Subduction id.
    #[must_use]
    pub fn peer_id(&self) -> PeerId {
        self.cx.read_entity(&self.entity, |s, _cx| s.peer_id())
    }

    /// Dial a remote peer by Iroh `EndpointAddr`, run the Subduction
    /// handshake, and register the authenticated connection with the
    /// engine. Returns the remote's verified [`PeerId`].
    ///
    /// The audience is pinned to the remote's endpoint id
    /// (`Audience::known`): the handshake proves the peer holds the
    /// Subduction signing key for that id.
    ///
    /// Runs on the background executor; await the returned `Task` on the
    /// foreground thread (same pattern as `cx.vaults().unlock(..)`).
    pub fn dial(&mut self, addr: iroh::EndpointAddr) -> Task<Result<PeerId>> {
        let (endpoint, signer, subduction) = self.cx.read_entity(&self.entity, |s, _cx| {
            (s.endpoint.clone(), s.signer.clone(), s.subduction.clone())
        });
        let peer_id = PeerId::new(*addr.id.as_bytes());
        let audience = Audience::known(peer_id);

        self.cx.background_spawn(async move {
            let result = client::connect(&endpoint, addr, &signer, audience).await?;
            // Drive the per-connection QUIC stream tasks on the tokio
            // runtime (the background executor runs inside #[tokio::main]).
            tokio::spawn(result.listener_task);
            tokio::spawn(result.sender_task);

            let peer_id = result.authenticated.peer_id();
            let auth = result.authenticated.map(MessageTransport::new);
            subduction.add_connection(auth).await?;
            tracing::info!(peer_id = %peer_id, "subduction: dial complete");
            Ok(peer_id)
        })
    }
}
