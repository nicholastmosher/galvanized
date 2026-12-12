use std::time::Duration;

use std::collections::VecDeque;

use crate::{
    DocData,
    conn_telemetry::{ContactTelemetry, TelemetrySnapshot},
    directory::{self, ContactRecord, DirectoryBinding},
    doc_binding::{DocHandle, DocView},
    keyhive::KeyhiveHandle,
    onomancy::{self, NameStoreBinding},
    spawn_detached,
    sync::{ConnectionCard, SyncHandle},
};
use galvanized_store::StoreBundle;
use galvanized_vault::{UnlockedVault, Vault as IdentityVault};
use iroh::SecretKey;
use nsh_base::{alert_dialog, theme};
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
        .border_color(move || theme().input)
        .focus(move |s| s.border_color(theme().ring))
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
                .role(AccessibilityRole::Header)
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
        .rounded_sm()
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
            })
            .tabular_nums(),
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
    peer_tx: tokio::sync::mpsc::Sender<String>,
    disconn_tx: tokio::sync::mpsc::Sender<String>,
    invite_tx: tokio::sync::mpsc::Sender<crate::sync::InviteRequest>,
    peer_ticket_tx: tokio::sync::mpsc::Sender<crate::sync::ConnectionCard>,
    redial_unreachable: Signal<Vec<String>>,
    connected_peers: Signal<Vec<String>>,
    telemetry: Signal<TelemetrySnapshot>,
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
                let peer_tx = peer_tx.clone();
                let disconn_tx = disconn_tx.clone();
                let invite_tx = invite_tx.clone();
                let peer_ticket_tx = peer_ticket_tx.clone();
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
                    let peer_tx = peer_tx.clone();
                    let disconn_tx = disconn_tx.clone();
                    let invite_tx = invite_tx.clone();
                    let peer_ticket_tx = peer_ticket_tx.clone();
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
                                let peer_tx = peer_tx.clone();
                                let disconn_tx = disconn_tx.clone();
                                let invite_tx = invite_tx.clone();
                                let peer_ticket_tx = peer_ticket_tx.clone();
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
                                                endpoint_secret: None,
                                                endpoint_next: None,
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
                                                        peer_tx.clone(), disconn_tx.clone(), invite_tx.clone(),
                                                        peer_ticket_tx.clone(),
                                                        redial_unreachable.clone(),
                                                        connected_peers.clone(),
                                                        telemetry.clone(),
                                                        stores,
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
                let peer_tx = peer_tx.clone();
                let disconn_tx = disconn_tx.clone();
                let invite_tx = invite_tx.clone();
                let peer_ticket_tx = peer_ticket_tx.clone();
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
                            let peer_tx = peer_tx.clone();
                            let disconn_tx = disconn_tx.clone();
                            let invite_tx = invite_tx.clone();
                            let peer_ticket_tx = peer_ticket_tx.clone();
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
                                                peer_tx.clone(),
                                                disconn_tx.clone(),
                                                invite_tx.clone(),
                                                peer_ticket_tx.clone(),
                                                redial_unreachable.clone(),
                                                connected_peers.clone(),
                                                telemetry,
                                                stores.clone(),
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

/// The dashboard: identity, the address book (the synced directory doc),
/// ticket exchange, named documents.
#[allow(clippy::too_many_arguments)]
/// The dashboard's top-level tabs (ticket 001 decision 2 / 003 D3):
/// Contacts, Documents, Settings — ruled at `yto` and re-ruled
/// 2026-12-05 (the dashboard's sections re-home under them).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Contacts,
    Documents,
    Settings,
}

impl Tab {
    const ALL: [Tab; 3] = [Tab::Contacts, Tab::Documents, Tab::Settings];

    fn label(self) -> &'static str {
        match self {
            Tab::Contacts => "Contacts",
            Tab::Documents => "Documents",
            Tab::Settings => "Settings",
        }
    }
}

/// The dashboard's tab strip: a muted track whose segments press open
/// one tab's content. The press targets carry the tab roles and selected
/// states; the selected tab is raised on the background, the others sit
/// on the track.
fn tab_strip(active: Signal<Tab>) -> View {
    view()
        .flex_row()
        .p_1()
        .gap_1()
        .rounded_lg()
        .bg(move || theme().muted)
        .role(AccessibilityRole::Tablist)
        .children(Tab::ALL.iter().map(move |tab| {
            let tab = *tab;
            let is_selected = move || active.get() == tab;
            view()
                .px_3()
                .py_1()
                .rounded_md()
                .role(AccessibilityRole::Tab)
                .accessibility_state(move || AccessibilityState {
                    selected: is_selected(),
                    ..AccessibilityState::default()
                })
                .bg(move || {
                    if is_selected() {
                        theme().background
                    } else {
                        theme().muted
                    }
                })
                .hover(move |s| {
                    s.bg(move || {
                        if is_selected() {
                            theme().background
                        } else {
                            theme().accent.opacity(0.35)
                        }
                    })
                })
                .on_press(move || active.set(tab))
                .child(text(tab.label()).text_size(px(14.0)).text_color(move || {
                    if is_selected() {
                        theme().foreground
                    } else {
                        theme().muted_foreground
                    }
                }))
        }))
}

pub fn dashboard_view(
    identity: Signal<String>,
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
    redial_unreachable: Signal<Vec<String>>,
    rotate_status: Signal<Option<String>>,
    open_contact: Signal<Option<String>>,
    contact_records: Signal<Vec<ContactRecord>>,
    shared_docs: Signal<Vec<(String, String)>>,
    active_tab: Signal<Tab>,
    is_admin: Signal<bool>,
    share_open: Signal<bool>,
    share_rows: Signal<Vec<ShareRow>>,
    saving: Signal<bool>,
    telemetry: Signal<TelemetrySnapshot>,
) -> View {
    view()
        .gap_4()
        // ── Tab strip (ticket 001 decision 2 / 003 D3) ──
        .child(tab_strip(active_tab))
        // ── Error display (global: every tab's failures surface here) ──
        .child(when(
            move || error_msg.get().is_some(),
            move || {
                view()
                    .px_4()
                    .py_2()
                    .rounded(px(8.0))
                    .bg(move || theme().destructive.opacity(0.12))
                    .border_1()
                    .border_color(move || theme().destructive.opacity(0.4))
                    .child(
                        text(move || error_msg.get().unwrap_or_default())
                            .text_color(move || theme().destructive)
                            .text_size(px(14.0)),
                    )
            },
        ))
        // ── The active tab's content ──
        .child(dynamic(move || match active_tab.get() {
            Tab::Contacts => contacts_tab(
                identity.clone(),
                directory.clone(),
                doc_anchors.clone(),
                sync_handle.clone(),
                keyhive.clone(),
                vault_session.clone(),
                error_msg.clone(),
                redial_unreachable.clone(),
                connection_card.clone(),
                connect_input.clone(),
                connected_peers.clone(),
                open_contact.clone(),
                contact_records.clone(),
                shared_docs.clone(),
                telemetry.clone(),
            )
            .into_element(),
            Tab::Documents => documents_tab(
                keyhive.clone(),
                doc_anchors.clone(),
                doc_handles.clone(),
                sync_handle.clone(),
                open_doc.clone(),
                fetch_input.clone(),
                vault_session.clone(),
                error_msg.clone(),
                namestore.clone(),
                petname_input.clone(),
                anchor_input.clone(),
                member_input.clone(),
                power_level.clone(),
                can_edit.clone(),
                is_admin.clone(),
                directory.clone(),
                contact_records.clone(),
                share_open.clone(),
                share_rows.clone(),
                saving.clone(),
            )
            .into_element(),
            Tab::Settings => settings_tab(
                sync_handle.clone(),
                vault_session.clone(),
                keyhive.clone(),
                error_msg.clone(),
                rotate_status.clone(),
            )
            .into_element(),
        }))
}

