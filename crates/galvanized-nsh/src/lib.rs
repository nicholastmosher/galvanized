//! The application's Rust UI, shared by the native and TSX entry points.
//!
//! The app has two screens:
//! - **Onboarding**: no keyhive exists yet. A "Create Keyhive" button
//!   generates a fresh Ed25519 identity.
//! - **Dashboard**: the keyhive is created. Shows the identity, lets the
//!   user generate a contact card, paste a remote contact card to register
//!   a contact, and create documents with petnames (Onomancy name system).

mod doc_binding;
mod keyhive;
mod onomancy;
mod sync;

use doc_binding::{DocHandle, DocView, JsonDocView, JsonValue};
use keyhive::KeyhiveHandle;
use nsh_base::theme;
use nsh_core::prelude::*;
use onomancy::NameStoreBinding;
use std::time::Duration;
use sync::{ConnectionCard, SyncHandle};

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
                                            Ok(handle) => {
                                                identity.set(handle.identity_hex());
                                                keyhive.with(|kh| *kh = Some(handle));
                                                // Create the p2p sync handle in the background.
                                                match SyncHandle::create(tx).await {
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
                                                            while let Some((_sed_id, _heads)) = heads_rx.recv().await {
                                                                tracing::info!("live-sync: remote heads update received");
                                                                let sh = sync_handle.with(|s| s.clone());
                                                                let handles = doc_handles.with(|v| v.clone());
                                                                let anchors = doc_anchors.get();
                                                                if let Some(sh) = sh {
                                                                    for (_i, handle) in handles.iter().enumerate() {
                                                                        if let Some(anchor_str) = anchors.get(_i) {
                                                                            if let Ok(anchor) = onomancy::parse_anchor(anchor_str) {
                                                                                let sed_id = sedimentree_core::id::SedimentreeId::new(
                                                                                    anchor.verifying_key().to_bytes(),
                                                                                );
                                                                                let handle = handle.clone();
                                                                                let sh = sh.clone();
                                                                                spawn_detached(async move {
                                                                                    match sh.fetch_document(sed_id).await {
                                                                                        Ok(Some(new_doc)) => handle.replace_doc(new_doc),
                                                                                        Ok(None) => {}
                                                                                        Err(e) => tracing::warn!(?e, "live-sync fetch failed"),
                                                                                    }
                                                                                });
                                                                            }
                                                                        }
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
                            error_msg,
                            keyhive,
                        )
                    }),
                ),
            ),
        )
}

/// The onboarding screen: a single "Create Keyhive" button.
fn onboarding_view(
    creating: Signal<bool>,
    error_msg: Signal<Option<String>>,
    on_create: impl Fn() + 'static,
) -> View {
    view()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_4()
        .child(
            text("GalvaniZed")
                .text_size(px(32.0))
                .text_color(move || theme().foreground),
        )
        .child(
            text("Create a new Keyhive to get started.\nThis generates a fresh Ed25519 identity.")
                .text_color(move || theme().muted_foreground),
        )
        .child(action_button(
            move || {
                if creating.get() {
                    "Creating..."
                } else {
                    "Create Keyhive"
                }
            },
            move || theme().primary,
            move || theme().primary_foreground,
            on_create,
        ))
        .child(when(
            move || error_msg.get().is_some(),
            move || {
                text(move || error_msg.get().unwrap_or_default())
                    .text_color(move || theme().destructive)
                    .text_size(px(14.0))
            },
        ))
}

