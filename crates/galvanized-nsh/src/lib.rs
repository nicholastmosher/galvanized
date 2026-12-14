//! The application's Rust UI, shared by the native and TSX entry points.
//!
//! The app boots in three phases (ticket 008):
//!
//! 1. **Vault** (pure `galvanized-vault` + `galvanized-store` back it): no
//!    vault row → *create* (mints the identity); existing row → *unlock*
//!    (restores the identity + keyhive archive). The engine starts only
//!    after unlock — signing requires the keying material.
//! 2. **Session**: `SyncHandle` over the durable `StoreBundle`
//!    (RedbStorage + FsKeyhiveStorage), SUK event history ingested from
//!    disk at startup, startup sweep re-materializing every known
//!    document from the durable blob store (decrypt → render → DocHandle).
//! 3. **Dashboard**: documents, contacts, connections — with periodic
//!    vault snapshots (the archive re-export after membership changes,
//!    contact-card generation, and on a 20s fallback cadence).

pub mod conn_telemetry;
mod contacts;
mod decompose;
mod directory;
#[cfg(feature = "libp2p")]
mod discovery;
mod doc_binding;
mod inbox;
mod keyhive;
mod onomancy;
mod shares;
mod sync;
#[cfg(feature = "libp2p")]
mod sync_libp2p;
mod ui;

use directory::DirectoryBinding;
use doc_binding::{AnchoredDoc, DocHandle};
use galvanized_domain::contacts::{
    Consent, ContactRecord, DirectoryStore, consent_for, refresh_known_ticket,
};
use galvanized_store::{StoreBundle, data_dir as store_data_dir};
use galvanized_vault::{UnlockedVault, Vault as IdentityVault};
use iroh::SecretKey;
use keyhive::KeyhiveHandle;
use nsh_base::{alert_dialog, theme};
use nsh_core::{element::desktop::window as app_window, prelude::*};
use onomancy::NameStoreBinding;
use sync::SyncHandle;

use crate::conn_telemetry::TelemetrySnapshot;

use crate::ui::{AppUi, Tab, dashboard_view, vault_screen_view};

/// The vault boot phase, driven by what the store dir contains.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VaultPhase {
    /// The data dir/vault is being opened.
    Opening,
    /// No vault row exists: mint an identity and create one.
    Create,
    /// A vault row exists: unlock it.
    Unlock,
}

/// The periodic fallback vault-snapshot cadence (ticket 008 Q3). Explicit
/// snapshots also fire after grants/revocations and contact-card
/// generation.
const SNAPSHOT_INTERVAL: std::time::Duration = std::time::Duration::from_secs(20);

/// Spawn a task under a detached owner, so it survives `when` block re-renders.
///
/// Without this, a `spawn` task that writes to a signal can trigger a
/// `when` re-run that disposes the task's owner — and the next signal
/// write panics with "a signal read or written after its owner was
/// disposed". A detached owner is never disposed.
fn spawn_detached<T: 'static>(future: impl Future<Output = T> + 'static) -> Spawned<T> {
    Owner::detached().run(|| spawn(future))
}

/// The app's two special documents after boot: minted or adopted, bound to
/// their ids (ticket 008 Q5-a).
pub(crate) struct SpecialDocuments {
    pub namestore: Option<AnchoredDoc>,
    pub directory: Option<AnchoredDoc>,
}

/// The swept materializations that matched the vault's special-document
/// pointers (so `ensure_special_documents` can adopt without re-fetching).
pub(crate) struct SpecialSwept {
    pub namestore: Option<automerge::Automerge>,
    pub directory: Option<automerge::Automerge>,
}

/// Mint or adopt the namestore + directory documents (ticket 008 Q5-a,
/// ruled option A: real sealed app documents, no cutouts).
///
/// - **Both anchors absent** from the vault payload → mint both: a fresh
///   empty namestore; the directory pointing at it. Each publishes its
///   sealed anchor like any app document; the pair's ids are recorded in
///   the payload and the row re-seals with a fresh archive snapshot (the
///   mints' CGKA keys must ride it).
/// - **Both anchors present** → adopt: bind the sweep's materializations
///   (or a fresh local materialization when the sweep yielded none).
/// - **Exactly one present** → an invariant violation (they are recorded
///   together); degrade loudly and never mint a partial pair.
///
/// A pointer whose document fails to materialize leaves that binding
/// disowned with a warning — never a re-mint, which would duplicate the
/// document (split-brain protection).
///
/// `vault_session` is mutated in place: the pointers are recorded (mint
/// path) and the row may be re-sealed. On a failed seal the periodic
/// snapshot loop retries within 20s.
pub(crate) async fn ensure_special_documents(
    vault_session: &mut UnlockedVault,
    keyhive: &KeyhiveHandle,
    sync: &SyncHandle,
    swept: SpecialSwept,
) -> anyhow::Result<SpecialDocuments> {
    match (vault_session.namestore_doc(), vault_session.directory_doc()) {
        (Some(namestore_hex), Some(directory_hex)) => {
            let namestore =
                adopt_special("namestore", &namestore_hex, swept.namestore, sync).await?;
            let directory =
                adopt_special("directory", &directory_hex, swept.directory, sync).await?;
            tracing::info!(
                namestore = %namestore_hex,
                directory = %directory_hex,
                "special-docs: adopted"
            );
            Ok(SpecialDocuments {
                namestore,
                directory,
            })
        }
        (None, None) => {
            let namestore = special_document(keyhive, sync, automerge::Automerge::new()).await?;
            let directory =
                special_document(keyhive, sync, directory::initial_doc(&namestore.doc_hex)?)
                    .await?;
            vault_session
                .record_special_documents(namestore.doc_hex.clone(), directory.doc_hex.clone());
            let archive = keyhive
                .archive_snapshot()
                .await
                .map_err(|e| anyhow::anyhow!("special-docs: archive export failed: {e}"))?;
            if let Err(e) = vault_session.store_snapshot(&archive).await {
                // The pointers ride this session's payload regardless (the
                // caller writes it back); the periodic loop reseals soon.
                tracing::warn!(
                    error = %e,
                    "special-docs: snapshot reseal failed; the periodic loop will retry"
                );
            }
            tracing::info!(
                namestore = %namestore.doc_hex,
                directory = %directory.doc_hex,
                "special-docs: minted"
            );
            Ok(SpecialDocuments {
                namestore: Some(namestore),
                directory: Some(directory),
            })
        }
        (namestore_ptr, directory_ptr) => anyhow::bail!(
            "vault holds only one special-document pointer (namestore={namestore_ptr:?}, directory={directory_ptr:?}); refusing to mint a partial pair",
        ),
    }
}

