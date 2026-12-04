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

mod decompose;
mod doc_binding;
mod keyhive;
mod onomancy;
mod sync;
mod ui;

use doc_binding::DocHandle;
use galvanized_store::{StoreBundle, data_dir as store_data_dir};
use galvanized_vault::{UnlockedVault, Vault as IdentityVault};
use keyhive::KeyhiveHandle;
use nsh_base::theme;
use nsh_core::prelude::*;
use onomancy::NameStoreBinding;
use sync::SyncHandle;

use crate::ui::{dashboard_view, vault_screen_view};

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

/// Bring the session online (ticket 008): `SyncHandle::create` over the
/// durable `StoreBundle`, the live-sync receiver loop, and the startup
/// sweep re-materializing every known document from the durable blob store.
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
    stores: StoreBundle,
    tx: tokio::sync::mpsc::Sender<String>,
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
        match SyncHandle::create(tx, signer_key, handle.hive(), stores).await {
            Ok((s, heads_rx)) => {
                sync_handle.with(|sh| *sh = Some(s));
                identity.set(handle.identity_hex());
                creating.set(false);

                // Live-sync receiver (ticket 004): when the
                // RemoteHeadsObserver fires (a remote peer pushed new data),
                // re-fetch the touched document and CRDT-merge it — never
                // replace (KNOWN_TRAPS: local keystrokes must survive).
                {
                    let sync_handle = sync_handle.clone();
                    let doc_handles = doc_handles.clone();
                    let doc_anchors = doc_anchors.clone();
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
                            if let Some(sh) = sh {
                                for id in ids {
                                    // Refetch only the doc the notification
                                    // names (per-doc refetch, ticket 004).
                                    let handle = handles.iter().enumerate().find_map(|(i, h)| {
                                        anchors.get(i).and_then(|a| {
                                            match onomancy::parse_anchor(a) {
                                                Ok(anchor)
                                                    if anchor.verifying_key().to_bytes()
                                                        == *id.as_bytes() =>
                                                {
                                                    Some(h.clone())
                                                }
                                                _ => None,
                                            }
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
                                                    tracing::info!(
                                                        "live-sync: merged remote changes"
                                                    );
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
                        }
                    });
                }

                // Startup sweep (ticket 008 Q4): re-materialize every known
                // document from the durable blob store. The anchors list
                // doubles as the doc registry. Immediate (local disk only):
                // `materialize_local` stops at the scan marker instead of
                // the live fetch's peer-round collect window.
                let s = sync_handle.with(|sh| sh.clone());
                if let Some(s) = s {
                    for id in s.sedimentree_ids().await {
                        let anchor_hex = hex::encode(id.as_bytes());
                        let already_listed =
                            doc_anchors.get_untracked().iter().any(
                                |a| match onomancy::parse_anchor(a) {
                                    Ok(anchor) => {
                                        hex::encode(anchor.verifying_key().to_bytes()) == anchor_hex
                                    }
                                    Err(_) => false,
                                },
                            );
                        if already_listed {
                            continue;
                        }
                        match s.materialize_local(id).await {
                            Ok(Some(doc)) => {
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
                            Ok(None) => tracing::debug!(
                                id = ?id,
                                "startup sweep: doc has nothing renderable yet"
                            ),
                            Err(e) => tracing::warn!(
                                error = %e,
                                id = ?id,
                                "startup sweep: fetch failed"
                            ),
                        }
                    }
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

/// Demo document data (from the doc_binding phase, kept for reference).
#[derive(Clone, Default, PartialEq, autosurgeon::Hydrate, autosurgeon::Reconcile)]
pub struct DocData {
    title: String,
    body: String,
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
    let contacts = signal(Vec::<String>::new());

    // Namestore: created at the top level so its signal lives as long as
    // the component. Not inside a spawn task or when block.
    let namestore = stored(NameStoreBinding::new());
    let doc_name_input = signal(String::new());
    let petname_input = signal(String::new());
    let anchor_input = signal(String::new());
    let doc_anchors = signal(Vec::<String>::new());
    let doc_handles = stored(Vec::<DocHandle>::new());
    let open_doc = signal(None::<usize>);
    let json_key_input = signal(String::new());
    let json_value_input = signal(String::new());

    // P2P sync state.
    let sync_handle = stored(None::<SyncHandle>);
    let connection_card = signal(String::new());
    let connect_input = signal(String::new());
    let connected_peers = signal(Vec::<String>::new());
    let fetch_input = signal(String::new());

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
    let vault_phase = signal(VaultPhase::Opening);
    let vault_error = signal(None::<String>);
    let password = signal(String::new());
    let password2 = signal(String::new());

    // Channel for incoming connection notifications (accept loop → UI).
    let (peer_tx, mut peer_rx) = tokio::sync::mpsc::channel::<String>(16);
    {
        let connected_peers = connected_peers;
        spawn_detached(async move {
            while let Some(peer_id) = peer_rx.recv().await {
                connected_peers.update(|p| p.push(peer_id));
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
                Ok(db) => match db.first_id().await {
                    Ok(Some(id)) => {
                        vault_id.with(|v| *v = Some(id));
                        vault_db.with(|v| *v = Some(db));
                        stores.with(|s| *s = Some(bundle));
                        vault_phase.set(VaultPhase::Unlock);
                    }
                    Ok(None) => {
                        vault_db.with(|v| *v = Some(db));
                        stores.with(|s| *s = Some(bundle));
                        vault_phase.set(VaultPhase::Create);
                    }
                    Err(e) => vault_error.set(Some(format!("vault registry: {e}"))),
                },
                Err(e) => vault_error.set(Some(format!("vault open: {e}"))),
            }
        });
    }

    view()
        .flex_1()
        .bg(move || theme().background)
        .text_color(move || theme().foreground)
        .child(
            scroll().flex_1().child(
                view().gap_4().px_6().py_4().child(
                    when(
                        move || identity.get().is_empty(),
                        move || {
                            // Vault screens (ticket 008): create or unlock,
                            // then the session boots and the dashboard shows.
                            vault_screen_view(
                                vault_phase,
                                password,
                                password2,
                                creating,
                                vault_error,
                                vault_db,
                                stores,
                                vault_id,
                                vault_session,
                                keyhive,
                                identity,
                                sync_handle,
                                doc_handles.clone(),
                                doc_anchors.clone(),
                                peer_tx.clone(),
                            )
                        },
                    )
                    .otherwise(move || {
                        dashboard_view(
                            identity,
                            contact_card,
                            card_input,
                            contacts,
                            petname_input,
                            anchor_input,
                            doc_anchors,
                            doc_handles,
                            open_doc,
                            json_key_input,
                            json_value_input,
                            namestore,
                            sync_handle,
                            connection_card,
                            connect_input,
                            connected_peers,
                            fetch_input,
                            member_input,
                            power_level,
                            can_edit,
                            error_msg,
                            keyhive,
                            vault_session,
                        )
                    }),
                ),
            ),
        )
}