/// The dashboard: identity, contact card, contacts, named documents.
#[allow(clippy::too_many_arguments)]
fn dashboard_view(
    identity: Signal<String>,
    contact_card: Signal<String>,
    card_input: Signal<String>,
    contacts: Signal<Vec<String>>,
    petname_input: Signal<String>,
    anchor_input: Signal<String>,
    doc_anchors: Signal<Vec<String>>,
    doc_handles: Stored<Vec<DocHandle>>,
    open_doc: Signal<Option<usize>>,
    json_key_input: Signal<String>,
    json_value_input: Signal<String>,
    namestore: Stored<NameStoreBinding>,
    sync_handle: Stored<Option<SyncHandle>>,
    connection_card: Signal<String>,
    connect_input: Signal<String>,
    connected_peers: Signal<Vec<String>>,
    fetch_input: Signal<String>,
    member_input: Signal<String>,
    power_level: Signal<String>,
    error_msg: Signal<Option<String>>,
    keyhive: Stored<Option<KeyhiveHandle>>,
) -> View {
    view()
        .gap_4()
        // ── Identity ──
        .child(section("Identity", {
            view()
                .gap_1()
                .child(
                    text("Your identity (Ed25519 verifying key):")
                        .text_size(px(14.0))
                        .text_color(move || theme().muted_foreground),
                )
                .child(hex_text(identity.get(), 16).text_size(px(16.0)))
        }))
        // ── Contact Card ──
        .child(section("Contact Card", {
            let keyhive = keyhive;
            view()
                .gap_2()
                .child(action_button(
                    "Generate Contact Card",
                    move || theme().secondary,
                    move || theme().secondary_foreground,
                    {
                        let keyhive = keyhive;
                        let contact_card = contact_card;
                        let error_msg = error_msg;
                        move || {
                            let handle = keyhive.with(|kh| kh.clone());
                            if let Some(h) = handle {
                                spawn_detached(async move {
                                    match h.generate_contact_card().await {
                                        Ok(card) => contact_card.set(card),
                                        Err(e) => error_msg.set(Some(e.to_string())),
                                    }
                                });
                            }
                        }
                    },
                ))
                .child(when(
                    move || !contact_card.get().is_empty(),
                    move || {
                        view()
                            .gap_1()
                            .child(
                                text("Your contact card (share this with peers):")
                                    .text_size(px(14.0))
                                    .text_color(move || theme().muted_foreground),
                            )
                            .child(hex_text(contact_card.get(), 32).text_size(px(13.0)))
                    },
                ))
        }))
        // ── Add Contact ──
        .child(section("Add Contact", {
            let keyhive = keyhive;
            view()
                .gap_2()
                .child(
                    nsh_core::element::input()
                        .value(move || card_input.get())
                        .on_change(move |v: &str| card_input.set(v.to_owned()))
                        .placeholder("Paste a contact card hex..."),
                )
                .child(action_button(
                    "Add Contact",
                    move || theme().secondary,
                    move || theme().secondary_foreground,
                    {
                        let keyhive = keyhive;
                        let card_input = card_input;
                        let contacts = contacts;
                        let error_msg = error_msg;
                        move || {
                            let card_hex = card_input.get_untracked();
                            if card_hex.is_empty() {
                                return;
                            }
                            let handle = keyhive.with(|kh| kh.clone());
                            if let Some(h) = handle {
                                spawn_detached(async move {
                                    match h.receive_contact_card(&card_hex).await {
                                        Ok(id) => {
                                            contacts.update(|c| c.push(id));
                                            card_input.set(String::new());
                                        }
                                        Err(e) => error_msg.set(Some(e.to_string())),
                                    }
                                });
                            }
                        }
                    },
                ))
                .child(when(
                    move || !contacts.get().is_empty(),
                    move || {
                        view()
                            .gap_1()
                            .child(
                                text("Known contacts:")
                                    .text_size(px(14.0))
                                    .text_color(move || theme().muted_foreground),
                            )
                            .children(contacts.get().iter().map(|c| hex_text(c.clone(), 16)))
                    },
                ))
        }))
        // ── Documents ──
        .child(section("Documents", {
            let keyhive = keyhive;
            let doc_anchors = doc_anchors;
            let doc_handles = doc_handles;
            let open_doc = open_doc;
            let error_msg = error_msg;
            view()
                .gap_2()
                .child(
                    text("Generate a new document by anchor:")
                        .text_size(px(14.0))
                        .text_color(move || theme().muted_foreground),
                )
                .child(action_button(
                    "Generate Document",
                    move || theme().primary,
                    move || theme().primary_foreground,
                    {
                        let keyhive = keyhive;
                        let doc_anchors = doc_anchors;
                        let doc_handles = doc_handles;
                        let sync_handle = sync_handle;
                        let error_msg = error_msg;
                        move || {
                            let handle = keyhive.with(|kh| kh.clone());
                            if let Some(h) = handle {
                                spawn_detached(async move {
                                    match h.create_document().await {
                                        Ok(doc_id_hex) => {
                                            match onomancy::hex_to_doc_anchor(&doc_id_hex) {
                                                Ok(a) => {
                                                    doc_anchors.update(|v| {
                                                        v.push(format!("automerge:{a}"))
                                                    });
                                                    let doc_handle = DocHandle::new();
                                                    // Publish the empty Automerge doc to subduction.
                                                    let sh = sync_handle.with(|s| s.clone());
                                                    if let Some(sh) = sh {
                                                        let sed_id = sync::hex_to_sed_id(&doc_id_hex);
                                                        let doc = doc_handle.read(|am| am.clone());
                                                        if let Err(e) = sh.publish_document(&doc, sed_id).await {
                                                            tracing::warn!(?e, "failed to publish document");
                                                        }
                                                    }
                                                    doc_handles.with(|v| v.push(doc_handle));
                                                }
                                                Err(e) => error_msg.set(Some(e.to_string())),
                                            }
                                        }
                                        Err(e) => error_msg.set(Some(e.to_string())),
                                    }
                                });
                            }
                        }
                    },
                ))
                .child(when(
                    move || !doc_anchors.get().is_empty(),
                    move || {
                        let doc_anchors = doc_anchors;
                        let open_doc = open_doc;
                        view()
                            .gap_1()
                            .child(
                                text("Generated documents (click to open):")
                                    .text_size(px(14.0))
                                    .text_color(move || theme().muted_foreground),
                            )
                            .children({
                                doc_anchors
                                    .get()
                                    .iter()
                                    .enumerate()
                                    .map(|(i, a)| {
                                        let a = a.to_string();
                                        let open_doc = open_doc;
                                        view()
                                            .flex_row()
                                            .gap_2()
                                            .items_center()
                                            .child(
                                                view()
                                                    .flex_1()
                                                    .px_2()
                                                    .py_1()
                                                    .rounded(px(4.0))
                                                    .hover(|s| s.bg(move || theme().muted))
                                                    .active(|s| s.bg(move || theme().accent))
                                                    .on_press(move || open_doc.set(Some(i)))
                                                    .child(
                                                        // Show the full anchor (no truncation)
                                                        // so text selection + Ctrl+C works.
                                                        text(a.clone())
                                                            .text_size(px(11.0))
                                                            .text_color(move || theme().accent),
                                                    ),
                                            )
                                            .child(action_button(
                                                "Copy",
                                                move || theme().secondary,
                                                move || theme().secondary_foreground,
                                                move || set_clipboard(a.to_string()),
                                            ))
                                    })
                                    .collect::<Vec<_>>()
                            })
                    },
                ))
                // Fetch document from a remote peer
                .child(
                    nsh_core::element::input()
                        .value(move || fetch_input.get())
                        .on_change(move |v: &str| fetch_input.set(v.to_owned()))
                        .placeholder("Paste a doc anchor to fetch (automerge:...)..."),
                )
                .child(action_button(
                    "Fetch Document",
                    move || theme().secondary,
                    move || theme().secondary_foreground,
                    {
                        let sync_handle = sync_handle;
                        let doc_anchors = doc_anchors;
                        let doc_handles = doc_handles;
                        let fetch_input = fetch_input;
                        let error_msg = error_msg;
                        move || {
                            let raw = fetch_input.get_untracked();
                            if raw.is_empty() {
                                return;
                            }
                            let sh = sync_handle.with(|s| s.clone());
                            if let Some(sh) = sh {
                                spawn_detached(async move {
                                    // Parse the anchor to get the doc ID.
                                    match onomancy::parse_anchor(&raw) {
                                        Ok(anchor) => {
                                            // The doc anchor's verifying key bytes are the sedimentree ID.
                                            let key_bytes = anchor.verifying_key().to_bytes();
                                            let sed_id = sedimentree_core::id::SedimentreeId::new(key_bytes);
                                            tracing::info!(?sed_id, "fetch: fetching document");
                                            match sh.fetch_document(sed_id).await {
                                                Ok(Some(doc)) => {
                                                    let handle = DocHandle::from_doc(doc);
                                                    doc_handles.with(|v| v.push(handle));
                                                    doc_anchors.update(|v| v.push(raw.clone()));
                                                    fetch_input.set(String::new());
                                                }
                                                Ok(None) => {
                                                    error_msg.set(Some("document not found on any connected peer".to_string()));
                                                }
                                                Err(e) => error_msg.set(Some(e.to_string())),
                                            }
                                        }
                                        Err(e) => error_msg.set(Some(e.to_string())),
                                    }
                                });
                            }
                        }
                    },
                ))
        }))
        .child(section("Petnames", {
            let namestore = namestore;
            let error_msg = error_msg;
            view()
                .gap_2()
                .child(
                    text("Assign a petname to an existing document by its anchor:")
                        .text_size(px(14.0))
                        .text_color(move || theme().muted_foreground),
                )
                .child(
                    nsh_core::element::input()
                        .value(move || petname_input.get())
                        .on_change(move |v: &str| petname_input.set(v.to_owned()))
                        .placeholder("Petname (e.g. alice, team/blog)..."),
                )
                .child(
                    nsh_core::element::input()
                        .value(move || anchor_input.get())
                        .on_change(move |v: &str| anchor_input.set(v.to_owned()))
                        .placeholder("Doc anchor (automerge:...)..."),
                )
                .child(action_button(
                    "Assign Petname",
                    move || theme().primary,
                    move || theme().primary_foreground,
                    {
                        let namestore = namestore;
                        let petname_input = petname_input;
                        let anchor_input = anchor_input;
                        let error_msg = error_msg;
                        move || {
                            let petname = petname_input.get_untracked();
                            let anchor_str = anchor_input.get_untracked();
                            if petname.is_empty() || anchor_str.is_empty() {
                                return;
                            }
                            let ns = namestore.with(|ns| ns.clone());
                            match onomancy::parse_anchor(&anchor_str) {
                                Ok(anchor) => {
                                    if let Err(e) = ns.pin(&petname, &anchor) {
                                        error_msg.set(Some(e.to_string()));
                                    } else {
                                        petname_input.set(String::new());
                                        anchor_input.set(String::new());
                                    }
                                }
                                Err(e) => error_msg.set(Some(e.to_string())),
                            }
                        }
                    },
                ))
                .child(when(
                    move || namestore.with(|ns| ns.entries().get().len()) > 0,
                    move || {
                        let namestore = namestore;
                        view()
                            .gap_1()
                            .child(
                                text("Named documents:")
                                    .text_size(px(14.0))
                                    .text_color(move || theme().muted_foreground),
                            )
                            .children({
                                let ns = namestore.with(|ns| ns.clone());
                                ns.entries()
                                    .get()
                                    .into_iter()
                                    .map(|e| {
                                        let path = e.path.clone();
                                        let target = e.target.clone();
                                        view()
                                            .flex_row()
                                            .gap_2()
                                            .items_center()
                                            .child(
                                                text(path)
                                                    .text_size(px(14.0))
                                                    .text_color(move || theme().foreground),
                                            )
                                            .child(
                                                text("→")
                                                    .text_color(move || theme().muted_foreground),
                                            )
                                            .child(hex_text(target, 24).text_size(px(13.0)))
                                    })
                                    .collect::<Vec<_>>()
                            })
                    },
                ))
        }))
        // ── Connections (p2p) ──
        .child(section("Connections", {
            let sync_handle = sync_handle;
            let keyhive = keyhive;
            let connection_card = connection_card;
            let connect_input = connect_input;
            let connected_peers = connected_peers;
            let error_msg = error_msg;
            view()
                .gap_2()
                // Generate connection card
                .child(action_button(
                    "Generate Connection Card",
                    move || theme().secondary,
                    move || theme().secondary_foreground,
                    {
                        let sync_handle = sync_handle;
                        let keyhive = keyhive;
                        let connection_card = connection_card;
                        let error_msg = error_msg;
                        move || {
                            let sh = sync_handle.with(|s| s.clone());
                            let kh = keyhive.with(|k| k.clone());
                            if let (Some(sh), Some(kh)) = (sh, kh) {
                                spawn_detached(async move {
                                    match kh.generate_contact_card().await {
                                        Ok(card_hex) => {
                                            let card = sh.connection_card(&card_hex);
                                            connection_card.set(card.to_string());
                                        }
                                        Err(e) => error_msg.set(Some(e.to_string())),
                                    }
                                });
                            }
                        }
                    },
                ))
                .child(when(
                    move || !connection_card.get().is_empty(),
                    move || {
                        let connection_card = connection_card;
                        view()
                            .gap_1()
                            .child(
                                text("Your connection card (share with a peer):")
                                    .text_size(px(14.0))
                                    .text_color(move || theme().muted_foreground),
                            )
                            .child(hex_text(connection_card.get(), 32).text_size(px(13.0)))
                    },
                ))
                // Connect to a peer
                .child(
                    nsh_core::element::input()
                        .value(move || connect_input.get())
                        .on_change(move |v: &str| connect_input.set(v.to_owned()))
                        .placeholder("Paste a connection card..."),
                )
                .child(action_button(
                    "Connect",
                    move || theme().primary,
                    move || theme().primary_foreground,
                    {
                        let sync_handle = sync_handle;
                        let keyhive = keyhive;
                        let connect_input = connect_input;
                        let connected_peers = connected_peers;
                        let error_msg = error_msg;
                        move || {
                            let raw = connect_input.get_untracked();
                            if raw.is_empty() {
                                return;
                            }
                            let sh = sync_handle.with(|s| s.clone());
                            let kh = keyhive.with(|k| k.clone());
                            if let (Some(sh), Some(kh)) = (sh, kh) {
                                match ConnectionCard::from_str(&raw) {
                                    Ok(card) => {
                                        tracing::info!(
                                            endpoints = ?card.endpoints,
                                            "connect: parsed connection card"
                                        );
                                        spawn_detached(async move {
                                            // 1. Receive the contact card (register identity).
                                            tracing::info!("connect: receiving contact card");
                                            if let Err(e) =
                                                kh.receive_contact_card(&card.contact_card).await
                                            {
                                                tracing::error!(?e, "connect: receive_contact_card failed");
                                                error_msg.set(Some(e.to_string()));
                                                return;
                                            }
                                            tracing::info!("connect: contact card received, dialing");
                                            // 2. Dial the endpoint.
                                            let addr = match card.endpoints.first() {
                                                Some(addr) => addr.clone(),
                                                None => {
                                                    error_msg.set(Some(
                                                        "connection card has no endpoints"
                                                            .to_string(),
                                                    ));
                                                    return;
                                                }
                                            };
                                            match sh.dial(addr).await {
                                                Ok(peer_id) => {
                                                    tracing::info!(peer_id = %peer_id, "connect: dial succeeded");
                                                    connected_peers
                                                        .update(|p| p.push(peer_id.to_string()));
                                                    connect_input.set(String::new());
                                                }
                                                Err(e) => {
                                                    tracing::error!(?e, "connect: dial failed");
                                                    error_msg.set(Some(e.to_string()));
                                                }
                                            }
                                        });
                                    }
                                    Err(e) => {
                                        tracing::error!(?e, "connect: failed to parse connection card");
                                        error_msg.set(Some(e.to_string()));
                                    }
                                }
                            }
                        }
                    },
                ))
                .child(when(
                    move || !connected_peers.get().is_empty(),
                    move || {
                        view()
                            .gap_1()
                            .child(
                                text("Connected peers:")
                                    .text_size(px(14.0))
                                    .text_color(move || theme().muted_foreground),
                            )
                            .children(
                                connected_peers
                                    .get()
                                    .iter()
                                    .map(|p| text(format!("* {p}")).text_size(px(13.0))),
                            )
                    },
                ))
        }))
        // ── Error display ──
        .child(when(
            move || error_msg.get().is_some(),
            move || {
                view()
                    .px_4()
                    .py_2()
                    .rounded(px(8.0))
                    .bg(move || theme().destructive)
                    .child(
                        text(move || error_msg.get().unwrap_or_default())
                            .text_color(move || theme().popover_foreground)
                            .text_size(px(14.0)),
                    )
            },
        ))
        // ── Typed Document Editor (when a document is open) ──
        .child(when(
            move || open_doc.get().is_some(),
            move || {
                let idx = open_doc.get().unwrap_or(0);
                let handles = doc_handles.with(|v| v.clone());
                if let Some(handle) = handles.get(idx) {
                    let typed_view = DocView::<DocData>::new(handle.clone());

                    // Auto-republish: when the doc changes (version bumps),
                    // re-publish to subduction so remote peers can fetch it.
                    let sh = sync_handle.with(|s| s.clone());
                    let anchor_str = doc_anchors.get().get(idx).cloned();
                    if let (Some(sh), Some(anchor_str)) = (sh, anchor_str) {
                        if let Ok(anchor) = onomancy::parse_anchor(&anchor_str) {
                            let sed_id = sedimentree_core::id::SedimentreeId::new(
                                anchor.verifying_key().to_bytes(),
                            );
                            let rep_handle = handle.clone();
                            let rep_sh = sh;
                            let rep_version = handle.version();
                            effect(move || {
                                rep_version.get();
                                let h = rep_handle.clone();
                                let s = rep_sh.clone();
                                spawn_detached(async move {
                                    let doc = h.read(|am| am.clone());
                                    if let Err(e) = s.publish_document(&doc, sed_id).await {
                                        tracing::warn!(?e, "auto-republish failed");
                                    }
                                });
                            });
                        }
                    }

                    typed_editor_view(
                        typed_view,
                        doc_anchors,
                        idx,
                        open_doc,
                        keyhive,
                        member_input,
                        power_level,
                        error_msg,
                    )
                } else {
                    view().child(text("Document not found"))
                }
            },
        ))
}