/// The Contacts tab (ticket 001 decision 2): your identity, the synced
/// directory's address book (with the shared-documents probe for the
/// open contact page), and the ticket exchange that adds contacts.
fn contacts_tab(
    identity: Signal<String>,
    directory: Stored<DirectoryBinding>,
    doc_anchors: Signal<Vec<String>>,
    sync_handle: Stored<Option<SyncHandle>>,
    keyhive: Stored<Option<KeyhiveHandle>>,
    vault_session: Stored<Option<UnlockedVault>>,
    error_msg: Signal<Option<String>>,
    redial_unreachable: Signal<Vec<String>>,
    connection_card: Signal<String>,
    connect_input: Signal<String>,
    connected_peers: Signal<Vec<String>>,
    open_contact: Signal<Option<String>>,
    contact_records: Signal<Vec<ContactRecord>>,
    shared_docs: Signal<Vec<(String, String)>>,
    telemetry: Signal<TelemetrySnapshot>,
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
        // ── Address Book (the synced directory doc, Q5-a) ──
        .child(section("Address Book", {
            let connected_peers = connected_peers;
            let error_msg = error_msg;
            // Shared documents (002 mechanics 9): probe the opened contact's
            // access to every doc; only written while the same contact stays
            // open, cleared when none is open.
            {
                let shared_docs = shared_docs;
                let keyhive = keyhive;
                let doc_anchors = doc_anchors.clone();
                let open_contact = open_contact;
                effect(move || {
                    let Some(identity) = open_contact.get() else {
                        shared_docs.set(Vec::new());
                        return;
                    };
                    let anchors = doc_anchors.get();
                    let Some(handle) = keyhive.with(|k| k.clone()) else {
                        return;
                    };
                    spawn_detached(async move {
                        let mut rows = Vec::new();
                        for anchor in anchors {
                            let Ok(parsed) = onomancy::parse_anchor(&anchor) else {
                                continue;
                            };
                            let doc_hex = hex::encode(parsed.verifying_key().to_bytes());
                            let access = handle
                                .access_for_doc(&identity, &doc_hex)
                                .await
                                .ok()
                                .flatten();
                            if let Some(power) = access {
                                rows.push((anchor, power_label(Some(power))));
                            }
                        }
                        // Only write while the same Contact is still open.
                        if open_contact.get_untracked().as_deref() == Some(identity.as_str()) {
                            shared_docs.set(rows);
                        }
                    });
                });
            }
            address_book_view(
                directory,
                contact_records,
                connected_peers,
                open_contact,
                shared_docs,
                doc_anchors,
                sync_handle,
                keyhive,
                vault_session,
                error_msg,
                redial_unreachable,
                telemetry,
            )
        }))
        // ── Connections (p2p): one ticket, one paste flow ──
        .child(section("Connections", {
            let keyhive = keyhive;
            let sync_handle = sync_handle;
            let directory = directory;
            let connection_card = connection_card;
            let connect_input = connect_input;
            let connected_peers = connected_peers;
            let error_msg = error_msg;
            connections_view(
                sync_handle,
                directory,
                connection_card,
                connect_input,
                connected_peers,
                vault_session,
                keyhive,
                error_msg,
                redial_unreachable,
            )
        }))
}

/// The Documents tab (ticket 001 decision 2): the document list and the
/// namestore's petname pins; while a document is open its editor replaces
/// the tab's content (the `open_doc` pattern) and ← Back returns to
/// the list.
fn documents_tab(
    keyhive: Stored<Option<KeyhiveHandle>>,
    doc_anchors: Signal<Vec<String>>,
    doc_handles: Stored<Vec<DocHandle>>,
    sync_handle: Stored<Option<SyncHandle>>,
    open_doc: Signal<Option<usize>>,
    fetch_input: Signal<String>,
    vault_session: Stored<Option<UnlockedVault>>,
    error_msg: Signal<Option<String>>,
    namestore: Stored<NameStoreBinding>,
    petname_input: Signal<String>,
    anchor_input: Signal<String>,
    member_input: Signal<String>,
    power_level: Signal<String>,
    can_edit: Signal<bool>,
    is_admin: Signal<bool>,
    directory: Stored<DirectoryBinding>,
    contact_records: Signal<Vec<ContactRecord>>,
    share_open: Signal<bool>,
    share_rows: Signal<Vec<ShareRow>>,
    saving: Signal<bool>,
) -> impl IntoElement {
    let make_list = move || {
        view()
            .gap_4()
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
    };
    // ── Share view (when open, replaces even the editor) ──
    when(
        move || share_open.get() && open_doc.get().is_some(),
        move || {
            let idx = open_doc.get().unwrap_or(0);
            share_view(
                doc_anchors.clone(),
                idx,
                share_rows.clone(),
                share_open.clone(),
                saving.clone(),
                contact_records.clone(),
                keyhive.clone(),
                directory.clone(),
                vault_session.clone(),
                error_msg.clone(),
            )
        },
    )
    .otherwise(move || {
        // ── Typed Document Editor (when a document is open) ──
        when(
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
                    let admin_gate = is_admin;
                    effect(move || {
                        let idx = open_doc.get();
                        doc_anchors.get();
                        if let Some(idx) = idx {
                            recompute_can_edit(keyhive.clone(), doc_anchors.clone(), idx, can_edit);
                            recompute_can_share(
                                keyhive.clone(),
                                doc_anchors.clone(),
                                idx,
                                admin_gate,
                            );
                        } else {
                            can_edit.set(false);
                            admin_gate.set(false);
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
                        is_admin,
                        vault_session,
                        error_msg,
                        open_share_handler(
                            directory.clone(),
                            keyhive.clone(),
                            doc_anchors.clone(),
                            idx,
                            share_rows.clone(),
                            share_open.clone(),
                        ),
                    )
                } else {
                    view().child(text("Document not found"))
                }
            },
        )
        .otherwise(move || make_list())
    })
}

/// The Settings tab (ticket 003 D3/D5): your connection address — the
/// endpoint id, treated like a phone number — and its explicit rotation
/// control. Everything here is yours alone.
fn settings_tab(
    sync_handle: Stored<Option<SyncHandle>>,
    vault_session: Stored<Option<UnlockedVault>>,
    keyhive: Stored<Option<KeyhiveHandle>>,
    error_msg: Signal<Option<String>>,
    rotate_status: Signal<Option<String>>,
) -> View {
    section(
        "Connection Address",
        endpoint_settings_view(
            sync_handle,
            vault_session,
            keyhive,
            error_msg,
            rotate_status,
        ),
    )
}

/// Your connection address and its rotation (ticket 003 item C): the
/// endpoint id is like a phone number — stable across restarts until the
/// user gets a new one. Rotation queues into the vault and applies next
/// boot; contacts learn it from the first dial (contacts exchange), or
/// from a fresh ticket sent out-of-band.
fn endpoint_settings_view(
    sync_handle: Stored<Option<SyncHandle>>,
    vault_session: Stored<Option<UnlockedVault>>,
    keyhive: Stored<Option<KeyhiveHandle>>,
    error_msg: Signal<Option<String>>,
    rotate_status: Signal<Option<String>>,
) -> View {
    view().child(when(
        move || sync_handle.with(|s| s.is_some()),
        move || {
            let rotate_status = rotate_status;
            let vault_session = vault_session;
            let keyhive = keyhive;
            let error_msg = error_msg;
            view()
                .gap_1()
                .child(
                    text(move || {
                        sync_handle
                            .with(|s| s.as_ref().map(|h| h.endpoint_id()))
                            .unwrap_or_default()
                    })
                    .text_size(px(13.0)),
                )
                .child(action_button(
                    "Get a New Address",
                    move || theme().secondary,
                    move || theme().secondary_foreground,
                    {
                        let vault_session = vault_session;
                        let keyhive = keyhive;
                        let rotate_status = rotate_status;
                        let error_msg = error_msg;
                        move || {
                            let Some(mut session) =
                                vault_session.with(|v| v.clone())
                            else {
                                error_msg.set(Some(
                                    "the vault session is not open".to_string(),
                                ));
                                return;
                            };
                            let next = SecretKey::generate().to_bytes();
                            session.request_endpoint_rotation(next);
                            vault_session.with(|v| *v = Some(session.clone()));
                            rotate_status.set(Some(format!(
                                "New address queued: it applies the next time you open Galvanized. Contacts learn it from your first dial after that, or send them a fresh ticket."
                            )));
                            // Reseal from THIS session (with the queue
                            // already in the payload) so a quick exit
                            // before the periodic snapshot loop cannot
                            // drop the queued rotation.
                            let Some(handle) = keyhive.with(|k| k.clone()) else {
                                error_msg.set(Some(
                                    "the keyhive handle is missing".to_string(),
                                ));
                                return;
                            };
                            let error_msg = error_msg;
                            spawn_detached(async move {
                                let archive = handle
                                    .archive_snapshot()
                                    .await
                                    .unwrap_or_default();
                                if let Err(e) =
                                    session.store_snapshot(&archive).await
                                {
                                    tracing::error!(
                                        error = %e,
                                        "queueing the endpoint rotation failed"
                                    );
                                    error_msg.set(Some(format!(
                                        "queueing the new address failed: {e}"
                                    )));
                                } else {
                                    tracing::info!(
                                        "endpoint rotation queued and sealed"
                                    );
                                }
                            });
                        }
                    },
                ))
                .child(when(
                    move || rotate_status.get().is_some(),
                    move || {
                        view().child(
                            text(move || rotate_status.get().unwrap_or_default())
                                .text_size(px(13.0))
                                .text_color(move || theme().muted_foreground),
                        )
                    },
                ))
        },
    ))
}