/// Adopt (or freshly materialize) one special document by its pointer. The
/// materialized heads become the publish pointer so the republish effect
/// only sends future deltas.
async fn adopt_special(
    what: &'static str,
    doc_hex: &str,
    swept: Option<automerge::Automerge>,
    sync: &SyncHandle,
) -> anyhow::Result<Option<AnchoredDoc>> {
    let doc = match swept {
        Some(doc) => Some(doc),
        None => match sync
            .materialize_local(crate::sync::hex_to_sed_id(doc_hex))
            .await?
        {
            Some(doc) => Some(doc),
            None => {
                tracing::warn!(
                    what,
                    doc_hex,
                    "special-docs: pointer exists but the document did not materialize; degrading (no re-mint)"
                );
                None
            }
        },
    };
    Ok(doc.map(|doc| {
        let handle = DocHandle::from_doc(doc);
        handle.set_published_heads(handle.read(|d| d.get_heads()));
        AnchoredDoc::new(doc_hex.to_string(), handle)
    }))
}

/// Mint one special document: a two-phase-seeded create (the anchor commit
/// ids the document's content heads, as documents_view does) followed by
/// the sealed-anchor publish.
async fn special_document(
    keyhive: &KeyhiveHandle,
    sync: &SyncHandle,
    content: automerge::Automerge,
) -> anyhow::Result<AnchoredDoc> {
    let handle = DocHandle::from_doc(content);
    let anchor_bytes = handle.read(|d| d.save());
    let digest = blake3::hash(&anchor_bytes);
    let seed = subduction_keyhive::change_id::ChangeId::new(
        sedimentree_core::loose_commit::id::CommitId::new(*digest.as_bytes()),
    );
    let doc_hex = keyhive
        .create_document(&[seed])
        .await
        .map_err(|e| anyhow::anyhow!("special-docs: create failed: {e}"))?;
    let doc = handle.read(|d| d.clone());
    sync.publish_document(&doc, crate::sync::hex_to_sed_id(&doc_hex), &[])
        .await?;
    handle.set_published_heads(handle.read(|d| d.get_heads()));
    Ok(AnchoredDoc::new(doc_hex, handle))
}

/// Export the current keyhive state as an archive snapshot and re-seal the
/// vault row in place (no password re-prompt — the unlock session holds the
/// derived key). Fire-and-forget: used after mutations that change the
/// archive (grants, revocations, prekey rotations).
fn spawn_vault_snapshot(
    vault_session: Stored<Option<UnlockedVault>>,
    keyhive: Stored<Option<KeyhiveHandle>>,
) {
    spawn_detached(async move {
        let (Some(session), Some(kh)) = (vault_session.get(), keyhive.get()) else {
            return;
        };
        match kh.archive_snapshot().await {
            Ok(bytes) => {
                if let Err(e) = session.store_snapshot(&bytes).await {
                    tracing::warn!(error = %e, "vault: snapshot failed");
                } else {
                    tracing::debug!("vault: snapshot refreshed");
                }
            }
            Err(e) => tracing::warn!(error = %e, "vault: archive export failed"),
        }
    });
}

/// The app-level republish effect for a special document (Q5-a): on each
/// local version bump, delta-publish the document and re-seal the vault
/// (sealing may rotate the doc's CGKA keys). A no-op while the binding is
/// disowned or the session is down.
fn spawn_special_republish_effect(
    sync_handle: Stored<Option<SyncHandle>>,
    vault_session: Stored<Option<UnlockedVault>>,
    keyhive: Stored<Option<KeyhiveHandle>>,
    what: &'static str,
    current_doc: impl Fn() -> Option<AnchoredDoc> + 'static,
) {
    effect(move || {
        let Some(doc) = current_doc() else {
            return;
        };
        doc.handle.version().get();
        let sync_handle = sync_handle.clone();
        let vault_session = vault_session.clone();
        let keyhive = keyhive.clone();
        spawn_detached(async move {
            let Some(sh) = sync_handle.with(|s| s.clone()) else {
                return;
            };
            let since = doc.handle.published_heads();
            let doc_data = doc.handle.read(|d| d.clone());
            let sed_id = crate::sync::hex_to_sed_id(&doc.doc_hex);
            match sh.publish_document(&doc_data, sed_id, &since).await {
                Ok(()) => {
                    doc.handle
                        .set_published_heads(doc.handle.read(|d| d.get_heads()));
                    spawn_vault_snapshot(vault_session, keyhive);
                }
                Err(e) => tracing::warn!(?e, "{what} republish failed"),
            }
        });
    });
}

/// Resolve the endpoint secret this launch binds (ticket 003 item C): a
/// queued rotation promotes here (clearing `endpoint_next`), a first boot
/// mints one and records it, otherwise the stored secret binds unchanged.
/// The bool reports whether the session payload changed, so the caller
/// re-seals the row (`store_snapshot`) and makes the change durable.
/// The endpoint id is the public half of this secret — the "phone number"
/// peers dial — and rotating it never touches the Keyhive identity.
pub(crate) fn resolve_endpoint_secret(session: &mut UnlockedVault) -> ([u8; 32], bool) {
    let mut changed = false;
    let secret = match session.endpoint_next() {
        Some(queued) => {
            session.record_endpoint_secret(queued);
            changed = true;
            queued
        }
        None => match session.endpoint_secret() {
            Some(current) => current,
            None => {
                let fresh = SecretKey::generate().to_bytes();
                session.record_endpoint_secret(fresh);
                changed = true;
                fresh
            }
        },
    };
    (secret, changed)
}