/// A typed document editor: fields bound to a struct via DocView<DocData>.
///
/// This is the NSH equivalent of plugin-form's HydrateAs/ReconcileAs:
/// - `value(move || data.get().title)` is the hydrate direction (doc → UI)
/// - `on_change(move |v| view.update(|d| d.title = ...))` is the reconcile direction (UI → doc)
/// - Each keystroke reconciles the whole struct; automerge no-ops unchanged
///   scalars, so unchanged fields cost nothing.
fn typed_editor_view(
    doc_view: DocView<DocData>,
    doc_anchors: Signal<Vec<String>>,
    idx: usize,
    open_doc: Signal<Option<usize>>,
    keyhive: Stored<Option<KeyhiveHandle>>,
    member_input: Signal<String>,
    power_level: Signal<String>,
    error_msg: Signal<Option<String>>,
) -> View {
    let data = doc_view.data();
    let title_view = doc_view.clone();
    let body_view = doc_view.clone();
    view()
        .gap_3()
        .px_4()
        .py_3()
        .rounded(px(8.0))
        .bg(move || theme().card)
        // Header with Back button and anchor
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(action_button(
                    "Back",
                    move || theme().secondary,
                    move || theme().secondary_foreground,
                    move || open_doc.set(None),
                ))
                .child(
                    text(move || doc_anchors.get().get(idx).cloned().unwrap_or_default())
                        .text_size(px(14.0))
                        .text_color(move || theme().muted_foreground),
                ),
        )
        // Title field — bound to DocData.title
        .child(
            view()
                .gap_1()
                .child(
                    text("Title")
                        .text_size(px(14.0))
                        .text_color(move || theme().muted_foreground),
                )
                .child(
                    nsh_core::element::input()
                        .value(move || data.get().title)
                        .on_change(move |v: &str| {
                            title_view.update(|d| d.title = v.to_owned());
                        })
                        .placeholder("Document title..."),
                ),
        )
        // Body field — bound to DocData.body
        .child(
            view()
                .gap_1()
                .child(
                    text("Body")
                        .text_size(px(14.0))
                        .text_color(move || theme().muted_foreground),
                )
                .child(
                    nsh_core::element::input()
                        .value(move || data.get().body)
                        .on_change(move |v: &str| {
                            body_view.update(|d| d.body = v.to_owned());
                        })
                        .placeholder("Document body..."),
                ),
        )
        // Permissions section
        .child(
            view()
                .gap_2()
                .child(
                    text("Permissions")
                        .text_size(px(14.0))
                        .text_color(move || theme().muted_foreground),
                )
                .child(
                    nsh_core::element::input()
                        .value(move || member_input.get())
                        .on_change(move |v: &str| member_input.set(v.to_owned()))
                        .placeholder("Member identity hex..."),
                )
                .child(
                    view()
                        .flex_row()
                        .gap_2()
                        .child(action_button(
                            "Read",
                            move || {
                                if power_level.get() == "read" {
                                    theme().primary
                                } else {
                                    theme().muted
                                }
                            },
                            move || {
                                if power_level.get() == "read" {
                                    theme().primary_foreground
                                } else {
                                    theme().muted_foreground
                                }
                            },
                            move || power_level.set("read".to_string()),
                        ))
                        .child(action_button(
                            "Edit",
                            move || {
                                if power_level.get() == "edit" {
                                    theme().primary
                                } else {
                                    theme().muted
                                }
                            },
                            move || {
                                if power_level.get() == "edit" {
                                    theme().primary_foreground
                                } else {
                                    theme().muted_foreground
                                }
                            },
                            move || power_level.set("edit".to_string()),
                        ))
                        .child(action_button(
                            "Admin",
                            move || {
                                if power_level.get() == "admin" {
                                    theme().primary
                                } else {
                                    theme().muted
                                }
                            },
                            move || {
                                if power_level.get() == "admin" {
                                    theme().primary_foreground
                                } else {
                                    theme().muted_foreground
                                }
                            },
                            move || power_level.set("admin".to_string()),
                        )),
                )
                .child({
                    let keyhive = keyhive;
                    let member_input = member_input;
                    let power_level = power_level;
                    let doc_anchors = doc_anchors;
                    let error_msg = error_msg;
                    action_button(
                        "Grant Access",
                        move || theme().primary,
                        move || theme().primary_foreground,
                        move || {
                            let member = member_input.get_untracked();
                            if member.is_empty() {
                                return;
                            }
                            let power = match power_level.get_untracked().as_str() {
                                "admin" => keyline::power::Power::Admin,
                                "edit" => keyline::power::Power::Edit,
                                _ => keyline::power::Power::Read,
                            };
                            let anchor_str =
                                doc_anchors.get().get(idx).cloned().unwrap_or_default();
                            let doc_hex = onomancy::parse_anchor(&anchor_str)
                                .ok()
                                .map(|a| hex::encode(a.verifying_key().to_bytes()))
                                .unwrap_or_default();
                            let kh = keyhive.with(|k| k.clone());
                            if let Some(kh) = kh {
                                spawn_detached(async move {
                                    match kh.add_member(&member, &doc_hex, power).await {
                                        Ok(()) => {
                                            member_input.set(String::new());
                                        }
                                        Err(e) => error_msg.set(Some(e.to_string())),
                                    }
                                });
                            }
                        },
                    )
                }),
        )
}