/// The address book roster: known contacts from the synced directory
/// document (ticket 008 Q5-a). The per-contact pages (ticket 003 item B)
/// land next; for now a row is the display name / identity.
/// The address book (ticket 001 decision 2 / 002): the synced directory's
/// roster — pressable rows with a live status dot, petname → display name
/// → short key, and state. Press opens the per-contact page (the
/// `open_doc` pattern), which replaces the roster until ← Back.
/// The address book (ticket 001 decision 2 / 002): pressable rows with a
/// live status dot, petname → display name → short key, and state.
/// Press opens the per-contact page (the `open_doc` pattern), which
/// replaces the roster until ← Back. Reads go through the hoisted
/// `records` signal — see the comment in [`address_book_view`].
fn address_book_view(
    directory: Stored<DirectoryBinding>,
    records: Signal<Vec<ContactRecord>>,
    connected_peers: Signal<Vec<String>>,
    open_contact: Signal<Option<String>>,
    shared_docs: Signal<Vec<(String, String)>>,
    doc_anchors: Signal<Vec<String>>,
    sync_handle: Stored<Option<SyncHandle>>,
    keyhive: Stored<Option<KeyhiveHandle>>,
    vault_session: Stored<Option<UnlockedVault>>,
    error_msg: Signal<Option<String>>,
    redial_unreachable: Signal<Vec<String>>,
    telemetry: Signal<TelemetrySnapshot>,
) -> View {
    // Read state through the hoisted `records` signal DIRECTLY — a read
    // through the `directory` Stored is untracked (nsh-core: Stored reads
    // subscribe nothing), so neither a `when` flip nor a `dynamic` region
    // below would ever re-run on boot's rehydrate. `Signal::set` from the
    // directory binding's rehydrate notifies these tracked reads.
    // One dynamic region re-running whenever any read changes: the rows
    // re-make on a hydrate, a ticket re-aim, a connect, or a disconnect.
    view()
        .gap_2()
        .child(dynamic(move || match open_contact.get() {
            None => roster_view(records, connected_peers, open_contact).into_element(),
            Some(identity_hex) => {
                let record = records
                    .get_untracked()
                    .into_iter()
                    .find(|r| r.identity_hex == identity_hex);
                let Some(record) = record else {
                    // The record vanished while open (another surface's or
                    // peer's write): show it; ← Back returns to the list.
                    return view()
                        .gap_2()
                        .child(action_button(
                            "← Back",
                            move || theme().secondary,
                            move || theme().secondary_foreground,
                            move || open_contact.set(None),
                        ))
                        .child(
                            text("This contact is no longer in the directory.")
                                .text_size(px(13.0))
                                .text_color(move || theme().muted_foreground),
                        )
                        .into_element();
                };
                contact_page(
                    record,
                    directory,
                    connected_peers,
                    open_contact,
                    shared_docs,
                    doc_anchors,
                    sync_handle,
                    keyhive,
                    vault_session,
                    error_msg,
                    redial_unreachable,
                    telemetry,
                )
                .into_element()
            }
        }))
}

/// The per-contact page (ticket 002's ruled shape): identity + their ticket
/// [Copy], connection state + [Redial], petname (one per contact — the
/// record field, 2026-12-05 ruling), the private metadata editor
/// (phone/email/notes, edits write immediately — the doc is the store),
/// the read-only shared-documents section (probe-derived), and Remove
/// Contact (confirm → revoke-all → unregister → unpin).
///
/// The page reads the record snapshot untracked: it re-runs only when the
/// contact opens/closes, so the metadata inputs survive external record
/// writes (each keystroke writes the directory, so a tracked record read
/// would rebuild the input out from under every keystroke). The live
/// pieces — connection state, shared documents — are reactive closures
/// inside.
///
/// The wire-telemetry row: this contact's live readout — rate + cumulative
/// wire totals + the latency line (direct vs relay separately) + the
/// per-ALPN breakdown + the 60-sample sparkline. Reads the hoisted
/// `telemetry` signal (per KNOWN_TRAPS: a read through the `Stored` sync
/// handle is untracked, so the row cannot live on the handle).
fn contact_telemetry_row(telemetry: Signal<TelemetrySnapshot>, identity_hex_for_row: &str) -> View {
    let identity_hex = identity_hex_for_row.to_string();
    let identity_hex_when = identity_hex.clone();
    view().child(
        when(
            move || {
                telemetry
                    .get()
                    .contacts
                    .get(&identity_hex_when)
                    .is_some_and(|t| !t.by_alpn.is_empty())
            },
            move || contact_telemetry_rows(telemetry, &identity_hex),
        )
        .otherwise(move || {
            text("No live connection — the wire readout fills in while they're connected.")
                .text_size(px(13.0))
                .text_color(move || theme().muted_foreground)
        }),
    )
}

/// The live readout rows themselves (only rendered while a connection is
/// tracked for this contact).
fn contact_telemetry_rows(telemetry: Signal<TelemetrySnapshot>, identity_hex: &str) -> View {
    view().gap_1().children(
        telemetry
            .get()
            .contacts
            .get(identity_hex)
            .into_iter()
            .flat_map(|t| telemetry_row_views(t)),
    )
}

/// A contact's per-ALPN readout as rows: one summary line (rate + totals +
/// latency, direct vs relay split) per ALPN, then the sparkline fed from
/// the 60-sample ring.
fn telemetry_row_views(tele: &ContactTelemetry) -> Vec<Text> {
    let mut rows = Vec::new();
    for (alpn, row) in &tele.by_alpn {
        let mut line = format!(
            "{}: ↑ {} {}· ↓ {} {} · totals ↑ {} / ↓ {}",
            alpn_label(alpn),
            fmt_bytes(row.up_rate),
            if row.up_rate > 0 || row.down_rate > 0 {
                "/s"
            } else {
                " "
            },
            fmt_bytes(row.down_rate),
            if row.up_rate > 0 || row.down_rate > 0 {
                "/s"
            } else {
                " "
            },
            fmt_bytes(row.sent_bytes),
            fmt_bytes(row.recv_bytes),
        );
        if row.bandwidth_estimate.is_some()
            || row.cwnd.is_some()
            || row.current_mtu.is_some()
            || row.lost_bytes > 0
        {
            line.push_str(" · debug:");
            if let Some(bw) = row.bandwidth_estimate {
                line.push_str(&format!(" est {}b/s", bw));
            }
            if let Some(cwnd) = row.cwnd {
                line.push_str(&format!(" cwnd {}", fmt_bytes(cwnd)));
            }
            if let Some(mtu) = row.current_mtu {
                line.push_str(&format!(" mtu {mtu}"));
            }
            if row.lost_bytes > 0 {
                line.push_str(&format!(" lost {}", fmt_bytes(row.lost_bytes)));
            }
        }
        rows.push(
            text(line)
                .text_size(px(13.0))
                .text_color(move || theme().foreground),
        );
        // Latency line: direct vs relay shown separately (the same wire
        // estimate, split by path kind).
        let latencies = latency_line(row);
        if let Some(latencies) = latencies {
            rows.push(
                text(latencies)
                    .text_size(px(12.0))
                    .text_color(move || theme().muted_foreground),
            );
        }
    }
    // The sparkline rides the contact's per-second ring (one glyph per
    // sample, oldest first; the glyph weight follows the up+down bytes).
    if let Some(spark) = sparkline(&tele.ring) {
        rows.push(
            text(spark)
                .text_size(px(11.0))
                .text_color(move || theme().muted_foreground),
        );
    }
    rows
}

/// The per-contact readout row's latency fragment: the selected path's
/// estimate plus the direct/relay split when both exist.
fn latency_line(row: &crate::conn_telemetry::AlpnTelemetry) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(rtt) = row.rtt {
        parts.push(format!("rtt {}", fmt_duration(rtt)));
    }
    if let Some(direct) = row.direct_rtt {
        parts.push(format!("direct {}", fmt_duration(direct)));
    }
    if let Some(relay) = row.relay_rtt {
        parts.push(format!("relay {}", fmt_duration(relay)));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// The ALPN's row label: the app's own protocols get short names;
/// anything else displays verbatim.
fn alpn_label(alpn: &str) -> &str {
    match alpn {
        "subduction/0" => "sync",
        "galvanized/contacts/0" => "contacts",
        other => other,
    }
}

/// Wire bytes as a short form: B, then KiB/MiB/GiB with one decimal.
fn fmt_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < KIB * KIB {
        format!("{:.1} KiB", b / KIB)
    } else if b < KIB * KIB * KIB {
        format!("{:.1} MiB", b / (KIB * KIB))
    } else {
        format!("{:.1} GiB", b / (KIB * KIB * KIB))
    }
}

/// A round-trip time as a short form: under a second shows one decimal
/// in ms, over a second shows one decimal in s.
fn fmt_duration(duration: Duration) -> String {
    let millis = duration.as_secs_f64() * 1000.0;
    if millis < 1000.0 {
        format!("{millis:.1} ms")
    } else {
        format!("{:.2} s", millis / 1000.0)
    }
}

/// The contact's 60-sample ring as block glyphs sized against the ring's
/// own busiest sample. The up and down counts share one glyph (weight =
/// up + down bytes); an idle ring draws thin.
fn sparkline(ring: &VecDeque<(u64, u64)>) -> Option<String> {
    const BLOCKS: [&str; 8] = ["▏", "▎", "▍", "▌", "▋", "▊", "▉", "█"];
    let max = ring
        .iter()
        .map(|(up, down)| up + down)
        .max()
        .unwrap_or_default();
    (max > 0).then(|| {
        let mut line = String::with_capacity(ring.len());
        for (up, down) in ring {
            let weight = (up + down).min(u64::MAX - 8);
            let index = ((weight * 8 / (max + 1)) as usize).min(7);
            line.push_str(if weight == 0 {
                "\u{2007}"
            } else {
                BLOCKS[index]
            });
        }
        line
    })
}