/// Bring the session online (ticket 008): `SyncHandle::create` over the
/// durable `StoreBundle`, the live-sync receiver loop, and the startup
/// sweep re-materializing every known document from the durable blob store —
/// the namestore and directory (Q5-a) bound into their app state, the rest
/// into the document list — then warm re-dialing directory contacts that
/// carry a stored connection card.
///
/// Called by the vault screens after the keyhive handle is built (create or
/// restore) and the vault session is unlocked. Clears `creating` on any
/// failure and surfaces the error.
#[allow(clippy::too_many_arguments)]
fn spawn_session_boot(
    sync_handle: Stored<Option<SyncHandle>>,
    identity: Signal<String>,
    creating: Signal<bool>,
    error_msg: Signal<Option<String>>,
    vault_session: Stored<Option<UnlockedVault>>,
    keyhive: Stored<Option<KeyhiveHandle>>,
    doc_handles: Stored<Vec<DocHandle>>,
    doc_anchors: Signal<Vec<String>>,
    namestore: Stored<NameStoreBinding>,
    directory: Stored<DirectoryBinding>,
    peer_tx: tokio::sync::mpsc::Sender<String>,
    disconn_tx: tokio::sync::mpsc::Sender<String>,
    invite_tx: tokio::sync::mpsc::Sender<crate::sync::InviteRequest>,
    peer_ticket_tx: tokio::sync::mpsc::Sender<crate::sync::ConnectionCard>,
    // Second clone of the same inbound-line channel: the libp2p contacts
    // responder feeds the app's directory drain exactly as the iroh one
    // does, so unsolicited lines bookkeep identically across transports.
    libp2p_peer_ticket_tx: tokio::sync::mpsc::Sender<crate::sync::ConnectionCard>,
    redial_unreachable: Signal<Vec<String>>,
    connected_peers: Signal<Vec<String>>,
    telemetry: Signal<TelemetrySnapshot>,
    lan_discovery: Signal<bool>,
    discovery: Signal<bool>,
    lan_peers: Signal<Vec<String>>,
    stores: StoreBundle,
) {
    let Some(session) = vault_session.get() else {
        creating.set(false);
        error_msg.set(Some("vault session missing".to_string()));
        return;
    };
    let Some(handle) = keyhive.get() else {
        creating.set(false);
        error_msg.set(Some("keyhive missing".to_string()));
        return;
    };
    spawn_detached(async move {
        let signer_key = session.payload().signer_key;
        let mut session = session;
        // LAN discovery opt-in (ticket 003/013): ride the payload's flag
        // into the endpoint wiring, and mirror it into the UI's toggle.
        let lan_flag = session.payload().lan_discovery;
        lan_discovery.set(lan_flag);
        // Discovery opt-in (ticket 002/013): the flag gates the discovery
        // sweep's join/publish side; the toggle only persists it.
        discovery.set(session.payload().discovery);
        // Endpoint identity (ticket 003 item C): bind the persisted secret;
        // first boot mints and records one, a queued rotation promotes — so
        // the endpoint id is the same "phone number" every session until the
        // user rotates it.
        let (endpoint_secret, endpoint_changed) = resolve_endpoint_secret(&mut session);
        match SyncHandle::create(
            peer_tx,
            disconn_tx,
            invite_tx,
            peer_ticket_tx,
            signer_key,
            endpoint_secret,
            handle.hive(),
            stores,
            lan_flag,
        )
        .await
        {
            Ok((s, heads_rx)) => {
                sync_handle.with(|sh| *sh = Some(s.clone()));
                identity.set(handle.identity_hex());
                creating.set(false);

                // Wire telemetry (the per-contact readout rows): forward the
                // tracker's newest snapshot into the UI's signal for as long
                // as the dashboard's owner keeps the signal alive. The same
                // shape as the connection bookkeeping above: the sync
                // runtime writes, the hoisted signal is the view.
                {
                    let tracker = s.telemetry();
                    spawn_detached(async move {
                        let mut rx = tracker.watch();
                        loop {
                            let snapshot = rx.borrow().clone();
                            if !telemetry.try_set(snapshot) {
                                break;
                            }
                            if rx.changed().await.is_err() {
                                break;
                            }
                        }
                    });
                }

                // LAN-peers list (ticket 003/013): poll the sync engine's
                // mDNS-discovered set into the UI signal while the session
                // lives; the settings screen reads the signal only when
                // the opt-in is on.
                {
                    let engine = s.clone();
                    spawn_detached(async move {
                        // Exclude our own id: the swarm reports it like any
                        // peer, but the user must not dial themselves.
                        let self_id = engine.endpoint_id();
                        loop {
                            if lan_discovery.get() {
                                let ids: Vec<String> = engine
                                    .lan_peers()
                                    .iter()
                                    .map(|id| id.to_string())
                                    .filter(|id| *id != self_id)
                                    .collect();
                                lan_peers.set(ids);
                            }
                            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                        }
                    });
                }

                // Make a minted or promoted endpoint secret durable right
                // away — a quick exit before the periodic snapshot loop must
                // not re-mint the number (that is a silent rotation).
                if endpoint_changed {
                    let archive = handle.archive_snapshot().await.unwrap_or_default();
                    if let Err(e) = session.store_snapshot(&archive).await {
                        error_msg.set(Some(format!(
                            "vault: persisting the endpoint secret failed: {e}"
                        )));
                    }
                }

                // The parallel libp2p transport (ticket 013: parallel seam,
                // ruled 2026-12-13): behind the crate feature, bind the
                // persisted transport id — first boot mints one like the
                // endpoint secret — run the second transport beside the
                // iroh endpoint, and answer the contacts exchange on it.
                // Bind failures are not fatal: relay, cards and sync all
                // keep working on iroh.
                #[cfg(feature = "libp2p")]
                {
                    let (libp2p_seed, libp2p_changed) =
                        crate::sync_libp2p::resolve_libp2p_secret(&mut session);
                    // The reply announcements carry the iroh "phone number"
                    // (the address book dials over iroh; the exchange carries
                    // it across the second transport) plus the libp2p leg: a
                    // composite reachability announcement (002/014's
                    // reframe). Announced sealed, never clear-text.
                    let hive = handle.hive();
                    let our_line = crate::sync::ConnectionCard {
                        keyhive_id: hex::encode(hive.id().as_bytes()),
                        endpoints: vec![s.endpoint_addr()],
                    };
                    let our_identity = hex::encode(hive.id().as_bytes());
                    let transport_id = crate::sync_libp2p::transport_id_of_seed(libp2p_seed);
                    let our_line_for_legs = our_line.clone();
                    let our_legs: std::sync::Arc<
                        dyn Fn() -> std::collections::BTreeMap<String, Vec<u8>> + Send + Sync,
                    > = std::sync::Arc::new(move || {
                        let mut legs = std::collections::BTreeMap::new();
                        if let Ok(bytes) = crate::discovery::iroh_leg(&our_line_for_legs) {
                            legs.insert(crate::discovery::IROH_LEG.to_owned(), bytes);
                        }
                        if let Some(id) = transport_id {
                            if let Ok(bytes) =
                                crate::discovery::libp2p_leg(&crate::discovery::Libp2pLeg {
                                    transport_id: id.to_string(),
                                    // The address book joins the libp2p leg
                                    // when the dial rows land; the id alone
                                    // travels for now.
                                    addresses: Vec::new(),
                                })
                            {
                                legs.insert(crate::discovery::LIBP2P_LEG.to_owned(), bytes);
                            }
                        }
                        legs
                    });
                    let responder = crate::sync_libp2p::Handlers {
                        contacts: crate::sync_libp2p::contacts_responder(
                            hive.clone(),
                            our_line,
                            libp2p_peer_ticket_tx.clone(),
                        ),
                        // The directory-backed try-all-decrypt responder: the
                        // contacts the `known` closure reports (live) are the
                        // only keys that can open this side's frames.
                        discovery: crate::sync_libp2p::discovery_responder(
                            signer_key,
                            handle.hive(),
                            our_legs.clone(),
                            libp2p_peer_ticket_tx,
                            std::sync::Arc::new({
                                let directory = directory.clone();
                                move || {
                                    directory.with(|d| {
                                        d.contacts()
                                            .get()
                                            .iter()
                                            .filter_map(|r| {
                                                Some((
                                                    r.identity_hex.clone(),
                                                    crate::discovery::identity_bytes(
                                                        &r.identity_hex,
                                                    )?,
                                                ))
                                            })
                                            .collect::<Vec<(String, [u8; 32])>>()
                                    })
                                }
                            }),
                        ),
                    };
                    let (up_tx, mut up_rx) = tokio::sync::mpsc::channel(16);
                    let (down_tx, mut down_rx) = tokio::sync::mpsc::channel(16);
                    match crate::sync_libp2p::spawn(
                        libp2p_seed,
                        responder,
                        // LAN seeding attaches at boot when the flag is
                        // already on (003/013 posture); a mid-session toggle
                        // takes the socket the next launch while the topic
                        // side joins/leaves live.
                        session.payload().discovery,
                        up_tx,
                        down_tx,
                    )
                    .await
                    {
                        Ok(transport) => {
                            tracing::info!(peer = %transport.peer_id(), "sync_libp2p: online");
                            // Connection events stay visible without touching
                            // the iroh-keyed UI state (these are libp2p peer
                            // ids, not keyhive identities; the directory
                            // bridge becomes transport-aware when the libp2p
                            // dial rows land).
                            spawn_detached(async move {
                                while let Some(peer) = up_rx.recv().await {
                                    tracing::debug!(%peer, "sync_libp2p: peer connected");
                                }
                            });
                            spawn_detached(async move {
                                while let Some(peer) = down_rx.recv().await {
                                    tracing::debug!(%peer, "sync_libp2p: peer disconnected");
                                }
                            });

                            // The discovery sweep (the ruled cadence): one
                            // sweep shortly after boot, then every
                            // SWEEP_INTERVAL ± jitter. The opt-in flag is the
                            // only gate: toggled off, the topic is left and
                            // nothing is announced; queries go only to
                            // contacts that are not iroh-connected right now.
                            let transport = transport;
                            let discovery_flag = discovery.clone();
                            let directory = directory.clone();
                            let connected_peers = connected_peers.clone();
                            spawn_detached(async move {
                                const SWEEP_INTERVAL: std::time::Duration =
                                    std::time::Duration::from_secs(60);
                                const JITTER_SECS: u64 = 5;
                                const FIRST_SWEEP: std::time::Duration =
                                    std::time::Duration::from_secs(3);
                                let mut joined = false;
                                tokio::time::sleep(FIRST_SWEEP).await;
                                loop {
                                    if discovery_flag.get() {
                                        if !joined {
                                            match transport
                                                .join_discovery(Box::new(
                                                    crate::sync_libp2p::KnownAddresses(Vec::new()),
                                                ))
                                                .await
                                            {
                                                Ok(()) => joined = true,
                                                Err(e) => tracing::warn!(
                                                    error = %e,
                                                    "sync_libp2p: discovery join failed"
                                                ),
                                            }
                                        }
                                        // Contacts that are not iroh-connected
                                        // right now: discovery exists to
                                        // restore iroh reachability, not to
                                        // re-announce working lines.
                                        let connected = connected_peers.get();
                                        let known: Vec<(String, [u8; 32])> = directory.with(|d| {
                                            d.contacts()
                                                .get()
                                                .iter()
                                                .filter(|r| !connected.contains(&r.identity_hex))
                                                .filter_map(|r| {
                                                    Some((
                                                        r.identity_hex.clone(),
                                                        crate::discovery::identity_bytes(
                                                            &r.identity_hex,
                                                        )?,
                                                    ))
                                                })
                                                .collect()
                                        });
                                        if !known.is_empty()
                                            && let Ok(per_contact) = crate::discovery::queries(
                                                &hive,
                                                &signer_key,
                                                &our_identity,
                                                &our_legs(),
                                                &known,
                                            )
                                            .await
                                        {
                                            for frame in per_contact.into_iter().flatten() {
                                                if let Err(e) =
                                                    transport.publish_discovery(frame).await
                                                {
                                                    tracing::warn!(
                                                        error = %e,
                                                        "sync_libp2p: discovery publish failed"
                                                    );
                                                }
                                            }
                                        }
                                    } else if joined {
                                        joined = false;
                                        if let Err(e) = transport.leave_discovery().await {
                                            tracing::warn!(
                                                error = %e,
                                                "sync_libp2p: discovery leave failed"
                                            );
                                        }
                                    }
                                    let jitter =
                                        std::time::Duration::from_secs(rand_0_8_5::Rng::gen_range(
                                            &mut rand_0_8_5::rngs::OsRng,
                                            0..JITTER_SECS,
                                        ));
                                    tokio::time::sleep(SWEEP_INTERVAL + jitter).await;
                                }
                            });
                        }
                        Err(e) => {
                            tracing::warn!(
                                error = %e,
                                "sync_libp2p: transport bind failed (continuing on iroh)"
                            );
                        }
                    }
                    // Same durability bar as the endpoint secret above: a
                    // quick exit must not silently rotate the transport id.
                    if libp2p_changed {
                        let archive = handle.archive_snapshot().await.unwrap_or_default();
                        if let Err(e) = session.store_snapshot(&archive).await {
                            error_msg.set(Some(format!(
                                "vault: persisting the libp2p transport id failed: {e}"
                            )));
                        }
                    }
                }

                // Live-sync receiver (ticket 004): when the
                // RemoteHeadsObserver fires (a remote peer pushed new data),
                // re-fetch the touched document and CRDT-merge it — never
                // replace (KNOWN_TRAPS: local keystrokes must survive).
                // The special documents (Q5-a) route to their bindings.
                {
                    let sync_handle = sync_handle.clone();
                    let doc_handles = doc_handles.clone();
                    let doc_anchors = doc_anchors.clone();
                    let namestore = namestore.clone();
                    let directory = directory.clone();
                    spawn_detached(async move {
                        let mut heads_rx = heads_rx;
                        while let Some((sed_id, _heads)) = heads_rx.recv().await {
                            // Coalesce: sync answers arrive in bursts (a
                            // publish echoes on every connection), so drain
                            // the channel and fetch each touched doc once
                            // per batch.
                            let mut ids = vec![sed_id];
                            while let Ok((id, _)) = heads_rx.try_recv() {
                                ids.push(id);
                            }
                            ids.sort();
                            ids.dedup();

                            tracing::info!(
                                count = ids.len(),
                                "live-sync: remote heads update received"
                            );
                            let sh = sync_handle.with(|s| s.clone());
                            let handles = doc_handles.with(|v| v.clone());
                            let anchors = doc_anchors.get();
                            let Some(sh) = sh else { continue };
                            for id in ids {
                                let id_hex = hex::encode(id.as_bytes());

                                // Special documents first: their updates
                                // merge into their bindings, never through
                                // the doc list.
                                let namestore_hex =
                                    namestore.with(|b| b.doc().map(|d| d.doc_hex.clone()));
                                if namestore_hex.as_deref() == Some(id_hex.as_str()) {
                                    match sh.materialize_local(id).await {
                                        Ok(Some(doc)) => {
                                            namestore.with(|b| b.merge_remote(doc));
                                        }
                                        Ok(None) => tracing::debug!(
                                            "live-sync: namestore push materialized nothing"
                                        ),
                                        Err(e) => tracing::warn!(
                                            error = %e,
                                            "live-sync: namestore refetch failed"
                                        ),
                                    }
                                    continue;
                                }
                                let directory_hex =
                                    directory.with(|b| b.doc().map(|d| d.doc_hex.clone()));
                                if directory_hex.as_deref() == Some(id_hex.as_str()) {
                                    match sh.materialize_local(id).await {
                                        Ok(Some(doc)) => {
                                            directory.with(|b| b.merge_remote(doc));
                                        }
                                        Ok(None) => tracing::debug!(
                                            "live-sync: directory push materialized nothing"
                                        ),
                                        Err(e) => tracing::warn!(
                                            error = %e,
                                            "live-sync: directory refetch failed"
                                        ),
                                    }
                                    continue;
                                }

                                // Refetch only the doc the notification
                                // names (per-doc refetch, ticket 004).
                                let handle = handles.iter().enumerate().find_map(|(i, h)| {
                                    anchors
                                        .get(i)
                                        .and_then(|a| match onomancy::parse_anchor(a) {
                                            Ok(anchor)
                                                if anchor.verifying_key().to_bytes()
                                                    == *id.as_bytes() =>
                                            {
                                                Some(h.clone())
                                            }
                                            _ => None,
                                        })
                                });
                                let Some(handle) = handle else {
                                    continue;
                                };
                                let sh = sh.clone();
                                spawn_detached(async move {
                                    match sh.fetch_document(id).await {
                                        Ok(Some(new_doc)) => {
                                            // CRDT merge, never a clobber
                                            // (local keystrokes survive).
                                            if handle.merge_remote(new_doc) {
                                                tracing::info!("live-sync: merged remote changes");
                                            }
                                        }
                                        Ok(None) => {}
                                        Err(e) => {
                                            tracing::warn!(?e, "live-sync fetch failed")
                                        }
                                    }
                                });
                            }
                        }
                    });
                }

                // Startup sweep (ticket 008 Q4): re-materialize every known
                // document from the durable blob store. The anchors list
                // doubles as the doc registry; the special documents (Q5-a)
                // route to their bindings instead. Immediate (local disk
                // only): `materialize_local` stops at the scan marker
                // instead of the live fetch's peer-round collect window.
                let namestore_ptr = session.payload().namestore_doc.clone();
                let directory_ptr = session.payload().directory_doc.clone();
                let mut swept_namestore: Option<automerge::Automerge> = None;
                let mut swept_directory: Option<automerge::Automerge> = None;
                for id in s.sedimentree_ids().await {
                    let anchor_hex = hex::encode(id.as_bytes());
                    let already_listed = doc_anchors.get_untracked().iter().any(|a| {
                        match onomancy::parse_anchor(a) {
                            Ok(anchor) => {
                                hex::encode(anchor.verifying_key().to_bytes()) == anchor_hex
                            }
                            Err(_) => false,
                        }
                    });
                    if already_listed {
                        continue;
                    }
                    match s.materialize_local(id).await {
                        Ok(Some(doc)) => {
                            if namestore_ptr.as_deref() == Some(anchor_hex.as_str()) {
                                swept_namestore = Some(doc);
                            } else if directory_ptr.as_deref() == Some(anchor_hex.as_str()) {
                                swept_directory = Some(doc);
                            } else {
                                doc_handles.with(|v| v.push(DocHandle::from_doc(doc)));
                                match onomancy::hex_to_doc_anchor(&anchor_hex) {
                                    Ok(a) => {
                                        doc_anchors.update(|v| v.push(format!("automerge:{a}")))
                                    }
                                    Err(e) => tracing::warn!(
                                        error = %e,
                                        id = ?id,
                                        "startup sweep: anchor build failed"
                                    ),
                                }
                            }
                        }
                        Ok(None) => tracing::debug!(
                            id = ?id,
                            "startup sweep: doc has nothing renderable yet"
                        ),
                        Err(e) => tracing::warn!(
                            error = %e,
                            id = ?id,
                            "startup sweep: materialization failed"
                        ),
                    }
                }

                // Special documents (ticket 008 Q5-a): mint on first boot,
                // adopt on restart; bind into the app state. The mutated
                // session (payload pointers on mint) is written back
                // regardless of mint failure, so a seal that failed after
                // recording gets resealed by the periodic loop instead of
                // re-minted.
                let specials = ensure_special_documents(
                    &mut session,
                    &handle,
                    &s,
                    SpecialSwept {
                        namestore: swept_namestore,
                        directory: swept_directory,
                    },
                )
                .await
                .unwrap_or_else(|e| {
                    error_msg.set(Some(format!("special documents: {e}")));
                    SpecialDocuments {
                        namestore: None,
                        directory: None,
                    }
                });
                vault_session.with(|v| *v = Some(session));
                if let Some(doc) = specials.namestore {
                    namestore.with(|b| b.set_doc(doc));
                }
                if let Some(doc) = specials.directory {
                    directory.with(|b| b.set_doc(doc));
                }

                // Special-document republish (Q5-a): when the synced
                // namestore or directory doc changes locally (a pin, an
                // added contact), republish its delta so peers converge —
                // and re-seal the vault, since sealing may rotate the doc's
                // CGKA keys. Registered here, AFTER the docs are bound: the
                // Stored read in `current_doc` is untracked, so an effect
                // registered before boot would never see the doc arrive and
                // never fire (petnames/contacts were lost across
                // restarts).
                spawn_special_republish_effect(
                    sync_handle.clone(),
                    vault_session.clone(),
                    keyhive.clone(),
                    "namestore",
                    {
                        let namestore = namestore.clone();
                        move || namestore.with(|b| b.doc().cloned())
                    },
                );
                spawn_special_republish_effect(
                    sync_handle.clone(),
                    vault_session.clone(),
                    keyhive.clone(),
                    "directory",
                    {
                        let directory = directory.clone();
                        move || directory.with(|b| b.doc().cloned())
                    },
                );

                // Warm re-dial (Q5-a): dial every directory contact that
                // stored a connection card. Best-effort — the shared dial
                // bookkeeping re-aims stored tickets, tracks reachability,
                // and re-seals the vault after each exchange.
                for record in directory.with(|b| b.contacts().get()) {
                    let Some(ticket_str) = record.ticket else {
                        continue;
                    };
                    let Ok(card) = crate::sync::ConnectionCard::from_str(&ticket_str) else {
                        tracing::warn!(
                            identity = %record.identity_hex,
                            "redial: stored connection card no longer parses"
                        );
                        continue;
                    };
                    crate::ui::spawn_dial_and_bookkeep(
                        s.clone(),
                        card,
                        directory.clone(),
                        connected_peers.clone(),
                        vault_session.clone(),
                        keyhive.clone(),
                        error_msg.clone(),
                        redial_unreachable.clone(),
                        None,
                    );
                }

                // Vault snapshot loop (ticket 008 Q3): the periodic fallback
                // behind the explicit mutation hooks.
                spawn_detached(async move {
                    loop {
                        tokio::time::sleep(SNAPSHOT_INTERVAL).await;
                        let (Some(session), Some(kh)) = (vault_session.get(), keyhive.get()) else {
                            continue;
                        };
                        match kh.archive_snapshot().await {
                            Ok(bytes) => {
                                if let Err(e) = session.store_snapshot(&bytes).await {
                                    tracing::warn!(error = %e, "vault: snapshot failed");
                                } else {
                                    tracing::debug!("vault: snapshot refreshed");
                                }
                            }
                            Err(e) => tracing::warn!(error = %e, "vault: archive export failed"),
                        }
                    }
                });
            }
            Err(e) => {
                error_msg.set(Some(e.to_string()));
                creating.set(false);
            }
        }
    });
}