/// A titled section with content.
fn section(title: &'static str, content: View) -> View {
    view()
        .gap_2()
        .child(
            text(title)
                .text_size(px(18.0))
                .text_color(move || theme().foreground),
        )
        .child(content)
}

/// A press target styled as a button: background color + label.
fn action_button(
    label: impl IntoReactive<SharedString> + 'static,
    bg: impl Fn() -> AdaptiveColor + 'static,
    fg: impl Fn() -> AdaptiveColor + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    view()
        .px_4()
        .py_2()
        .rounded(px(8.0))
        .bg(bg)
        .child(text(label).text_color(fg))
        .on_press(on_press)
        .role(AccessibilityRole::Button)
}

/// A clickable hex string that copies to clipboard on press.
///
/// Shows the hex (truncated to `max` chars) with hover and press feedback.
/// On press: copies the full hex to the clipboard and shows "Copied!" for
/// 1.5 seconds.
fn hex_text(full_hex: impl Into<String>, max: usize) -> View {
    let full_hex = full_hex.into();
    let display = truncate_hex(&full_hex, max);
    let copied = signal(false);

    view()
        .px_2()
        .py_1()
        .rounded(px(4.0))
        .bg(move || {
            if copied.get() {
                theme().primary.opacity(0.25)
            } else {
                AdaptiveColor::TRANSPARENT
            }
        })
        .hover(|s| s.bg(move || theme().muted))
        .active(|s| s.bg(move || theme().accent))
        .child(
            text(move || {
                if copied.get() {
                    "Copied!".to_string()
                } else {
                    display.clone()
                }
            })
            .text_color(move || {
                if copied.get() {
                    theme().foreground
                } else {
                    theme().muted_foreground
                }
            }),
        )
        .on_press(move || {
            set_clipboard(full_hex.clone());
            copied.set(true);
            set_timeout(Duration::from_millis(1500), move || {
                copied.set(false);
            });
        })
        .role(AccessibilityRole::Button)
        .label("Click to copy")
}

/// Truncate a hex string to `max` chars with an ellipsis.
fn truncate_hex(hex: &str, max: usize) -> String {
    if hex.len() <= max {
        hex.to_string()
    } else {
        format!("{}…", &hex[..max])
    }
}