#[allow(clippy::too_many_arguments)]
fn contact_page(
    record: ContactRecord,
    directory: Stored<DirectoryBinding>,
    connected_peers: Signal<Vec<String>>,
    open_contact: Signal<Option<String>>,
    shared_docs: Signal<Vec<(String, String)>>,
    doc_anchors: Signal<Vec<String>>,
    sync_handle: Stored<Option<SyncHandle>>,
    keyhive: Stored<Option<KeyhiveHandle>>,
    vault_session: Stored<Option<UnlockedVault>>,
    error_msg: Signal<Option<String>>,
    redial_unreachable: Signal<Vec<String>>,
    telemetry: Signal<TelemetrySnapshot>,
) -> View {
    let identity_hex = record.identity_hex.clone();
    let hex_for_state = identity_hex.clone();
    let hex_for_set = identity_hex.clone();
    let hex_for_remove_p = identity_hex.clone();
    let hex_for_fields = identity_hex.clone();
    let hex_for_remove_c = identity_hex.clone();
    let display_name = record
        .petname
        .clone()
        .or(record.display_name.clone())
        .unwrap_or_else(|| truncate_hex(&record.identity_hex, 12));
    let state = move || connected_peers_state(&connected_peers, &hex_for_state);

    let ticket = record
        .ticket
        .as_ref()
        .and_then(|t| ConnectionCard::from_str(t).ok());
    let petname_stored = record.petname.clone().filter(|p| !p.is_empty());

    // Metadata inputs: seeded from the record snapshot when the page opens.
    // Each on_change writes ONE field into the directory doc (upsert
    // semantics keep every other field); the local signal keeps the input
    // stable while typing.
    let phone_input = signal(record.phone.clone().unwrap_or_default());
    let email_input = signal(record.email.clone().unwrap_or_default());
    let notes_input = signal(record.notes.clone().unwrap_or_default());
    let petname_input = signal(record.petname.clone().unwrap_or_default());

    let set_phone = |r: &mut ContactRecord, v: String| {
        r.phone = Some(v);
    };
    let set_email = |r: &mut ContactRecord, v: String| {
        r.email = Some(v);
    };
    let set_notes = |r: &mut ContactRecord, v: String| {
        r.notes = Some(v);
    };
    let set_petname = |r: &mut ContactRecord, v: String| {
        r.petname = Some(v);
    };

    view()
        .gap_2()
        .child(action_button(
            "← Back",
            move || theme().secondary,
            move || theme().secondary_foreground,
            move || open_contact.set(None),
        ))
        .child(
            text(display_name.clone())
                .text_size(px(18.0))
                .text_color(move || theme().foreground),
        )
        .child(
            text("Identity (full key, click to copy):")
                .text_size(px(14.0))
                .text_color(move || theme().muted_foreground),
        )
        .child(hex_text(record.identity_hex.clone(), 64))
        .child(
            text(move || format!("Connection: {}", state()))
                .text_size(px(13.0)),
        )
        // ── Wire telemetry (the per-contact readout row) ──
        .child({
            let telemetry = telemetry;
            contact_telemetry_row(telemetry, &record.identity_hex)
        })
        // ── Their ticket (the card they gave / traded) ──
        .child(match &ticket {
            Some(_) => view()
                .flex_row()
                .gap_2()
                .items_center()
                .child(action_button(
                    "Copy Their Ticket",
                    move || theme().secondary,
                    move || theme().secondary_foreground,
                    {
                        let raw = record.ticket.clone();
                        move || {
                            if let Some(raw) = raw.clone() {
                                set_clipboard(raw);
                            }
                        }
                    },
                ))
                .child(action_button(
                    "Redial",
                    move || theme().primary,
                    move || theme().primary_foreground,
                    {
                        let directory = directory;
                        let connected_peers = connected_peers;
                        let vault_session = vault_session;
                        let keyhive = keyhive;
                        let error_msg = error_msg;
                        let redial_unreachable = redial_unreachable;
                        let sh = sync_handle.with(|s| s.clone());
                        let card = ticket.clone();
                        move || {
                            let (Some(sh), Some(card)) = (
                                sh.as_ref().cloned(),
                                card.clone(),
                            ) else {
                                return;
                            };
                            spawn_dial_and_bookkeep(
                                sh,
                                card,
                                directory,
                                connected_peers,
                                vault_session,
                                keyhive,
                                error_msg,
                                redial_unreachable,
                                None,
                            );
                        }
                    },
                )),
            None => view().child(
                text("No ticket stored yet — one travels on the first ticket\nexchange (either side of a paste or invite).")
                    .text_size(px(13.0))
                    .text_color(move || theme().muted_foreground),
            ),
        })
        .child(
            text(match &ticket {
                Some(card) => match card.endpoints.first() {
                    Some(addr) => format!("Their address: {addr:?}"),
                    None => "Their stored ticket carries no endpoint".to_string(),
                },
                None => "Their address line is unknown until a ticket exchange.".to_string(),
            })
            .text_size(px(13.0))
            .text_color(move || theme().muted_foreground),
        )
        // ── Petname: one per contact — a record field (2026-12-05) ──
        .child(
            text("Petname (the name you call them by):")
                .text_size(px(14.0))
                .text_color(move || theme().muted_foreground),
        )
        .child(input_field(petname_input).placeholder("e.g. alice…"))
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(action_button(
                    "Set Petname",
                    move || theme().primary,
                    move || theme().primary_foreground,
                    {
                        let directory = directory;
                        let identity_hex = hex_for_set.clone();
                        let error_msg = error_msg;
                        move || {
                            let name = petname_input.get_untracked();
                            let name = name.trim().to_string();
                            if name.is_empty() {
                                return;
                            }
                            set_field(
                                &directory,
                                &identity_hex,
                                &error_msg,
                                set_petname,
                                name,
                            );
                            petname_input.set(String::new());
                        }
                    },
                ))
                .child(when(
                    move || petname_stored.is_some(),
                    move || {
                        let directory = directory;
                        let identity_hex = hex_for_remove_p.clone();
                        let error_msg = error_msg;
                        action_button(
                            "Remove Petname",
                            move || theme().secondary,
                            move || theme().secondary_foreground,
                            move || {
                                set_field(
                                    &directory,
                                    &identity_hex,
                                    &error_msg,
                                    set_petname,
                                    String::new(),
                                );
                            },
                        )
                    },
                )),
        )
        // ── My notes (private; phone / email / notes, never shared to peers) ──
        .child(
            text("My notes (private — the directory doc's group is you alone):")
                .text_size(px(14.0))
                .text_color(move || theme().muted_foreground),
        )
        .child(write_through_input(phone_input, {
            let directory = directory;
            let identity_hex = hex_for_fields.clone();
            let error_msg = error_msg;
            move |value| {
                set_field(
                    &directory,
                    &identity_hex,
                    &error_msg,
                    set_phone,
                    value.to_owned(),
                );
            }
        }))
        .child(write_through_input(email_input, {
            let directory = directory;
            let identity_hex = hex_for_fields.clone();
            let error_msg = error_msg;
            move |value| {
                set_field(
                    &directory,
                    &identity_hex,
                    &error_msg,
                    set_email,
                    value.to_owned(),
                );
            }
        }))
        .child(write_through_input(notes_input, {
            let directory = directory;
            let identity_hex = hex_for_fields.clone();
            let error_msg = error_msg;
            move |value| {
                set_field(
                    &directory,
                    &identity_hex,
                    &error_msg,
                    set_notes,
                    value.to_owned(),
                );
            }
        }))
        // ── Shared documents (read-only; access probed per doc) ──
        .child(
            text("Shared documents (their access to your docs):")
                .text_size(px(14.0))
                .text_color(move || theme().muted_foreground),
        )
        .child(when(
            move || shared_docs.get().is_empty(),
            move || {
                text("Nothing shared yet — grant access from a document's page.")
                    .text_size(px(13.0))
                    .text_color(move || theme().muted_foreground)
            },
        ))
        .children(
            shared_docs
                .get()
                .into_iter()
                .map(|(anchor, label)| {
                    view()
                        .flex_row()
                        .gap_2()
                        .items_center()
                        .child(
                            text(truncate_hex(&anchor, 28))
                                .text_size(px(13.0))
                                .text_color(move || theme().foreground),
                        )
                        .child(text(label).text_size(px(13.0)).text_color(move ||
                            theme().muted_foreground))
                })
                .collect::<Vec<_>>(),
        )
        // ── Remove Contact (destructive; confirm → revoke-all → remove) ──
        .child(action_button(
            "Remove Contact",
            move || theme().destructive,
            move || theme().popover_foreground,
            {
                let directory = directory;
                let keyhive = keyhive;
                let doc_anchors = doc_anchors;
                let vault_session = vault_session;
                let open_contact = open_contact;
                let error_msg = error_msg;
                let redial_unreachable = redial_unreachable;
                let identity_hex = hex_for_remove_c;
                move || {
                    let prompt = alert_dialog()
                        .title("Remove this Contact?")
                        .description("Revokes their access to your documents and\nremoves their record (with the petname and notes).")
                        .cancel("keep", "Keep")
                        .action("remove", "Remove")
                        .show();
                    let identity_hex = identity_hex.clone();
                    spawn_detached(async move {
                        let Ok(answer) = prompt.await else {
                            error_msg
                                .set(Some("the remove prompt failed".to_string()));
                            return;
                        };
                        if answer.action.as_deref() != Some("remove") {
                            return;
                        }
                        let Some(handle) = keyhive.with(|k| k.clone()) else {
                            error_msg
                                .set(Some("the keyhive handle is missing".to_string()));
                            return;
                        };
                        // Revoke their grants on every doc (failures
                        // surface; revoking continues to removal so the
                        // row never hides a half-removed peer — 002).
                        let doc_hexes = doc_anchors
                            .get_untracked()
                            .into_iter()
                            .filter_map(|a| onomancy::parse_anchor(&a).ok())
                            .map(|parsed| {
                                hex::encode(parsed.verifying_key().to_bytes())
                            })
                            .collect::<Vec<_>>();
                        let failures = handle
                            .revoke_member_everywhere(&identity_hex, doc_hexes)
                            .await;
                        if !failures.is_empty() {
                            error_msg.set(Some(format!(
                                "Removal continues, but {} revocation(s) failed: {}",
                                failures.len(),
                                failures
                                    .iter()
                                    .map(|(_, e)| e.clone())
                                    .collect::<Vec<_>>()
                                    .join("; ")
                            )));
                        }
                        if let Err(e) = directory
                            .with(|d| d.remove_contact(&identity_hex))
                        {
                            error_msg.set(Some(format!(
                                "removing the record failed: {e}"
                            )));
                            return;
                        }
                        let gone = identity_hex.clone();
                        redial_unreachable.update(|l| {
                            l.retain(|id| id != &gone);
                        });
                        // A revocation mints membership ops: re-seal the
                        // vault archive (the ticket-008 snapshot hooks).
                        crate::spawn_vault_snapshot(vault_session, keyhive);
                        open_contact.set(None);
                    });
                }
            },
        ))
}

