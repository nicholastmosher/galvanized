use std::time::Duration;

use crate::{
    DocData,
    directory::{ContactRecord, DirectoryBinding},
    doc_binding::{DocHandle, DocView},
    keyhive::KeyhiveHandle,
    onomancy::{self, NameStoreBinding},
    spawn_detached,
    sync::{ConnectionCard, SyncHandle},
};
use galvanized_store::StoreBundle;
use galvanized_vault::{UnlockedVault, Vault as IdentityVault};
use nsh_base::theme;
use nsh_core::{element::input, prelude::*};

/// Adds a red border to any [`Styled`] view
pub trait DebugExt {
    fn debug(self) -> Self;
}
impl<T: Styled> DebugExt for T {
    fn debug(self) -> Self {
        self.border_1().border_color(rgb(0xff0000))
    }
}

/// A press target styled as a button: background color + label.
pub fn action_button(
    label: impl IntoReactive<SharedString> + 'static,
    bg: impl Fn() -> AdaptiveColor + 'static,
    fg: impl Fn() -> AdaptiveColor + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    let bg = bg();
    view()
        .px_4()
        .py_2()
        .rounded(px(8.0))
        .bg(bg)
        .hover(move |s| s.bg(bg.opacity(0.8)))
        .active(move |s| s.bg(bg.opacity(0.6)))
        .child(text(label).text_color(fg))
        .on_press(on_press)
        .role(AccessibilityRole::Button)
}

fn input_field(value: Signal<String>) -> Input {
    input()
        .p_2()
        .rounded_md()
        .border_1()
        .border_color(move || theme().border)
        .focus(move |s| s.border_color(theme().border.map(|color| color.lighten(0.6))))
        .value(move || value.get())
        .on_change(move |v: &str| value.set(v.to_owned()))
}

/// Recompute whether the local identity may edit the document at `idx` in
/// its hive (holds at least [`keyline::power::Power::Edit`]). Sets
/// `can_edit`; false on any unknowns. UX guard only — write enforcement is
/// the read-time materialization in `SyncHandle::fetch_document`
/// (ticket 006, Option 1).
fn recompute_can_edit(
    keyhive: Stored<Option<KeyhiveHandle>>,
    doc_anchors: Signal<Vec<String>>,
    idx: usize,
    can_edit: Signal<bool>,
) {
    let handle = keyhive.with(|kh| kh.clone());
    let Some(kh) = handle else {
        can_edit.set(false);
        return;
    };
    let Some(anchor) = doc_anchors.get().get(idx).cloned() else {
        can_edit.set(false);
        return;
    };
    let Ok(parsed) = onomancy::parse_anchor(&anchor) else {
        can_edit.set(false);
        return;
    };
    let doc_hex = hex::encode(parsed.verifying_key().to_bytes());
    let self_hex = kh.identity_hex();
    spawn_detached(async move {
        let access = kh.access_for_doc(&self_hex, &doc_hex).await.ok().flatten();
        let editable = matches!(access, Some(power) if power >= keyline::power::Power::Edit);
        if can_edit.get() != editable {
            can_edit.set(editable);
        }
    });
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
        format!("{}\u{2026}", &hex[..max])
    }
}