/// One block of the document's block editor (ticket: the block editor
/// view). The kinds: `text`, `h1`..`h6`, `bullet`, `ordered`, `todo`,
/// `quote`, `table`. In the automerge document each block is a child
/// object of the doc root's `block_editor` list.
#[derive(Clone, Debug, Default, PartialEq, autosurgeon::Hydrate, autosurgeon::Reconcile)]
pub struct Block {
    /// The block kind (one of the kinds above).
    pub(crate) kind: String,
    /// The block's text (a table stores nothing here).
    pub(crate) text: String,
    /// A to-do's checkbox.
    pub(crate) checked: bool,
    /// A table's rows (the first row is the header);
    /// `None` for non-table blocks.
    pub(crate) rows: Option<Vec<Vec<String>>>,
}

impl Block {
    pub(crate) fn new(kind: &str, text: &str) -> Self {
        Self {
            kind: kind.to_string(),
            text: text.to_string(),
            checked: false,
            rows: None,
        }
    }
}

/// Demo document data (from the doc_binding phase, kept for reference).
#[derive(Clone, Default, PartialEq, autosurgeon::Hydrate, autosurgeon::Reconcile)]
pub struct DocData {
    title: String,
    body: String,
    /// The block editor's blocks (the body's structured form; legacy docs
    /// hydrate `None` before the editor seeds them).
    blocks: Option<Vec<Block>>,
}