/// Write one field of a contact record (upsert keeps the rest) and surface
/// a failure on the given error signal.
fn set_field(
    directory: &Stored<DirectoryBinding>,
    identity_hex: &str,
    error_msg: &Signal<Option<String>>,
    field: fn(&mut ContactRecord, String),
    value: String,
) {
    let mut update = ContactRecord::empty(identity_hex.to_string());
    field(&mut update, value);
    if let Err(e) = directory.with(|d| d.add_contact(update)) {
        error_msg.set(Some(e.to_string()));
    }
}

/// `input_field` plus a write-through callback per change: the per-contact
/// metadata editor's doc writes.
fn write_through_input(value: Signal<String>, on_write: impl Fn(&str) + 'static) -> Input {
    input()
        .p_2()
        .rounded_md()
        .border_1()
        .border_color(move || theme().border)
        .focus(move |s| s.border_color(theme().border.map(|color| color.lighten(0.6))))
        .value(move || value.get())
        .on_change(move |v: &str| {
            value.set(v.to_owned());
            on_write(v);
        })
}

/// The contact roster: the empty state or the pressable status rows (ticket
/// 001 decision 2 / 002). Reads tracked by the caller's `dynamic` region:
/// rows re-make on every record or connection change.
fn roster_view(
    records: Signal<Vec<ContactRecord>>,
    connected_peers: Signal<Vec<String>>,
    open_contact: Signal<Option<String>>,
) -> View {
    let contacts = records.get();
    if contacts.is_empty() {
        return view().child(
            text("No contacts yet — exchange a ticket in Connections below.")
                .text_size(px(13.0))
                .text_color(move || theme().muted_foreground),
        );
    }
    view()
        .gap_1()
        .child(
            text("Known contacts (from the synced directory):")
                .text_size(px(14.0))
                .text_color(move || theme().muted_foreground),
        )
        .children(contacts.into_iter().map(|record| {
            let identity_hex = record.identity_hex.clone();
            let open_contact = open_contact.clone();
            let label = record
                .petname
                .clone()
                .or(record.display_name.clone())
                .unwrap_or_else(|| truncate_hex(&identity_hex, 12));
            let id_for_press = identity_hex.clone();
            let id_for_dot = identity_hex.clone();
            let id_for_state = identity_hex.clone();
            view()
                .flex_1()
                .px_2()
                .py_1()
                .rounded(px(4.0))
                .flex_row()
                .gap_2()
                .items_center()
                .hover(|s| s.bg(move || theme().muted))
                .active(|s| s.bg(move || theme().accent))
                .on_press(move || open_contact.set(Some(id_for_press.clone())))
                .child(text("●").text_size(px(14.0)).text_color(move || {
                    if connected_peers.get().iter().any(|p| p == &id_for_dot) {
                        theme().primary
                    } else {
                        theme().muted_foreground
                    }
                }))
                .child(
                    text(label)
                        .text_size(px(14.0))
                        .text_color(move || theme().foreground),
                )
                .child(view().flex_1())
                .child(
                    text(move || connected_peers_state(&connected_peers, &id_for_state))
                        .text_size(px(13.0))
                        .text_color(move || theme().muted_foreground),
                )
                .child(text("▸").text_color(move || theme().muted_foreground))
        }))
}

/// A contact's connection-state label (two states today: the dial-in-flight
/// state arrives with the status bridge rework).
fn connected_peers_state(connected_peers: &Signal<Vec<String>>, identity_hex: &str) -> String {
    if connected_peers.get().iter().any(|p| p == identity_hex) {
        "Connected".to_string()
    } else {
        "Disconnected".to_string()
    }
}

/// A power level as a label (the shared-documents rows, ticket 002).
fn power_label(power: Option<keyline::power::Power>) -> String {
    use keyline::power::Power;
    match power {
        Some(Power::Admin) => "Admin".to_string(),
        Some(Power::Edit) => "Edit".to_string(),
        Some(Power::Read) => "Read".to_string(),
        Some(Power::Relay) => "Relay".to_string(),
        None => "None".to_string(),
    }
}

/// A share view's picker row: a directory contact, the committed access
/// before this Save (`live`), and the picker's current position (`chosen`,
/// inert until Save — pickers edit freely and one Save applies the diff).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShareRow {
    pub(crate) identity_hex: String,
    pub(crate) label: String,
    pub(crate) live: Option<keyline::power::Power>,
    pub(crate) chosen: Option<keyline::power::Power>,
}

/// Recompute whether the local identity holds Admin on the document at
/// `idx`: the Share surface's gate (only Admins may grant or revoke). Same
/// UX-guard shape as `recompute_can_edit`.
fn recompute_can_share(
    keyhive: Stored<Option<KeyhiveHandle>>,
    doc_anchors: Signal<Vec<String>>,
    idx: usize,
    can_share: Signal<bool>,
) {
    let handle = keyhive.with(|kh| kh.clone());
    let Some(kh) = handle else {
        can_share.set(false);
        return;
    };
    let Some(anchor) = doc_anchors.get().get(idx).cloned() else {
        can_share.set(false);
        return;
    };
    let Ok(parsed) = onomancy::parse_anchor(&anchor) else {
        can_share.set(false);
        return;
    };
    let doc_hex = hex::encode(parsed.verifying_key().to_bytes());
    let self_hex = kh.identity_hex();
    spawn_detached(async move {
        let access = kh.access_for_doc(&self_hex, &doc_hex).await.ok().flatten();
        let admin = matches!(access, Some(keyline::power::Power::Admin));
        if can_share.get() != admin {
            can_share.set(admin);
        }
    });
}

/// Opens the share view for the open document: one picker row per
/// directory record (petname → display name → short key), each row's
/// committed access hydrating asynchronously so the picker starts on
/// that value.
fn open_share_view(
    directory: Stored<DirectoryBinding>,
    keyhive: Stored<Option<KeyhiveHandle>>,
    doc_hex: String,
    share_rows: Signal<Vec<ShareRow>>,
    share_open: Signal<bool>,
) {
    let records = directory.with(|d| d.contacts().get());
    let rows: Vec<ShareRow> = records
        .iter()
        .map(|record| ShareRow {
            identity_hex: record.identity_hex.clone(),
            label: record
                .petname
                .clone()
                .or(record.display_name.clone())
                .unwrap_or_else(|| truncate_hex(&record.identity_hex, 12)),
            live: None,
            chosen: None,
        })
        .collect();
    share_rows.update(|current| *current = rows);
    share_open.set(true);
    let Some(kh) = keyhive.with(|k| k.clone()) else {
        return;
    };
    spawn_detached(async move {
        let snapshot = share_rows.get_untracked();
        for (idx, row) in snapshot.iter().enumerate() {
            let access = kh
                .access_for_doc(&row.identity_hex, &doc_hex)
                .await
                .ok()
                .flatten();
            share_rows.update(|current| {
                if let Some(row) = current.get_mut(idx) {
                    row.live = access;
                    row.chosen = access;
                }
            });
        }
    });
}