/// The vault screen (ticket 008): create a vault (mints the identity) on
/// first run, or unlock an existing one. Owns the boot logic directly (the
/// state is passed as signals/storeds — no handler plumbing). Passwords
/// are masked.
#[allow(clippy::too_many_arguments)]
pub fn vault_screen_view(
    phase: Signal<crate::VaultPhase>,
    password: Signal<String>,
    password2: Signal<String>,
    creating: Signal<bool>,
    vault_error: Signal<Option<String>>,
    vault_db: Stored<Option<IdentityVault>>,
    stores: Stored<Option<StoreBundle>>,
    vault_id: Stored<Option<String>>,
    vault_session: Stored<Option<UnlockedVault>>,
    keyhive: Stored<Option<KeyhiveHandle>>,
    identity: Signal<String>,
    sync_handle: Stored<Option<SyncHandle>>,
    doc_handles: Stored<Vec<DocHandle>>,
    doc_anchors: Signal<Vec<String>>,
    namestore: Stored<NameStoreBinding>,
    directory: Stored<DirectoryBinding>,
    tx: tokio::sync::mpsc::Sender<String>,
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
        .child(when(
            move || phase.get() == crate::VaultPhase::Opening,
            move || {
                text("Opening vault…")
                    .text_color(move || theme().muted_foreground)
            },
        ))
        .child(when(
            move || phase.get() == crate::VaultPhase::Create,
            {
                let tx = tx.clone();
                move || {
                    let stores = stores.clone();
                    let vault_db = vault_db.clone();
                    let keyhive = keyhive.clone();
                    let vault_session = vault_session.clone();
                    let sync_handle = sync_handle.clone();
                    let doc_handles = doc_handles.clone();
                    let identity = identity.clone();
                    let doc_anchors = doc_anchors.clone();
                    let vault_error = vault_error.clone();
                    let creating = creating.clone();
                    let namestore = namestore.clone();
                    let directory = directory.clone();
                    let tx = tx.clone();
                    view()
                        .items_center()
                        .gap_2()
                        .child(
                            text("Create your vault.\nThis password protects your identity and content keys.")
                                .text_color(move || theme().muted_foreground),
                        )
                        .child(
                            input()
                                .value(move || password.get())
                                .on_change(move |v: &str| password.set(v.to_owned()))
                                .masked(true)
                                .auto_fill(nsh_core::AutoFill::NewPassword)
                                .placeholder("Password\u{2026}"),
                        )
                        .child(
                            input()
                                .value(move || password2.get())
                                .on_change(move |v: &str| password2.set(v.to_owned()))
                                .masked(true)
                                .auto_fill(nsh_core::AutoFill::NewPassword)
                                .placeholder("Confirm password\u{2026}"),
                        )
                        .child(action_button(
                            move || {
                                if creating.get() {
                                    "Creating\u{2026}"
                                } else {
                                    "Create Vault"
                                }
                            },
                            move || theme().primary,
                            move || theme().primary_foreground,
                            move || {
                                let entered = password.get_untracked();
                                let confirmed = password2.get_untracked();
                                if entered.is_empty() {
                                    vault_error.set(Some("enter a password".to_string()));
                                    return;
                                }
                                if entered != confirmed {
                                    vault_error
                                        .set(Some("passwords do not match".to_string()));
                                    return;
                                }
                                if creating.get_untracked() {
                                    return;
                                }
                                let Some(stores) = stores.with(|s| s.clone()) else {
                                    vault_error.set(Some("stores still opening".to_string()));
                                    return;
                                };
                                creating.set(true);
                                vault_error.set(None);
                                let tx = tx.clone();
                                spawn_detached(async move {
                                    match KeyhiveHandle::create().await {
                                        Ok((handle, signer_bytes)) => {
                                            let snapshot = handle
                                                .archive_snapshot()
                                                .await
                                                .unwrap_or_default();
                                            let payload = galvanized_vault::VaultPayload {
                                                signer_key: signer_bytes,
                                                archive: snapshot,
                                                namestore_doc: None,
                                                directory_doc: None,
                                            };
                                            let Some(db) = vault_db.with(|v| v.clone()) else {
                                                creating.set(false);
                                                vault_error.set(Some(
                                                    "vault not open".to_string(),
                                                ));
                                                return;
                                            };
                                            match db
                                                .create(&handle.identity_hex(), &entered, &payload)
                                                .await
                                            {
                                                Ok(()) => {
                                                    let session = db
                                                        .unlock(&handle.identity_hex(), &entered)
                                                        .await
                                                        .expect("just created unlocks");
                                                    vault_session.with(|v| *v = Some(session));
                                                    keyhive.with(|kh| {
                                                        *kh = Some(handle.clone())
                                                    });
                                                    identity.set(handle.identity_hex());
                                                    crate::spawn_session_boot(
                                                        sync_handle.clone(),
                                                        identity.clone(),
                                                        creating.clone(),
                                                        vault_error.clone(),
                                                        vault_session.clone(),
                                                        keyhive.clone(),
                                                        doc_handles.clone(),
                                                        doc_anchors.clone(),
                                                        namestore, directory,
                                                        stores,
                                                        tx,
                                                    );
                                                }
                                                Err(e) => {
                                                    creating.set(false);
                                                    vault_error.set(Some(e.to_string()));
                                                }
                                            }
                                        }
                                        Err(e) => {
                                            creating.set(false);
                                            vault_error.set(Some(e.to_string()));
                                        }
                                    }
                                });
                            },
                        ))
                    }
            }
        ))
        .child(when(
            move || phase.get() == crate::VaultPhase::Unlock,
            move || {
                let stores = stores.clone();
                let vault_db = vault_db.clone();
                let keyhive = keyhive.clone();
                let vault_session = vault_session.clone();
                let sync_handle = sync_handle.clone();
                let doc_handles = doc_handles.clone();
                let identity = identity.clone();
                let doc_anchors = doc_anchors.clone();
                let vault_error = vault_error.clone();
                let creating = creating.clone();
                let namestore = namestore.clone();
                let directory = directory.clone();
                let tx = tx.clone();
                let vault_id = vault_id.clone();
                view()
                    .items_center()
                    .gap_2()
                    .child(
                        text("Unlock your vault.")
                            .text_color(move || theme().muted_foreground),
                    )
                    .child(
                        input()
                            .value(move || password.get())
                            .on_change(move |v: &str| password.set(v.to_owned()))
                            .masked(true)
                            .auto_fill(nsh_core::AutoFill::Password)
                            .placeholder("Password\u{2026}"),
                    )
                    .child(action_button(
                        move || {
                            if creating.get() {
                                "Unlocking\u{2026}"
                            } else {
                                "Unlock"
                            }
                        },
                        move || theme().primary,
                        move || theme().primary_foreground,
                        move || {
                            let entered = password.get_untracked();
                            if entered.is_empty() {
                                vault_error.set(Some("enter a password".to_string()));
                                return;
                            }
                            if creating.get_untracked() {
                                return;
                            }
                            let Some(stores) = stores.with(|s| s.clone()) else {
                                vault_error.set(Some("stores still opening".to_string()));
                                return;
                            };
                            let Some(db) = vault_db.with(|v| v.clone()) else {
                                vault_error.set(Some("vault not open".to_string()));
                                return;
                            };
                            creating.set(true);
                            vault_error.set(None);
                            let sender = tx.clone();
                            spawn_detached(async move {
                                let Some(vault_id) = vault_id.with(|v| v.clone()) else {
                                    vault_error.set(Some("no vault yet".to_string()));
                                    return;
                                };
                                match db.unlock(&vault_id, &entered).await {
                                    Ok(session) => match KeyhiveHandle::restore(
                                        session.payload().signer_key,
                                        &session.payload().archive,
                                    )
                                    .await
                                    {
                                        Ok(handle) => {
                                            vault_session.with(|v| *v = Some(session));
                                            keyhive.with(|kh| *kh = Some(handle.clone()));
                                            identity.set(handle.identity_hex());
                                            crate::spawn_session_boot(
                                                sync_handle.clone(),
                                                identity.clone(),
                                                creating.clone(),
                                                vault_error.clone(),
                                                vault_session.clone(),
                                                keyhive.clone(),
                                                doc_handles.clone(),
                                                doc_anchors.clone(),
                                                namestore,
                                                directory,
                                                stores.clone(),
                                                sender,
                                            );
                                        }
                                        Err(e) => {
                                            creating.set(false);
                                            vault_error.set(Some(e.to_string()));
                                        }
                                    },
                                    Err(e) => {
                                        creating.set(false);
                                        vault_error.set(Some(e.to_string()));
                                    }
                                }
                            });
                        },
                    ))
            },
        ))
        .child(when(
            move || vault_error.get().is_some(),
            move || {
                text(move || vault_error.get().unwrap_or_default())
                    .text_color(move || theme().destructive)
                    .text_size(px(14.0))
            },
        ))
}

