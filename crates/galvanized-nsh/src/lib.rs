//! The application's Rust UI, shared by the native and TSX entry points.
//!
//! The app has two screens:
//! - **Onboarding**: no keyhive exists yet. A "Create Keyhive" button
//!   generates a fresh Ed25519 identity.
//! - **Dashboard**: the keyhive is created. Shows the identity, lets the
//!   user generate a contact card, paste a remote contact card to register
//!   a contact, and create documents with petnames (Onomancy name system).

mod decompose;
mod doc_binding;
mod keyhive;
mod onomancy;
mod sync;
mod ui;

use doc_binding::DocHandle;
use keyhive::KeyhiveHandle;
use nsh_base::theme;
use nsh_core::prelude::*;
use onomancy::NameStoreBinding;
use sync::SyncHandle;

use crate::ui::{dashboard_view, onboarding_view};

/// Spawn a task under a detached owner, so it survives `when` block re-renders.
///
/// Without this, a `spawn` task that writes to a signal can trigger a
/// `when` re-run that disposes the task's owner — and the next signal
/// write panics with "a signal read or written after its owner was
/// disposed". A detached owner is never disposed.
fn spawn_detached<T: 'static>(future: impl Future<Output = T> + 'static) -> Spawned<T> {
    Owner::detached().run(|| spawn(future))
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

/// The application root: onboarding until a Keyhive is created, then the
/// dashboard.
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

    // Channel for incoming connection notifications (accept loop → UI).
    let (peer_tx, mut peer_rx) = tokio::sync::mpsc::channel::<String>(16);
    // Spawn a detached task that receives peer IDs from the accept loop
    // and updates the connected_peers signal. This bridges the tokio
    // accept loop (on a tokio thread) to the NSH reactive system (on
    // the engine thread).
    {
        let connected_peers = connected_peers;
        spawn_detached(async move {
            while let Some(peer_id) = peer_rx.recv().await {
                connected_peers.update(|p| p.push(peer_id));
            }
        });
    }

    // Live-sync receiver task is spawned inside SyncHandle::create
    // (after the heads channel is created). See below.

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
                            onboarding_view(creating, error_msg, {
                                let keyhive = keyhive;
                                let identity = identity;
                                let namestore = namestore;
                                let creating = creating;
                                let error_msg = error_msg;
                                let sync_handle = sync_handle;
                                let peer_tx = peer_tx.clone();
                                move || {
                                    let tx = peer_tx.clone();
                                    creating.set(true);
                                    error_msg.set(None);
                                    spawn_detached(async move {
                                        match KeyhiveHandle::create().await {
                                            Ok((handle, signer_bytes)) => {
                                                identity.set(handle.identity_hex());
                                                keyhive.with(|kh| *kh = Some(handle.clone()));
                                                // Create the p2p sync handle in the background,
                                                // sharing the same signing key so SubPeerId == Keyhive identity.
                                                match SyncHandle::create(tx, signer_bytes, handle.hive()).await {
                                                    Ok((s, heads_rx)) => {
                                                        sync_handle.with(|sh| *sh = Some(s));
                                                        // Spawn the live-sync receiver task:
                                                        // when RemoteHeadsObserver fires
                                                        // (remote peer pushed new data),
                                                        // re-fetch all documents and replace.
                                                        let sync_handle = sync_handle;
                                                        let doc_handles = doc_handles;
                                                        let doc_anchors = doc_anchors;
                                                        spawn_detached(async move {
                                                            let mut heads_rx = heads_rx;
                                                            while let Some((sed_id, _heads)) =
                                                                heads_rx.recv().await
                                                            {
                                                                // Coalesce: sync answers arrive in
                                                                // bursts (a publish echoes on every
                                                                // connection), so drain the channel and
                                                                // fetch each touched doc once per batch.
                                                                let mut ids = vec![sed_id];
                                                                while let Ok((id, _)) =
                                                                    heads_rx.try_recv()
                                                                {
                                                                    ids.push(id);
                                                                }
                                                                ids.sort();
                                                                ids.dedup();

                                                                tracing::info!(
                                                                    count = ids.len(),
                                                                    "live-sync: remote heads update received"
                                                                );
                                                                let sh =
                                                                    sync_handle.with(|s| s.clone());
                                                                let handles = doc_handles
                                                                    .with(|v| v.clone());
                                                                let anchors = doc_anchors.get();
                                                                if let Some(sh) = sh {
                                                                    for id in ids {
                                                                        // Refetch only the doc the
                                                                        // notification is about.
                                                                        let handle = handles
                                                                            .iter()
                                                                            .enumerate()
                                                                            .find_map(|(i, h)| {
                                                                                anchors.get(i).and_then(|a| {
                                                                                    match onomancy::parse_anchor(a) {
                                                                                        Ok(anchor) if anchor.verifying_key().to_bytes() == *id.as_bytes() => Some(h.clone()),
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
                                                                                        tracing::info!("live-sync: merged remote changes");
                                                                                    }
                                                                                }
                                                                                Ok(None) => {}
                                                                                Err(e) => tracing::warn!(?e, "live-sync fetch failed"),
                                                                            }
                                                                        });
                                                                    }
                                                                }
                                                            }
                                                        });
                                                    }
                                                    Err(e) => error_msg.set(Some(e.to_string())),
                                                }
                                                creating.set(false);
                                            }
                                            Err(e) => {
                                                error_msg.set(Some(e.to_string()));
                                                creating.set(false);
                                            }
                                        }
                                    });
                                }
                            })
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
                        )
                    }),
                ),
            ),
        )
}