/// The share view for the open document: the directory roster with one
/// access picker per contact, the self row fixed Admin, and one Save
/// applying the whole diff at commit time — re-reading the committed
/// access first, so a stale picker never clobbers another admin's change.
#[allow(clippy::too_many_arguments)]
fn share_view(
    doc_anchors: Signal<Vec<String>>,
    idx: usize,
    share_rows: Signal<Vec<ShareRow>>,
    share_open: Signal<bool>,
    saving: Signal<bool>,
    contact_records: Signal<Vec<ContactRecord>>,
    keyhive: Stored<Option<KeyhiveHandle>>,
    directory: Stored<DirectoryBinding>,
    vault_session: Stored<Option<UnlockedVault>>,
    error_msg: Signal<Option<String>>,
) -> View {
    let rows = share_rows.get();
    let anchor_str = doc_anchors.get().get(idx).cloned().unwrap_or_default();
    let self_label = keyhive
        .with(|kh| {
            kh.as_ref()
                .map(|kh| format!("You (self) — {}…", truncate_hex(&kh.identity_hex(), 8)))
        })
        .unwrap_or_else(|| "You (self)".to_string());
    let dirty = rows.iter().any(|row| row.live != row.chosen);
    view()
        .gap_3()
        .px_4()
        .py_3()
        .rounded(px(8.0))
        .bg(move || theme().card)
        // Header: Back (with the unsaved-changes guard), the document, and Save.
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(action_button(
                    "Back",
                    move || theme().secondary,
                    move || theme().secondary_foreground,
                    {
                        let share_rows = share_rows.clone();
                        let share_open = share_open.clone();
                        let saving = saving.clone();
                        move || {
                            if saving.get_untracked() {
                                return;
                            }
                            let dirty = share_rows
                                .get_untracked()
                                .iter()
                                .any(|row| row.live != row.chosen);
                            if !dirty {
                                share_open.set(false);
                                return;
                            }
                            let prompt = alert_dialog()
                                .title("Discard unsaved changes?")
                                .description(
                                    "You have picked access levels that are not applied yet.",
                                )
                                .cancel("stay", "Keep editing")
                                .action("discard", "Discard")
                                .show();
                            let share_rows = share_rows.clone();
                            spawn_detached(async move {
                                let discard = matches!(
                                    prompt.await,
                                    Ok(answer) if answer.action.as_deref() == Some("discard")
                                );
                                if discard {
                                    share_rows.update(|current| current.clear());
                                    share_open.set(false);
                                }
                            });
                        }
                    },
                ))
                .child(
                    text("Share this document")
                        .text_size(px(15.0))
                        .text_color(move || theme().foreground),
                )
                .child(view().flex_1())
                .child(when(
                    move || dirty,
                    move || {
                        text("Unsaved changes")
                            .text_size(px(12.0))
                            .text_color(move || theme().destructive)
                    },
                ))
                .child(action_button(
                    move || {
                        if saving.get() { "Saving…" } else { "Save" }
                    },
                    move || theme().primary,
                    move || theme().primary_foreground,
                    {
                        let keyhive = keyhive.clone();
                        let doc_anchors = doc_anchors.clone();
                        let share_rows = share_rows.clone();
                        let saving = saving.clone();
                        let contact_records = contact_records.clone();
                        let directory = directory.clone();
                        let vault_session = vault_session.clone();
                        let error_msg = error_msg.clone();
                        move || {
                            if saving.get_untracked() {
                                return;
                            }
                            let Some(kh) = keyhive.with(|k| k.clone()) else {
                                error_msg.set(Some("the identity is not unlocked yet".to_string()));
                                return;
                            };
                            let Some(anchor_str) = doc_anchors.get_untracked().get(idx).cloned()
                            else {
                                return;
                            };
                            let Ok(parsed) = onomancy::parse_anchor(&anchor_str) else {
                                return;
                            };
                            let doc_hex = hex::encode(parsed.verifying_key().to_bytes());
                            let rows = share_rows.get_untracked();
                            let chosen = rows
                                .iter()
                                .map(|row| crate::shares::ChosenAccess {
                                    identity_hex: row.identity_hex.clone(),
                                    live: row.live,
                                    chosen: row.chosen,
                                })
                                .collect();
                            saving.set(true);
                            let self_hex = kh.identity_hex();
                            spawn_detached(async move {
                                match crate::shares::compute_access_diff(
                                    &kh, &self_hex, &doc_hex, chosen,
                                )
                                .await
                                {
                                    Ok((changes, refreshed)) => {
                                        let mut failures: Vec<String> = Vec::new();
                                        let mut final_levels: std::collections::HashMap<
                                            String,
                                            Option<keyline::power::Power>,
                                        > = std::collections::HashMap::new();
                                        // (filled below by the per-change
                                        // application)
                                        for (change, outcome) in
                                            crate::shares::apply_access_changes(
                                                &kh, &doc_hex, changes,
                                            )
                                            .await
                                        {
                                            match (change, outcome) {
                                                (
                                                    crate::shares::AccessChange::Grant {
                                                        identity_hex,
                                                        power: _unused,
                                                    },
                                                    Err(e),
                                                ) => {
                                                    failures.push(e);
                                                    // A failed row re-anchors to
                                                    // re-read truth in the
                                                    // refresh below and keeps the
                                                    // chosen position to retry.
                                                    final_levels.insert(identity_hex, None);
                                                }
                                                (
                                                    crate::shares::AccessChange::Revoke {
                                                        identity_hex,
                                                    },
                                                    Err(e),
                                                ) => {
                                                    failures.push(e);
                                                    final_levels.insert(identity_hex, None);
                                                }
                                                (
                                                    crate::shares::AccessChange::Grant {
                                                        identity_hex,
                                                        power,
                                                    },
                                                    Ok(()),
                                                ) => {
                                                    // The request rides the
                                                    // contact's pending-shares
                                                    // field until it delivers on
                                                    // a later dial; delivery
                                                    // clears the entries. The
                                                    // grant reaches a CONNECTED
                                                    // peer through the
                                                    // keyhive-event sync
                                                    // regardless.
                                                    let invite = directory::PendingShare {
                                                        invite_id: crate::shares::new_invite_id(),
                                                        doc_anchor: anchor_str.clone(),
                                                        access: crate::shares::access_tag(power)
                                                            .to_string(),
                                                    };
                                                    append_pending_share(
                                                        &directory,
                                                        &contact_records,
                                                        &identity_hex,
                                                        invite,
                                                    );
                                                    final_levels.insert(identity_hex, Some(power));
                                                }
                                                (
                                                    crate::shares::AccessChange::Revoke {
                                                        identity_hex,
                                                    },
                                                    Ok(()),
                                                ) => {
                                                    // A revoked access makes any
                                                    // still-undelivered request
                                                    // to this doc obsolete.
                                                    drop_pending_shares_for_doc(
                                                        &directory,
                                                        &contact_records,
                                                        &identity_hex,
                                                        &anchor_str,
                                                    );
                                                    final_levels.insert(identity_hex, None);
                                                }
                                            }
                                        }
                                        // Refresh the picker state against
                                        // committed truth: applied rows align
                                        // their picker; failed rows re-anchor
                                        // to the re-read value and keep the
                                        // chosen position for a retry.
                                        share_rows.update(|current| {
                                            for row in current.iter_mut() {
                                                if let Some(final_level) =
                                                    final_levels.get(&row.identity_hex)
                                                {
                                                    row.live = *final_level;
                                                    row.chosen = *final_level;
                                                } else if let Some(refreshed_row) =
                                                    refreshed.iter().find(|refreshed_row| {
                                                        refreshed_row.identity_hex
                                                            == row.identity_hex
                                                    })
                                                {
                                                    row.live = refreshed_row.live;
                                                }
                                            }
                                        });
                                        crate::spawn_vault_snapshot(
                                            vault_session.clone(),
                                            keyhive.clone(),
                                        );
                                        if !failures.is_empty() {
                                            error_msg.set(Some(failures.join(" · ")));
                                        }
                                        saving.set(false);
                                    }
                                    Err(e) => {
                                        error_msg.set(Some(e));
                                        saving.set(false);
                                    }
                                }
                            });
                        }
                    },
                )),
        )
        // The self row: fixed Admin, never a picker.
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .rounded(px(4.0))
                .bg(move || theme().muted)
                .child(view().flex_1().child(text(self_label).text_size(px(14.0))))
                .child(
                    text("Admin")
                        .text_size(px(13.0))
                        .text_color(move || theme().muted_foreground),
                ),
        )
        // One picker row per directory record.
        .child(if rows.is_empty() {
            view().child(
                text("No contacts yet — exchange a ticket before sharing.")
                    .text_size(px(13.0))
                    .text_color(move || theme().muted_foreground),
            )
        } else {
            view().gap_1().children(
                rows.into_iter()
                    .enumerate()
                    .map(|(row_index, row)| {
                        share_row_view(
                            row,
                            row_index,
                            share_rows.clone(),
                            contact_records.clone(),
                            anchor_str.clone(),
                        )
                    })
                    .collect::<Vec<_>>(),
            )
        })
        // Honest delivery copy: grants take effect immediately over the
        // keyhive-event sync when the peer is connected; undelivered
        // requests ride the pending-shares field until their next connect.
        .child(
            text("A grant takes effect when the contact next connects; its request delivers then.")
                .text_size(px(12.0))
                .text_color(move || theme().muted_foreground),
        )
}

/// One picker row: contact label, five access buttons (the established
/// picker shape), and the local delivery state of this document's request.
fn share_row_view(
    row: ShareRow,
    row_index: usize,
    share_rows: Signal<Vec<ShareRow>>,
    contact_records: Signal<Vec<ContactRecord>>,
    anchor_str: String,
) -> View {
    let identity_hex = row.identity_hex.clone();
    let label = row.label.clone();
    let row_live = row.live;
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .px_2()
        .py_1()
        .rounded(px(4.0))
        .child(
            view().flex_1().child(
                text(label)
                    .text_size(px(14.0))
                    .text_color(move || theme().foreground),
            ),
        )
        .child(view().flex_row().gap_1().children(access_picker_buttons(
            row.live,
            row.chosen,
            row_index,
            share_rows.clone(),
        )))
        .child(
            text(move || {
                pending_state_text(&contact_records, &anchor_str, &identity_hex, row_live)
            })
            .text_size(px(12.0))
            .text_color(move || theme().muted_foreground),
        )
}