/// The dashboard: identity, contact card, contacts (the directory doc),
/// named documents.
#[allow(clippy::too_many_arguments)]
pub fn dashboard_view(
    identity: Signal<String>,
    contact_card: Signal<String>,
    card_input: Signal<String>,
    directory: Stored<DirectoryBinding>,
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
    can_edit: Signal<bool>,
    error_msg: Signal<Option<String>>,
    keyhive: Stored<Option<KeyhiveHandle>>,
    vault_session: Stored<Option<UnlockedVault>>,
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
            let vault_session = vault_session;
            contact_card_view(keyhive, contact_card, vault_session, error_msg)
        }))
        // ── Add Contact (into the synced directory doc, Q5-a) ──
        .child(section("Add Contact", {
            let keyhive = keyhive;
            let directory = directory;
            add_contact_view(keyhive, card_input, directory, error_msg)
        }))
        // ── Documents ──
        .child(section("Documents", {
            let keyhive = keyhive;
            let doc_anchors = doc_anchors;
            let doc_handles = doc_handles;
            let open_doc = open_doc;
            let error_msg = error_msg;
            let vault_session = vault_session;
            let namestore = namestore;
            documents_view(
                keyhive,
                doc_anchors,
                doc_handles,
                sync_handle,
                open_doc,
                fetch_input,
                vault_session,
                error_msg,
                namestore,
            )
        }))
        .child(section("Petnames", {
            let namestore = namestore;
            let error_msg = error_msg;
            petnames_view(petname_input, anchor_input, namestore, error_msg)
        }))
        // ── Connections (p2p) ──
        .child(section("Connections", {
            let sync_handle = sync_handle;
            let keyhive = keyhive;
            let directory = directory;
            let connection_card = connection_card;
            let connect_input = connect_input;
            let connected_peers = connected_peers;
            let vault_session = vault_session;
            let error_msg = error_msg;
            connections_view(
                keyhive,
                sync_handle,
                directory,
                connection_card,
                connect_input,
                connected_peers,
                vault_session,
                error_msg,
            )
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

                // Editor guard (ticket 006): recompute whether the local
                // identity may edit this document whenever the opened doc or
                // the doc list changes. UX guard only — enforcement is the
                // read-time materialization in `SyncHandle::fetch_document`.
                {
                    let can_edit = can_edit;
                    effect(move || {
                        let idx = open_doc.get();
                        doc_anchors.get();
                        if let Some(idx) = idx {
                            recompute_can_edit(keyhive.clone(), doc_anchors, idx, can_edit);
                        } else {
                            can_edit.set(false);
                        }
                    });
                }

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
                            let rep_vault_session = vault_session.clone();
                            let rep_keyhive = keyhive.clone();
                            effect(move || {
                                rep_version.get();
                                let h = rep_handle.clone();
                                let s = rep_sh.clone();
                                let vault_session = rep_vault_session.clone();
                                let keyhive2 = rep_keyhive.clone();
                                spawn_detached(async move {
                                    // Delta-only publish (ticket 004 item 2):
                                    // changes since the last successful
                                    // publish; skip when already current.
                                    let since = h.published_heads();
                                    let heads_now = h.read(|am| am.get_heads());
                                    if since == heads_now {
                                        return;
                                    }
                                    let doc = h.read(|am| am.clone());
                                    match s.publish_document(&doc, sed_id, &since).await {
                                        Ok(()) => {
                                            h.set_published_heads(heads_now);
                                            // Sealing may have rotated the doc's
                                            // CGKA keys: re-seal the vault's
                                            // archive snapshot (ticket 008) so the
                                            // keys survive an exit before the 20s
                                            // fallback tick.
                                            crate::spawn_vault_snapshot(vault_session, keyhive2);
                                        }
                                        Err(e) => {
                                            tracing::warn!(?e, "auto-republish failed");
                                        }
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
                        can_edit,
                        vault_session,
                        error_msg,
                    )
                } else {
                    view().child(text("Document not found"))
                }
            },
        ))
}

fn contact_card_view(
    keyhive: Stored<Option<KeyhiveHandle>>,
    contact_card: Signal<String>,
    vault_session: Stored<Option<UnlockedVault>>,
    error_msg: Signal<Option<String>>,
) -> View {
    view()
        .gap_2()
        .child(action_button(
            "Generate Contact Card",
            move || theme().secondary,
            move || theme().secondary_foreground,
            {
                let keyhive = keyhive;
                let contact_card = contact_card;
                let vault_session = vault_session;
                let error_msg = error_msg;
                move || {
                    let handle = keyhive.with(|kh| kh.clone());
                    if let Some(h) = handle {
                        spawn_detached(async move {
                            match h.generate_contact_card().await {
                                Ok(card) => {
                                    contact_card.set(card);
                                    // Prekey rotation: the snapshot must carry
                                    // the new prekey secret (ticket 008 Q3).
                                    crate::spawn_vault_snapshot(vault_session, keyhive);
                                }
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
}

fn add_contact_view(
    keyhive: Stored<Option<KeyhiveHandle>>,
    card_input: Signal<String>,
    directory: Stored<DirectoryBinding>,
    error_msg: Signal<Option<String>>,
) -> View {
    view()
        .gap_2()
        .child(input_field(card_input).placeholder("Paste a contact card hex..."))
        .child(action_button(
            "Add Contact",
            move || theme().secondary,
            move || theme().secondary_foreground,
            {
                let keyhive = keyhive;
                let card_input = card_input;
                let directory = directory;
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
                                    // The record rides the synced directory
                                    // document (Q5-a); the republish effect
                                    // syncs it. The card bytes are kept so
                                    // the contact survives restarts.
                                    let record = ContactRecord {
                                        identity_hex: id,
                                        contact_card_hex: Some(card_hex.clone()),
                                        connection_card: None,
                                        display_name: None,
                                    };
                                    if let Err(e) = directory.with(|d| d.add_contact(record)) {
                                        error_msg.set(Some(e.to_string()));
                                    } else {
                                        card_input.set(String::new());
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
            move || !directory.with(|d| d.contacts().get().is_empty()),
            move || {
                let directory = directory;
                view()
                    .gap_1()
                    .child(
                        text("Known contacts (from the synced directory):")
                            .text_size(px(14.0))
                            .text_color(move || theme().muted_foreground),
                    )
                    .children({
                        directory
                            .with(|d| d.contacts().get())
                            .into_iter()
                            .map(|record| {
                                let label = match &record.display_name {
                                    Some(name) => format!("{name} — {}", record.identity_hex),
                                    None => record.identity_hex.clone(),
                                };
                                hex_text(label, 16)
                            })
                            .collect::<Vec<_>>()
                    })
            },
        ))
}

fn documents_view(
    keyhive: Stored<Option<KeyhiveHandle>>,
    doc_anchors: Signal<Vec<String>>,
    doc_handles: Stored<Vec<DocHandle>>,
    sync_handle: Stored<Option<SyncHandle>>,
    open_doc: Signal<Option<usize>>,
    fetch_input: Signal<String>,
    vault_session: Stored<Option<UnlockedVault>>,
    error_msg: Signal<Option<String>>,
    namestore: Stored<NameStoreBinding>,
) -> View {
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
                let vault_session = vault_session;
                move || {
                    let handle = keyhive.with(|kh| kh.clone());
                    if let Some(h) = handle {
                        spawn_detached(async move {
                            // Q3 two-phase seeding: the anchor commit (blake3 of
                            // the fresh empty doc's blob) seeds the document's
                            // initial content heads, then the anchor is published.
                            let doc_handle = DocHandle::new();
                            let anchor_bytes = doc_handle.read(|am| am.save());
                            let digest = blake3::hash(&anchor_bytes);
                            let seed = subduction_keyhive::change_id::ChangeId::new(
                                sedimentree_core::loose_commit::id::CommitId::new(
                                    *digest.as_bytes(),
                                ),
                            );
                            match h.create_document(&[seed]).await {
                                Ok(doc_id_hex) => {
                                    // Creating the doc minted its content keys
                                    // and CGKA ops: seal a fresh archive snapshot
                                    // now (ticket 008) — without it the keys are
                                    // lost if the app exits before the 20s
                                    // fallback tick, and the doc never
                                    // materializes next session.
                                    crate::spawn_vault_snapshot(vault_session.clone(), keyhive);
                                    match onomancy::hex_to_doc_anchor(&doc_id_hex) {
                                        Ok(a) => {
                                            doc_anchors
                                                .update(|v| v.push(format!("automerge:{a}")));
                                            // Publish the empty-snapshot anchor
                                            // so peers can fetch before the
                                            // first edit, then track heads.
                                            // (doc_handle was built first above:
                                            // its save() seeded the keyhive doc.)
                                            let sh = sync_handle.with(|s| s.clone());
                                            if let Some(sh) = sh {
                                                let sed_id =
                                                    crate::sync::hex_to_sed_id(&doc_id_hex);
                                                let doc = doc_handle.read(|am| am.clone());
                                                if let Err(e) =
                                                    sh.publish_document(&doc, sed_id, &[]).await
                                                {
                                                    tracing::warn!(
                                                        ?e,
                                                        "failed to publish document"
                                                    );
                                                } else {
                                                    doc_handle.set_published_heads(
                                                        doc_handle.read(|am| am.get_heads()),
                                                    );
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
                                // Petnames from the synced namestore (Q5-a):
                                // a named document shows its first petname
                                // path next to the anchor.
                                let named = namestore.with(|ns| {
                                    ns.entries()
                                        .get()
                                        .into_iter()
                                        .find(|entry| entry.target == a)
                                        .map(|entry| entry.path)
                                });
                                let display = match named {
                                    Some(path) => format!("{path} — {a}"),
                                    None => a.clone(),
                                };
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
                                                // Show the label (petname when
                                                // pinned, else the full anchor)
                                                // so text selection + Ctrl+C
                                                // works.
                                                text(display)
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
            input_field(fetch_input).placeholder("Paste a doc anchor to fetch (automerge:...)..."),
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
                                    let sed_id =
                                        sedimentree_core::id::SedimentreeId::new(key_bytes);
                                    tracing::info!(?sed_id, "fetch: fetching document");
                                    // Retry a few times: the grant's certificates and the
                                    // CGKA invitation may still be converging over the SUK
                                    // keyhive arm (007); each attempt re-pokes the event
                                    // sync before collecting.
                                    match sh
                                        .fetch_document_with_retry(
                                            sed_id,
                                            5,
                                            std::time::Duration::from_secs(1),
                                        )
                                        .await
                                    {
                                        Ok(Some(doc)) => {
                                            let handle = DocHandle::from_doc(doc);
                                            doc_handles.with(|v| v.push(handle));
                                            doc_anchors.update(|v| v.push(raw.clone()));
                                            fetch_input.set(String::new());
                                        }
                                        Ok(None) => {
                                            error_msg.set(Some(
                                                "document not found on any connected peer"
                                                    .to_string(),
                                            ));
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
}

fn petnames_view(
    petname_input: Signal<String>,
    anchor_input: Signal<String>,
    namestore: Stored<NameStoreBinding>,
    error_msg: Signal<Option<String>>,
) -> View {
    view()
        .gap_2()
        .child(
            text("Assign a petname to an existing document by its anchor:")
                .text_size(px(14.0))
                .text_color(move || theme().muted_foreground),
        )
        .child(input_field(petname_input).placeholder("Petname (e.g. alice, team/blog)..."))
        .child(input_field(anchor_input).placeholder("Doc anchor (automerge:...)..."))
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
                                    .child(text("→").text_color(move || theme().muted_foreground))
                                    .child(hex_text(target, 24).text_size(px(13.0)))
                            })
                            .collect::<Vec<_>>()
                    })
            },
        ))
}

fn connections_view(
    keyhive: Stored<Option<KeyhiveHandle>>,
    sync_handle: Stored<Option<SyncHandle>>,
    directory: Stored<DirectoryBinding>,
    connection_card: Signal<String>,
    connect_input: Signal<String>,
    connected_peers: Signal<Vec<String>>,
    vault_session: Stored<Option<UnlockedVault>>,
    error_msg: Signal<Option<String>>,
) -> View {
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
                let vault_session = vault_session;
                let error_msg = error_msg;
                move || {
                    let sh = sync_handle.with(|s| s.clone());
                    let kh = keyhive.with(|k| k.clone());
                    if let (Some(sh), Some(kh)) = (sh, kh) {
                        let vault_session = vault_session;
                        let keyhive = keyhive.clone();
                        spawn_detached(async move {
                            match kh.generate_contact_card().await {
                                Ok(card_hex) => {
                                    let card = sh.connection_card(&card_hex);
                                    connection_card.set(card.to_string());
                                    // Prekey rotation: refresh the vault'd
                                    // archive snapshot.
                                    crate::spawn_vault_snapshot(vault_session, keyhive);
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
            input_field(connect_input).placeholder("Paste a connection card..."),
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
                                    match kh.receive_contact_card(&card.contact_card).await {
                                        Ok(identity_hex) => {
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
                                                    // Record the full connection card on
                                                    // the synced directory (Q5-a): it is
                                                    // the warm re-dial affordance after a
                                                    // restart. Upsert keeps any existing
                                                    // fields (e.g. a contact card).
                                                    let record = ContactRecord {
                                                        identity_hex,
                                                        contact_card_hex: None,
                                                        connection_card: Some(raw.clone()),
                                                        display_name: None,
                                                    };
                                                    if let Err(e) =
                                                        directory.with(|d| d.add_contact(record))
                                                    {
                                                        error_msg.set(Some(e.to_string()));
                                                    }
                                                }
                                                Err(e) => {
                                                    tracing::error!(?e, "connect: dial failed");
                                                    error_msg.set(Some(e.to_string()));
                                                }
                                            }
                                        }
                                        Err(e) => {
                                            tracing::error!(?e, "connect: receive_contact_card failed");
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
    can_edit: Signal<bool>,
    vault_session: Stored<Option<UnlockedVault>>,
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
        // Title field — bound to DocData.title. Editable only with Edit
        // access; otherwise a read-only view (enforcement itself is the
        // read-time materialization, ticket 006).
        .child(
            when(
                move || can_edit.get(),
                move || {
                    let title_view = title_view.clone();
                    view()
                        .gap_1()
                        .child(
                            text("Title")
                                .text_size(px(14.0))
                                .text_color(move || theme().muted_foreground),
                        )
                        .child(
                            input()
                                .value(move || data.get().title)
                                .on_change(move |v: &str| {
                                    title_view.update(|d| d.title = v.to_owned());
                                })
                                .placeholder("Document title..."),
                        )
                },
            )
            .otherwise(move || {
                view()
                    .gap_1()
                    .child(
                        text("Read-only: your access to this document is below Edit.")
                            .text_size(px(12.0))
                            .text_color(move || theme().muted_foreground),
                    )
                    .child(
                        text(move || data.get().title)
                            .text_size(px(16.0))
                            .text_color(move || theme().foreground),
                    )
            }),
        )
        // Body field — same edit gate as the title.
        .child(
            when(
                move || can_edit.get(),
                move || {
                    let body_view = body_view.clone();
                    view()
                        .gap_1()
                        .child(
                            text("Body")
                                .text_size(px(14.0))
                                .text_color(move || theme().muted_foreground),
                        )
                        .child(
                            input()
                                .value(move || data.get().body)
                                .on_change(move |v: &str| {
                                    body_view.update(|d| d.body = v.to_owned());
                                })
                                .placeholder("Document body..."),
                        )
                },
            )
            .otherwise(move || {
                view().gap_1().child(
                    text(move || data.get().body)
                        .text_size(px(14.0))
                        .text_color(move || theme().foreground),
                )
            }),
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
                    input()
                        .value(move || member_input.get())
                        .on_change(move |v: &str| member_input.set(v.to_owned()))
                        .placeholder("Member identity hex..."),
                )
                .child(
                    view()
                        .flex_row()
                        .gap_2()
                        .child(action_button(
                            "Relay",
                            move || {
                                if power_level.get() == "relay" {
                                    theme().primary
                                } else {
                                    theme().muted
                                }
                            },
                            move || {
                                if power_level.get() == "relay" {
                                    theme().primary_foreground
                                } else {
                                    theme().muted_foreground
                                }
                            },
                            move || power_level.set("relay".to_string()),
                        ))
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
                    let can_edit = can_edit;
                    let vault_session = vault_session;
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
                                "relay" => keyline::power::Power::Relay,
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
                                            // A self-grant changes the editor guard.
                                            recompute_can_edit(
                                                keyhive.clone(),
                                                doc_anchors,
                                                idx,
                                                can_edit,
                                            );
                                            // Membership change: snapshot the
                                            // certificate set + CGKA ops into the
                                            // vault (ticket 008 Q3).
                                            crate::spawn_vault_snapshot(vault_session, keyhive);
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