/// The components available to the TSX entry through `app/native`.
#[native_module("app/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

/// The application root: vault screen until unlocked, then the dashboard.
#[component]
pub fn App() -> impl IntoElement {
    let keyhive = stored(None::<KeyhiveHandle>);
    let identity = signal(String::new());
    let creating = signal(false);
    let error_msg = signal(None::<String>);
    let contact_card = signal(String::new());
    let card_input = signal(String::new());

    // Namestore: created at the top level so its signal lives as long as
    // the component. Not inside a spawn task or when block. The binding
    // stays DISOWNED until boot mints or adopts the synced namestore doc
    // (Q5-a); petname operations before then report "not ready".
    let petname_entries = signal(Vec::<onomancy::NameEntry>::new());
    let namestore = stored(NameStoreBinding::new(petname_entries));
    let contact_records = signal(Vec::<directory::ContactRecord>::new());
    let directory = stored(DirectoryBinding::new(contact_records));
    let doc_name_input = signal(String::new());
    let doc_anchors = signal(Vec::<String>::new());
    let doc_handles = stored(Vec::<DocHandle>::new());
    let open_doc = signal(None::<usize>);
    let json_key_input = signal(String::new());
    let json_value_input = signal(String::new());

    // Access control state.
    let member_input = signal(String::new());
    let power_level = signal("read".to_string());
    // Editor guard (ticket 006): whether the local identity may edit the
    // currently-open document. UX only; enforcement is read-time
    // materialization.
    let can_edit = signal(false);

    // Vault state (ticket 008): durable stores, the registry, and the
    // unlock session.
    let stores = stored(None::<StoreBundle>);
    let vault_db = stored(None::<IdentityVault>);
    let vault_session = stored(None::<UnlockedVault>);
    let vault_id = stored(None::<String>);
    let vault_ids = signal(Vec::<String>::new());
    let vault_phase = signal(VaultPhase::Opening);
    let vault_error = signal(None::<String>);
    let password = signal(String::new());
    let password2 = signal(String::new());

    // P2P sync state.
    let sync_handle = stored(None::<SyncHandle>);
    let connection_card = signal(String::new());
    let connect_input = signal(String::new());
    let connected_peers = signal(Vec::<String>::new());
    let fetch_input = signal(String::new());
    // Wire telemetry (the per-contact readout rows): the tracker's newest
    // snapshot, forwarded from the sync runtime once the session boots.
    let telemetry = signal(crate::conn_telemetry::TelemetrySnapshot::default());

    // Endpoint identity (ticket 003 item C): contacts this launch could not
    // reach at their stored number, and the status of a queued rotation.
    let redial_unreachable = signal(Vec::<String>::new());
    let rotate_status = signal(None::<String>);

    // LAN discovery (ticket 003/013): the vault-payload opt-in, mirrored
    // into a signal so the Settings toggle reflects it; and the endpoint
    // ids discovered on the LAN while discovery is on.
    let lan_discovery = signal(false);
    let discovery = signal(false);
    let lan_peers = signal(Vec::<String>::new());
    let lan_status = signal(None::<String>);

    // The open Contact's full page (ticket 001 decision 5 / 002): the
    // address book's drill-in target, the `open_doc` pattern.
    let open_contact = signal(None::<String>);
    // The opened Contact's access to each document (anchor, power label):
    // hydrated by the address-book probe while a page is open (002
    // mechanics 9).
    let shared_docs = signal(Vec::<(String, String)>::new());

    // The address book's own affordances: the roster's search filter and
    // the quick-add panel (open flag + its ticket and petname fields).
    let roster_search = signal(String::new());
    let add_open = signal(false);
    let add_card_input = signal(String::new());
    let add_petname = signal(String::new());

    // The dashboard's active top-level tab (ticket 003 D3): Contacts /
    // Documents / Settings.
    let active_tab = signal(Tab::Contacts);

    // The share view (Admin-gated per document): the Admin gate, the open
    // state, its picker rows, and the apply-in-flight flag.
    let is_admin = signal(false);
    let share_open = signal(false);
    let share_rows = signal(Vec::<ui::ShareRow>::new());
    let saving = signal(false);

    // Channel(s) for connection notifications (accept loop → UI).
    // the introduction gate (accept loop → UI decision per connection).
    // Special-document republish is registered in `spawn_session_boot`,
    // after the documents bind — an effect registered here at first render
    // reads the bindings' Storeds untracked, never notices the docs
    // arriving, and never publishes (petnames/contacts were lost across
    // restarts).

    // Channel(s) for connection notifications (accept loop → UI).
    let (peer_tx, mut peer_rx) = tokio::sync::mpsc::channel::<String>(16);
    let (disconn_tx, mut disconn_rx) = tokio::sync::mpsc::channel::<String>(16);
    let (invite_tx, mut invite_rx) = tokio::sync::mpsc::channel::<crate::sync::InviteRequest>(16);
    // Endpoint lines delivered by the contacts exchange (accept loop → UI).
    let (peer_ticket_tx, mut peer_ticket_rx) =
        tokio::sync::mpsc::channel::<crate::sync::ConnectionCard>(16);
    {
        let connected_peers = connected_peers;
        spawn_detached(async move {
            while let Some(peer_id) = peer_rx.recv().await {
                connected_peers.update(|p| p.push(peer_id));
            }
        });
    }
    {
        let connected_peers = connected_peers;
        spawn_detached(async move {
            while let Some(peer_id) = disconn_rx.recv().await {
                connected_peers.update(|p| {
                    p.retain(|id| id != &peer_id);
                });
            }
        });
    }
    // The endpoint-line drain (ticket 003 item C): a peer's current line
    // arrives on every successful exchange. Known contacts get their stored
    // ticket re-aimed onto it right away; a first sighting's line is stashed
    // until the invite gate consents (then the new record carries a
    // redialable ticket instead of `None`).
    let exchanged_tickets = stored(std::collections::HashMap::<String, String>::new());
    {
        let directory = directory.clone();
        let exchanged_tickets = exchanged_tickets.clone();
        spawn_detached(async move {
            while let Some(line) = peer_ticket_rx.recv().await {
                let line_text = line.to_string();
                let refreshed =
                    directory.with(|d| refresh_known_ticket(d, &line.keyhive_id, &line_text));
                match refreshed {
                    Ok(true) => {}
                    // A first sighting waits behind the invite gate.
                    Ok(false) => {
                        exchanged_tickets.with(|m| m.insert(line.keyhive_id.clone(), line_text));
                    }
                    Err(e) => {
                        tracing::warn!(
                            error = %e,
                            "exchange: re-aiming the contact's ticket failed"
                        );
                    }
                }
            }
        });
    }
    // The introduction gate: known Contacts are admitted without a
    // prompt; a first dial shows the incoming invite and only on
    // acceptance registers the Contact (the session is already up — the
    // connection is closed on decline). The card exchange itself runs on
    // the contacts protocol, so grants work right after consent.
    {
        let directory = directory.clone();
        let exchanged_tickets = exchanged_tickets.clone();
        spawn_detached(async move {
            while let Some(request) = invite_rx.recv().await {
                let admitted = matches!(
                    directory.with(|d| consent_for(d, &request.peer_id)),
                    Consent::Admit
                );
                if admitted {
                    if request.reply.send(true).is_err() {
                        tracing::warn!("invite reply dropped by the sync accept task");
                    }
                    continue;
                }
                let directory = directory.clone();
                let exchanged_tickets = exchanged_tickets.clone();
                spawn_detached(async move {
                    let prompt = alert_dialog()
                        .title("Incoming Contact invite")
                        .description(format!(
                            "{}… wants to add you as a Contact.",
                            &request.peer_id[..12.min(request.peer_id.len())]
                        ))
                        .cancel("decline", "Decline")
                        .action("accept", "Accept")
                        .show();
                    let accepted = matches!(
                        prompt.await,
                        Ok(answer) if answer.action.as_deref() == Some("accept")
                    );
                    if request.reply.send(accepted).is_err() {
                        tracing::warn!("invite reply dropped by the sync accept task");
                    }
                    if !accepted {
                        return;
                    }
                    // The exchange delivered the peer's current endpoint
                    // line, so the accepted record can warm-redial them
                    // (ticket 003 item C) instead of sitting identity-only.
                    let peer_id = request.peer_id.clone();
                    let ticket = exchanged_tickets.with(|m| m.get(&peer_id).cloned());
                    let mut record = ContactRecord::empty(&peer_id);
                    record.ticket = ticket;
                    if let Err(e) = directory.with(|d| d.upsert_contact(&record)) {
                        tracing::warn!(error = %e, "invite: registering the contact failed");
                    }
                });
            }
        });
    }

    // Opening phase (ticket 008 P0): open the durable stores + vault
    // registry once, then route to Create or Unlock depending on what's on
    // disk. Opened exactly once — a second `StoreBundle::open` would fight
    // redb for the file lock.
    {
        let stores = stores;
        let vault_db = vault_db;
        let vault_id = vault_id;
        let vault_ids = vault_ids;
        let vault_phase = vault_phase;
        let vault_error = vault_error;
        spawn_detached(async move {
            let bundle = match StoreBundle::open(store_data_dir()) {
                Ok(bundle) => bundle,
                Err(e) => {
                    vault_error.set(Some(format!("store dir: {e}")));
                    return;
                }
            };
            match IdentityVault::open(&bundle.vault_path()).await {
                Ok(db) => {
                    let ids = db.list_ids().await.unwrap_or_default();
                    vault_ids.set(ids.clone());
                    match ids.first() {
                        Some(id) => {
                            vault_id.with(|v| *v = Some(id.clone()));
                            vault_db.with(|v| *v = Some(db));
                            stores.with(|s| *s = Some(bundle));
                            vault_phase.set(VaultPhase::Unlock);
                        }
                        None => {
                            vault_db.with(|v| *v = Some(db));
                            stores.with(|s| *s = Some(bundle));
                            vault_phase.set(VaultPhase::Create);
                        }
                    }
                }
                Err(e) => vault_error.set(Some(format!("vault open: {e}"))),
            }
        });
    }

    // One hand-over: every screen consumes `AppUi` (provided below) instead
    // of threading signal handles through parameter chains.
    let app_ui = ui::AppUi {
        keyhive: keyhive.clone(),
        sync_handle: sync_handle.clone(),
        identity: identity.clone(),
        creating: creating.clone(),
        error_msg: error_msg.clone(),
        stores: stores.clone(),
        vault_db: vault_db.clone(),
        vault_session: vault_session.clone(),
        vault_id: vault_id.clone(),
        vault_ids: vault_ids.clone(),
        vault_phase: vault_phase.clone(),
        vault_error: vault_error.clone(),
        password: password.clone(),
        password2: password2.clone(),
        namestore: namestore.clone(),
        directory: directory.clone(),
        contact_records: contact_records.clone(),
        open_contact: open_contact.clone(),
        shared_docs: shared_docs.clone(),
        roster_search: roster_search.clone(),
        add_open: add_open.clone(),
        add_card_input: add_card_input.clone(),
        add_petname: add_petname.clone(),
        doc_anchors: doc_anchors.clone(),
        doc_handles: doc_handles.clone(),
        open_doc: open_doc.clone(),
        fetch_input: fetch_input.clone(),
        json_key_input: json_key_input.clone(),
        json_value_input: json_value_input.clone(),
        member_input: member_input.clone(),
        power_level: power_level.clone(),
        can_edit: can_edit.clone(),
        is_admin: is_admin.clone(),
        share_open: share_open.clone(),
        share_rows: share_rows.clone(),
        saving: saving.clone(),
        connection_card: connection_card.clone(),
        card_input: card_input.clone(),
        connect_input: connect_input.clone(),
        connected_peers: connected_peers.clone(),
        redial_unreachable: redial_unreachable.clone(),
        rotate_status: rotate_status.clone(),
        lan_discovery: lan_discovery.clone(),
        lan_peers: lan_peers.clone(),
        lan_status: lan_status.clone(),
        discovery: discovery.clone(),
        telemetry: telemetry.clone(),
        peer_tx: peer_tx.clone(),
        disconn_tx: disconn_tx.clone(),
        invite_tx: invite_tx.clone(),
        peer_ticket_tx: peer_ticket_tx.clone(),
        active_tab: active_tab.clone(),
    };
    provide_context(app_ui.clone());

    // The app's one window, declared in the tree (window model v2): the
    // platform's host window is invisible, so the app owns its windows.
    app_window()
        .id("main")
        .title("Galvanized")
        .default_size(size(px(480.0), px(640.0)))
        .content(move || {
            view()
                .flex_1()
                .bg(move || theme().background)
                .text_color(move || theme().foreground)
                // No whole-screen scroll: the vault keeps its own scroll
                // here; the dashboard's shell (shell.rs) scrolls only its
                // pane, so the tab strip / sidebar stay put (step 7).
                .child(
                    when(
                        move || identity.get().is_empty(),
                        // Vault screens (ticket 008): create or unlock,
                        // then the session boots and the dashboard shows.
                        // Both self-serve the app state from context.
                        move || {
                            scroll()
                                .flex_1()
                                .child(view().gap_4().px_6().py_4().child(vault_screen_view()))
                        },
                    )
                    .otherwise(move || dashboard_view()),
                )
                // The error norms: the session's failures surface as the
                // notices layer (toasts/errors.rs), a floating stack over the
                // scroll (absolute, so it stays put).
                .child(ui::notices_layer(error_msg.clone()))
        })
}