/// The five picker buttons for one row (None / Relay / Read / Edit /
/// Admin), styled like the editor's power picker: the chosen level is
/// raised on the primary color, the rest stay muted.
fn access_picker_buttons(
    live: Option<keyline::power::Power>,
    chosen: Option<keyline::power::Power>,
    row_index: usize,
    share_rows: Signal<Vec<ShareRow>>,
) -> Vec<View> {
    let options = [
        ("None", None),
        ("Relay", Some(keyline::power::Power::Relay)),
        ("Read", Some(keyline::power::Power::Read)),
        ("Edit", Some(keyline::power::Power::Edit)),
        ("Admin", Some(keyline::power::Power::Admin)),
    ];
    options
        .into_iter()
        .map(|(label, level)| {
            let is_selected = chosen == level;
            let share_rows = share_rows.clone();
            action_button(
                label,
                move || {
                    if is_selected {
                        theme().primary
                    } else {
                        theme().muted
                    }
                },
                move || {
                    if is_selected {
                        theme().primary_foreground
                    } else {
                        theme().muted_foreground
                    }
                },
                move || {
                    share_rows.update(|current| {
                        if let Some(row) = current.get_mut(row_index) {
                            row.chosen = level;
                        }
                    });
                },
            )
        })
        .collect()
}

/// This document's delivery-state label for a contact, from local
/// bookkeeping: a still-undelivered request reads `pending (unreachable)`,
/// a delivered grant reads `shared`. Directory updates re-render the rows,
/// so the label flips when the dial sweep clears the entry.
fn pending_state_text(
    contact_records: &Signal<Vec<ContactRecord>>,
    anchor_str: &str,
    identity_hex: &str,
    live: Option<keyline::power::Power>,
) -> String {
    let pending = contact_records
        .get()
        .iter()
        .find(|record| record.identity_hex == identity_hex)
        .and_then(|record| record.pending_shares.as_ref())
        .is_some_and(|pending| pending.iter().any(|entry| entry.doc_anchor == anchor_str));
    if pending {
        "pending (unreachable)".to_string()
    } else if live.is_some() {
        "shared".to_string()
    } else {
        String::new()
    }
}

/// Records one undelivered share request against the contact's record
/// (the pending-shares field), keeping the entries that are there.
fn append_pending_share(
    directory: &Stored<DirectoryBinding>,
    contact_records: &Signal<Vec<ContactRecord>>,
    identity_hex: &str,
    invite: directory::PendingShare,
) {
    let mut pending = contact_records
        .get()
        .iter()
        .find(|record| record.identity_hex == identity_hex)
        .and_then(|record| record.pending_shares.clone())
        .unwrap_or_default();
    if let Err(e) = directory
        .with(|d| {
            pending.push(invite);
            d.set_pending_shares(identity_hex, pending)
        })
        .map_err(|e| directory::DirectoryError::from(e))
    {
        tracing::warn!(error = %e, "share: recording the pending request failed");
    }
}

/// Drops one contact's still-undelivered requests for one document (call
/// after a revoke or a successful delivery).
fn drop_pending_shares_for_doc(
    directory: &Stored<DirectoryBinding>,
    contact_records: &Signal<Vec<ContactRecord>>,
    identity_hex: &str,
    anchor_str: &str,
) {
    let remaining = contact_records
        .get()
        .iter()
        .find(|record| record.identity_hex == identity_hex)
        .and_then(|record| record.pending_shares.clone())
        .unwrap_or_default()
        .into_iter()
        .filter(|entry| entry.doc_anchor != anchor_str)
        .collect::<Vec<_>>();
    if let Err(e) = directory.with(|d| d.set_pending_shares(identity_hex, remaining)) {
        match e {
            directory::DirectoryError::InvalidRecord(_) => {}
            _ => {
                tracing::warn!(error = %e, "share: clearing the pending requests failed")
            }
        }
    }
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
                                let a_for_label = a.clone();
                                let a_for_copy = a.clone();
                                // Petnames from the synced namestore (Q5-a):
                                // a named document shows its first petname
                                // path next to the anchor. The binding's
                                // signal is copied out of the Stored (untracked
                                // read) so the LABEL closure can track it — a
                                // pin now updates the label live.
                                let entries_signal = namestore.with(|ns| ns.entries());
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
                                                text(move || {
                                                    let named = entries_signal
                                                        .get()
                                                        .into_iter()
                                                        .find(|entry| entry.target == a_for_label)
                                                        .map(|entry| entry.path);
                                                    match named {
                                                        Some(path) => {
                                                            format!("{path} — {a_for_label}")
                                                        }
                                                        None => a_for_label.clone(),
                                                    }
                                                })
                                                .text_size(px(11.0))
                                                .text_color(move || theme().accent),
                                            ),
                                    )
                                    .child(action_button(
                                        "Copy",
                                        move || theme().secondary,
                                        move || theme().secondary_foreground,
                                        move || {
                                            set_clipboard(a_for_copy.clone());
                                        },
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
            move || {
                let entries_signal = namestore.with(|ns| ns.entries());
                !entries_signal.get().is_empty()
            },
            move || {
                // The entries signal is copied out of the Stored (untracked);
                // the reads below are tracked through it — a pin re-makes
                // this list.
                let entries_signal = namestore.with(|ns| ns.entries());
                view()
                    .gap_1()
                    .child(
                        text("Named documents:")
                            .text_size(px(14.0))
                            .text_color(move || theme().muted_foreground),
                    )
                    .children(
                        entries_signal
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
                            .collect::<Vec<_>>(),
                    )
            },
        ))
}

/// The Contacts tab's ticket exchange (ticket 003): share your ticket,
/// paste a peer's ticket to add and connect (consent alerts gate first
/// sightings and answering invites), and the connected/unreachable peer
/// lists. The connection address itself lives on the Settings tab.
fn connections_view(
    sync_handle: Stored<Option<SyncHandle>>,
    directory: Stored<DirectoryBinding>,
    connection_card: Signal<String>,
    connect_input: Signal<String>,
    connected_peers: Signal<Vec<String>>,
    vault_session: Stored<Option<UnlockedVault>>,
    keyhive: Stored<Option<KeyhiveHandle>>,
    error_msg: Signal<Option<String>>,
    redial_unreachable: Signal<Vec<String>>,
) -> View {
    view()
        .gap_2()
        // Your ticket is the ONLY card (ticket 003): regenerate to pick up
        // a rotated endpoint — a fresh ticket moves any peer's re-dial
        // onto the newest address.
        .child(action_button(
            "Generate My Ticket",
            move || theme().secondary,
            move || theme().secondary_foreground,
            {
                let sync_handle = sync_handle;
                let connection_card = connection_card;
                let error_msg = error_msg;
                move || {
                    let Some(sh) = sync_handle.with(|s| s.clone()) else {
                        error_msg.set(Some(
                            "the ticket is ready once the app finishes opening".to_string(),
                        ));
                        return;
                    };
                    connection_card.set(sh.connection_card().to_string());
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
                        text("Your ticket (share with a peer):")
                            .text_size(px(14.0))
                            .text_color(move || theme().muted_foreground),
                    )
                    .child(hex_text(connection_card.get(), 32).text_size(px(13.0)))
            },
        ))
        // Exchange a ticket with a peer. A known contact connects
        // automatically (the fresh ticket re-aims the redial); a first
        // sighting asks before adding and connecting, per the ruling.
        .child(input_field(connect_input).placeholder("Paste a ticket..."))
        .child(action_button(
            "Connect",
            move || theme().primary,
            move || theme().primary_foreground,
            {
                let sync_handle = sync_handle;
                let directory = directory;
                let connect_input = connect_input;
                let connected_peers = connected_peers;
                let keyhive = keyhive;
                let error_msg = error_msg;
                move || {
                    let raw = connect_input.get_untracked();
                    if raw.is_empty() {
                        return;
                    }
                    let Ok(card) = ConnectionCard::from_str(&raw) else {
                        error_msg.set(Some("could not parse the ticket".to_string()));
                        return;
                    };
                    tracing::info!(endpoints = ?card.endpoints, "connect: parsed ticket");
                    let sh = sync_handle.with(|s| s.clone());
                    if sh.is_none() {
                        error_msg.set(Some(
                            "connecting is ready once the app finishes opening".to_string(),
                        ));
                        return;
                    }
                    let known = directory.with(|d| {
                        d.contacts()
                            .get()
                            .iter()
                            .any(|r| r.identity_hex == card.keyhive_id)
                    });
                    if known {
                        // Already a Contact: connect right away; the fresh
                        // ticket keeps the redial on the newest endpoint.
                        let record = ContactRecord {
                            identity_hex: card.keyhive_id.clone(),
                            ticket: Some(raw.clone()),
                            display_name: None,
                            petname: None,
                            phone: None,
                            email: None,
                            notes: None,
                            pending_shares: None,
                        };
                        if let Err(e) = directory.with(|d| d.add_contact(record)) {
                            error_msg.set(Some(e.to_string()));
                        }
                        connect_and_record(
                            sh.expect("checked above"),
                            card,
                            directory.clone(),
                            connected_peers.clone(),
                            connect_input,
                            vault_session.clone(),
                            keyhive.clone(),
                            error_msg,
                            redial_unreachable,
                        );
                        return;
                    }
                    // First sighting of this Keyhive identity: ask before
                    // adding, per the ticket ruling.
                    let prompt = alert_dialog()
                        .title("Add this Contact?")
                        .description(format!(
                            "This ticket claims Keyhive identity {}…",
                            &card.keyhive_id[..12.min(card.keyhive_id.len())]
                        ))
                        .cancel("cancel", "No")
                        .action("add", "Yes, add and connect")
                        .show();
                    spawn_detached(async move {
                        let answer = match prompt.await {
                            Ok(answer) => answer,
                            Err(e) => {
                                error_msg.set(Some(format!("add-contact prompt failed: {e}")));
                                return;
                            }
                        };
                        if answer.action.as_deref() != Some("add") {
                            return;
                        }
                        let record = ContactRecord {
                            identity_hex: card.keyhive_id.clone(),
                            ticket: Some(raw.clone()),
                            display_name: None,
                            petname: None,
                            phone: None,
                            email: None,
                            notes: None,
                            pending_shares: None,
                        };
                        if let Err(e) = directory.with(|d| d.add_contact(record)) {
                            error_msg.set(Some(e.to_string()));
                        }
                        connect_and_record(
                            sync_handle
                                .with(|s| s.clone())
                                .expect("sync handle missing after the prompt"),
                            card,
                            directory.clone(),
                            connected_peers,
                            connect_input,
                            vault_session.clone(),
                            keyhive.clone(),
                            error_msg,
                            redial_unreachable,
                        )
                        .await;
                    });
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
        // Peers whose stored number could not be dialed this boot (ticket
        // 003 item C): they may have rotated — exchange tickets with them
        // again, or wait for their first dial to teach the new number.
        .child(when(
            move || !redial_unreachable.get().is_empty(),
            move || {
                view()
                    .gap_1()
                    .child(
                        text(
                            "Not reachable (they may have a new address — exchange tickets again):",
                        )
                        .text_size(px(14.0))
                        .text_color(move || theme().muted_foreground),
                    )
                    .children(redial_unreachable.get().iter().map(|id| {
                        text(format!("* {}…", &id[..12.min(id.len())])).text_size(px(13.0))
                    }))
            },
        ))
}

/// Dial a peer from their verified ticket and bookkeep: push the peer id,
/// re-aim the stored ticket onto their current address (the exchange reply,
/// ticket 003 item C), surface the reachability state, and re-seal the
/// vault (the contacts exchange may have rotated our prekey). One source
/// of truth for the paste flow, the boot redial, and the contact page's
/// [Redial]; `clear_input_on_ok` is the paste flow's input.
pub(crate) fn spawn_dial_and_bookkeep(
    sh: SyncHandle,
    card: ConnectionCard,
    directory: Stored<DirectoryBinding>,
    connected_peers: Signal<Vec<String>>,
    vault_session: Stored<Option<UnlockedVault>>,
    keyhive: Stored<Option<KeyhiveHandle>>,
    error_msg: Signal<Option<String>>,
    redial_unreachable: Signal<Vec<String>>,
    clear_input_on_ok: Option<Signal<String>>,
) -> Spawned<()> {
    spawn_detached(async move {
        match sh.connect_from_card(&card).await {
            Ok((peer, peer_line)) => {
                connected_peers.update(|p| p.push(peer.to_string()));
                if let Some(line) = peer_line {
                    let mut refresh = ContactRecord::empty(line.keyhive_id.clone());
                    refresh.ticket = Some(line.to_string());
                    if let Err(e) = directory.with(|d| d.add_contact(refresh)) {
                        error_msg.set(Some(e.to_string()));
                    }
                }
                if let Some(input) = clear_input_on_ok {
                    input.set(String::new());
                }
                let reached = card.keyhive_id.clone();
                redial_unreachable.update(|l| {
                    l.retain(|id| id != &reached);
                });
                crate::spawn_vault_snapshot(vault_session, keyhive);
            }
            Err(e) => {
                tracing::error!(?e, "connect: dial failed");
                error_msg.set(Some(e.to_string()));
                let failed = card.keyhive_id.clone();
                redial_unreachable.update(|l| {
                    if !l.contains(&failed) {
                        l.push(failed);
                    }
                });
            }
        }
    })
}

/// The connect flow's wrapper: [`spawn_dial_and_bookkeep`], plus clearing
/// the paste input on success.
fn connect_and_record(
    sh: SyncHandle,
    card: ConnectionCard,
    directory: Stored<DirectoryBinding>,
    connected_peers: Signal<Vec<String>>,
    connect_input: Signal<String>,
    vault_session: Stored<Option<UnlockedVault>>,
    keyhive: Stored<Option<KeyhiveHandle>>,
    error_msg: Signal<Option<String>>,
    redial_unreachable: Signal<Vec<String>>,
) -> Spawned<()> {
    spawn_dial_and_bookkeep(
        sh,
        card,
        directory,
        connected_peers,
        vault_session,
        keyhive,
        error_msg,
        redial_unreachable,
        Some(connect_input),
    )
}

/// A typed document editor: fields bound to a struct via DocView<DocData>.

/// A typed document editor: fields bound to a struct via DocView<DocData>.
///
/// This is the NSH equivalent of plugin-form's HydrateAs/ReconcileAs:
/// - `value(move || data.get().title)` is the hydrate direction (doc → UI)
/// - `on_change(move |v| view.update(|d| d.title = ...))` is the reconcile direction (UI → doc)
/// - Each keystroke reconciles the whole struct; automerge no-ops unchanged
///   scalars, so unchanged fields cost nothing.
/// The closure factory for the editor's Share action: resolve the open
/// doc's hex, then hydrate + open the share view.
fn open_share_handler(
    directory: Stored<DirectoryBinding>,
    keyhive: Stored<Option<KeyhiveHandle>>,
    doc_anchors: Signal<Vec<String>>,
    idx: usize,
    share_rows: Signal<Vec<ShareRow>>,
    share_open: Signal<bool>,
) -> impl Fn() + Clone + 'static {
    move || {
        if share_open.get() {
            return;
        }
        let Some(anchor) = doc_anchors.get().get(idx).cloned() else {
            return;
        };
        let Ok(parsed) = onomancy::parse_anchor(&anchor) else {
            return;
        };
        let doc_hex = hex::encode(parsed.verifying_key().to_bytes());
        open_share_view(directory, keyhive, doc_hex, share_rows, share_open);
    }
}

/// The open-document editor screen: title + body fields (gated on Edit),
/// the legacy member picker, and the Admin-gated Share action.
fn typed_editor_view(
    doc_view: DocView<DocData>,
    doc_anchors: Signal<Vec<String>>,
    idx: usize,
    open_doc: Signal<Option<usize>>,
    keyhive: Stored<Option<KeyhiveHandle>>,
    member_input: Signal<String>,
    power_level: Signal<String>,
    can_edit: Signal<bool>,
    is_admin: Signal<bool>,
    vault_session: Stored<Option<UnlockedVault>>,
    error_msg: Signal<Option<String>>,
    on_share: impl Fn() + Clone + 'static,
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
        // Header with Back button, Share action, and anchor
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
                .child(when(
                    move || is_admin.get(),
                    move || {
                        let on_share = on_share.clone();
                        action_button(
                            "Share",
                            move || theme().secondary,
                            move || theme().secondary_foreground,
                            on_share,
                        )
                    },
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

#[cfg(test)]
mod theme_tests {
    use nsh_base::Theme;

    /// The app's `nsh.json` carries a whole theme file: it parses cleanly
    /// and resolves every token this UI reads (both appearances included),
    /// so a token typo fails the tests, not the first GUI run.
    #[test]
    fn the_nsh_json_theme_is_whole() {
        let nsh_json = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/nsh.json"))
            .expect("read nsh.json");
        let value: serde_json::Value = serde_json::from_str(&nsh_json).expect("nsh.json is JSON");
        let theme_file = serde_json::to_string(value.get("theme").expect("the theme key"))
            .expect("serialize the theme");
        let (theme, ignored) =
            Theme::from_json_lenient(&theme_file).expect("the theme file parses");
        assert!(ignored.is_empty(), "the theme left out: {ignored:?}");
        for name in [
            "primary-hover",
            "primary-active",
            "faint",
            "up",
            "down",
            "sidebar",
            "sidebar-primary",
            "sidebar-accent",
            "sidebar-ring",
        ] {
            assert!(theme.color(name).is_some(), "the theme lacks {name}");
        }
        assert!((theme.radius.0 - 6.0).abs() < 0.01);
        // The app roles carry light and dark values both: `theme.color`
        // resolves an appearance-adaptive pair for each.
        for name in ["up", "down", "faint"] {
            let color = theme
                .color(name)
                .unwrap_or_else(|| panic!("the theme lacks {name}"));
            assert!(!(color.light == color.dark), "{name} is not adaptive");
        }
    }
}
