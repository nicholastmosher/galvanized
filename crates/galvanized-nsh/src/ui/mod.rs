//! The app's screens (vault, dashboard, contacts, documents, shares,
//! connections, the document editor), composed on the vocabulary in
//! [`controls`] and [`parts`]. The design-system layer is the one every
//! screen shares; a screen's job is state and flows, not styling vocabulary.

mod block_editor;
mod controls;
mod notices;
mod parts;
mod shell;
mod state;

pub(crate) use self::{
    block_editor::{blocks_to_doc, build_session, doc_to_blocks},
    controls::Button,
    notices::notices_layer,
    parts::{
        Section, avatar, avatar_hue, avatar_initial, badge, badge_doc, field_input as input_field,
        hex_text, power_label, status_dot, truncate_hex,
    },
    shell::Tab,
    state::{AppUi, app_ui},
};

use std::time::Duration;

use std::collections::VecDeque;

use crate::{
    Block, DocData,
    conn_telemetry::{ContactTelemetry, TelemetrySnapshot},
    directory::{self, ContactRecord, DirectoryBinding, DirectoryStore},
    doc_binding::{DocHandle, DocView},
    keyhive::KeyhiveHandle,
    onomancy::{self, NameStoreBinding},
    spawn_detached,
    sync::{ConnectionCard, SyncHandle},
};
use galvanized_domain::reachability::{forget, mark_reached, mark_unreachable};
use galvanized_store::StoreBundle;
use galvanized_vault::{UnlockedVault, Vault as IdentityVault};
use iroh::SecretKey;
use nsh_base::{
    ToggleGroupElement, alert_dialog, checkbox as todo_checkbox, radio as vault_radio,
    radio_group as vault_group, switch as lan_switch, theme, toggle_group,
};
use nsh_core::{element::input, geometry::Axis, prelude::*};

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

/// The vault screen (ticket 008): create a vault (mints the identity) on
/// first run, or unlock an existing one. Owns the boot logic directly (the
/// state is passed as signals/storeds — no handler plumbing). Passwords
/// are masked.
#[allow(clippy::too_many_arguments)]
pub fn vault_screen_view() -> View {
    let AppUi {
        vault_phase: phase,
        password,
        password2,
        creating,
        vault_error,
        vault_db,
        stores,
        vault_id,
        vault_ids,
        vault_session,
        keyhive,
        identity,
        sync_handle,
        doc_handles,
        doc_anchors,
        namestore,
        directory,
        peer_tx,
        disconn_tx,
        invite_tx,
        peer_ticket_tx,
        redial_unreachable,
        connected_peers,
        telemetry,
        lan_discovery,
        lan_peers,
        discovery,
        ..
    } = app_ui();
    view()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_4()
        .child(
            // The lock screen's brand block: accent dot, name, caption.
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    view()
                        .w(px(10.0))
                        .h(px(10.0))
                        .rounded_full()
                        .bg(move || theme().primary),
                )
                .child(
                    text("Galvanized")
                        .text_size(px(24.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme().foreground),
                ),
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
                let vault_ids_create = vault_ids.clone();
                let phase_back = phase.clone();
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
                    // The create card: one surface, stretch fields, the
                    // caption on the muted tier.
                    view()
                        .min_w(px(360.0))
                        .max_w(px(420.0))
                        .w_full()
                        .items_stretch()
                        .gap_3()
                        .p_4()
                        .rounded_lg()
                        .border_1()
                        .border_color(move || theme().border)
                        .bg(move || theme().card)
                        .child(
                            text("Create your vault. This password protects your identity and content keys.")
                                .text_size(px(14.0))
                                .text_color(move || theme().muted_foreground),
                        )
                        .child(
                            input_field(password)
                                .masked(true)
                                .auto_fill(nsh_core::AutoFill::NewPassword)
                                .placeholder("Password\u{2026}"),
                        )
                        .child(
                            input_field(password2)
                                .masked(true)
                                .auto_fill(nsh_core::AutoFill::NewPassword)
                                .placeholder("Confirm password\u{2026}"),
                        )
                        .child(Button::primary(
                            move || {
                                if creating.get() {
                                    "Creating\u{2026}"
                                } else {
                                    "Create Vault"
                                }
                            },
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
                                                libp2p_secret: None,
                                                libp2p_next: None,
                                                lan_discovery: false,
                                                discovery: false,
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
                                                        peer_ticket_tx.clone(),
                                                        redial_unreachable.clone(),
                                                        connected_peers.clone(),
                                                        telemetry.clone(),
                                                        lan_discovery,
                                                        discovery,
                                                        lan_peers,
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
                        .child(when(
                            move || !vault_ids_create.get().is_empty(),
                            move || {
                                Button::secondary("← Back to vault list", {
                                    let phase = phase_back.clone();
                                    move || phase.set(crate::VaultPhase::Unlock)
                                })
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
                let vault_id = vault_id.clone();
                // The picker's choice mirrors the boot's vault_id; a read
                // through the Stored is untracked, so the picker keeps its
                // own tracked copy to highlight it.
                let chosen = signal(vault_id.with(|v| v.clone()).unwrap_or_default());
                // The unlock card: the picker, then the password form.
                view()
                    .min_w(px(360.0))
                    .max_w(px(420.0))
                    .w_full()
                    .items_stretch()
                    .gap_3()
                    .p_4()
                    .rounded_lg()
                    .border_1()
                    .border_color(move || theme().border)
                    .bg(move || theme().card)
                    // ── The vault picker: one [`nsh_base::Radio`] row per
                    // vault row on disk (pick exactly one; the group's
                    // arrow keys move between them), badge with its id
                    // prefix (multi-vault). ──
                    .child(when(
                        move || !vault_ids.get().is_empty(),
                        move || {
                            vault_group()
                                .axis(Some(Axis::Vertical))
                                .accessibility_label("Vaults")
                                .flex_col()
                                .gap_1()
                                .min_w(px(360.0))
                                .children(vault_ids.get().into_iter().map(|id| {
                                    let id_for_change = id.clone();
                                    let id_for_read = id.clone();
                                    let id_for_state = id.clone();
                                    let label = truncate_hex(&id_for_read, 16);
                                    let is_chosen =
                                        move || chosen.get().as_str() == id_for_state.as_str();
                                    let is_chosen_border = is_chosen.clone();
                                    let is_chosen_bg = is_chosen.clone();
                                    vault_radio()
                                        .checked(is_chosen.clone())
                                        .on_change(move |_: &bool| {
                                            vault_id.with(|v| *v = Some(id_for_change.clone()));
                                            chosen.set(id_for_change.clone());
                                        })
                                        .w_full()
                                        .flex_row()
                                        .items_center()
                                        .gap_2()
                                        .px_3()
                                        .py_2()
                                        .rounded_md()
                                        .border_1()
                                        .border_color(move || {
                                            if is_chosen_border() {
                                                theme().primary
                                            } else {
                                                theme().border
                                            }
                                        })
                                        .bg(move || {
                                            if is_chosen_bg() {
                                                theme().card
                                            } else {
                                                theme().background
                                            }
                                        })
                                        .child(badge(truncate_hex(&id_for_read, 8)))
                                        .child(
                                            text(label)
                                                .text_size(px(14.0))
                                                .tabular_nums()
                                                .text_color(move || theme().foreground),
                                        )
                                }))
                        },
                    ))
                    .child(text("Unlock the selected vault.")
                            .text_size(px(14.0))
                            .text_color(move || theme().muted_foreground),
                    )
                    .child(
                        input_field(password)
                            .masked(true)
                            .auto_fill(nsh_core::AutoFill::Password)
                            .placeholder("Password\u{2026}"),
                    )
                    .child(Button::primary(
                        move || {
                            if creating.get() {
                                "Unlocking\u{2026}"
                            } else {
                                "Unlock"
                            }
                        },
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
                                                peer_ticket_tx.clone(),
                                                redial_unreachable.clone(),
                                                connected_peers.clone(),
                                                telemetry,
                                                lan_discovery,
                                                discovery,
                                                lan_peers,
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
                    .child(Button::secondary("New Vault", {
                        let phase = phase.clone();
                        move || phase.set(crate::VaultPhase::Create)
                    }))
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

/// The dashboard: the shell laid out for the window width (the tab strip
/// on phones, the sidebar workspace at desktop widths, scroll only on the
/// region that overflows) over the active tab's content, which enters with
/// the motion pass's staggered-by-mount entrance. The tabs' state is the
/// shell's ([`Tab`]) — errors surface in the app's notice layer (the error
/// norms), not in a tab's column.
pub fn dashboard_view() -> View {
    let active_tab = app_ui().active_tab;
    // Tab state lives in the shell's signal, so switching back carries
    // values; each tab enters with the motion pass's entrance while it
    // mounts.
    let content = view().child(
        when(
            move || active_tab.get() == Tab::Contacts,
            move || shell::entered(contacts_tab()).into_element(),
        )
        .otherwise(move || {
            when(
                move || active_tab.get() == Tab::Documents,
                move || shell::entered(documents_tab()).into_element(),
            )
            .otherwise(move || shell::entered(settings_tab()).into_element())
        }),
    );
    shell::dashboard_shell(content)
}

/// The Contacts tab (ticket 001 decision 2): one panel with your identity
/// and the ticket exchange side by side (stacked on phones), and the
/// synced directory's address book as the page's main list underneath
/// (with the shared-documents probe for the open contact page).
fn contacts_tab() -> View {
    let AppUi {
        identity,
        sync_handle,
        connection_card,
        error_msg,
        ..
    } = app_ui();
    // The identity half: the id prefix as a click-to-copy badge beside the
    // header; Copy Ticket spans the full width (no reveal step; the ticket
    // reads the sync handle's live one).
    let copy_ticket = Button::secondary("Copy Ticket", {
        let sync_handle = sync_handle.clone();
        let connection_card = connection_card.clone();
        let error_msg = error_msg.clone();
        move || {
            let Some(sh) = sync_handle.with(|s| s.clone()) else {
                error_msg.set(Some(
                    "the ticket is ready once the app finishes opening".to_string(),
                ));
                return;
            };
            let ticket = sh.connection_card().to_string();
            connection_card.set(ticket.clone());
            set_clipboard(ticket);
        }
    });
    let identity_panel = view()
        .flex_col()
        .gap_2()
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    text("Your identity (Ed25519 verifying key):")
                        .text_size(px(14.0))
                        .text_color(move || theme().muted_foreground),
                )
                .child(hex_text(identity.get(), 8)),
        )
        .child(copy_ticket);
    let phone_identity = identity_panel.clone();
    view()
        .gap_4()
        // ── One panel: Identity and Connections side by side ──
        .child(
            Section::new("Identity & Connections").child(
                when(shell::desktop, move || {
                    view()
                        .flex_row()
                        .gap_6()
                        .child(
                            view()
                                .flex_1()
                                .flex_col()
                                .gap_2()
                                .child(identity_panel.clone()),
                        )
                        .child(view().flex_1().flex_col().gap_2().child(connections_view()))
                })
                .otherwise(move || {
                    view()
                        .flex_col()
                        .gap_4()
                        .child(phone_identity.clone())
                        .child(connections_view())
                }),
            ),
        )
        // ── Address Book (the synced directory doc, Q5-a; the probe effect
        // lives in the view) — the page's main list, with the quick-add
        // affordance in its header ──
        .child({
            let add_open = app_ui().add_open;
            Section::new("Address Book")
                .with_action(Button::secondary("+ Add", move || add_open.set(true)))
                .child(address_book_view())
        })
}

/// The Documents tab (ticket 001 decision 2): the document list and the
/// namestore's petname pins; while a document is open its editor replaces
/// the tab's content (the `open_doc` pattern) and ← Back returns to
/// the list.
fn documents_tab() -> impl IntoElement {
    let AppUi {
        doc_handles,
        sync_handle,
        open_doc,
        vault_session,
        error_msg,
        namestore,
        member_input,
        power_level,
        can_edit,
        is_admin,
        directory,
        contact_records,
        share_open,
        share_rows,
        saving,
        keyhive,
        doc_anchors,
        ..
    } = app_ui();
    // ── Share view (when open, replaces even the editor) ──
    when(
        move || share_open.get() && open_doc.get().is_some(),
        move || share_view(open_doc.get_untracked().unwrap_or(0)).into_element(),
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
                        idx,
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
        .otherwise(move || documents_view())
    })
}

/// The Settings tab (ticket 003 D3/D5): your connection address — the
/// endpoint id, treated like a phone number — and its explicit rotation
/// control. Everything here is yours alone.
fn settings_tab() -> View {
    view()
        .child(Section::new("Connection Address").child(endpoint_settings_view()))
        .child(Section::new("LAN Discovery").child(lan_discovery_settings_view()))
        .child(Section::new("Discovery").child(discovery_settings_view()))
}

/// The peer-to-peer discovery opt-in (ticket 002/013, 2026-12-14): off by
/// default — the discovery topic is not even subscribed until the user
/// opts in. When on, the sweep announces this identity's reachability
/// (sealed, per adapter) for contacts that are not currently connected,
/// and learns their fresh lines back through the same channel the
/// contacts exchange uses.
fn discovery_settings_view() -> View {
    let AppUi {
        vault_session,
        keyhive,
        error_msg,
        discovery,
        ..
    } = app_ui();
    let toggle_discovery = {
        move || {
            let on = !discovery.get();
            let Some(session) = vault_session.with(|v| v.clone()) else {
                error_msg.set(Some("the vault session is not open".to_string()));
                return;
            };
            // The effect half (join/publish/leave) runs in the sweep loop,
            // which reads the flag each tick; here only the record + the
            // durable reseal happen.
            spawn_detached(async move {
                let mut session = session;
                session.record_discovery(on);
                vault_session.with(|v| *v = Some(session));
                discovery.set(on);
                crate::spawn_vault_snapshot(vault_session, keyhive);
            });
        }
    };
    view()
        .gap_1()
        .child(text(
            // Same norms as LAN discovery: what this on-state does, plainly.
            "Announce this identity's reachability to your contacts (sealed, peer-to-peer) and learn theirs back — automatically, for contacts that are not currently reachable. Off by default.",
        ))
        .child(
            view().flex_row().items_center().gap_2().child(
                lan_switch()
                    .checked(move || discovery.get())
                    .on_change(move |_: &bool| toggle_discovery())
                    .track_class("flex w-[36px] h-[20px] rounded-full p-[2px] transition-colors")
                    .thumb_class("h-4 w-4 rounded-full transition-transform checked:translate-x-4")
                    .track_style(|s| {
                        s.bg(move || {
                            if discovery.get() {
                                theme().primary
                            } else {
                                theme().muted
                            }
                        })
                    })
                    .thumb_style(|s| s.bg(move || theme().primary_foreground))
                    .child(text("Discovery").text_size(px(14.0))),
            ),
        )
}

/// The LAN discovery opt-in (ticket 003/013, ruled 2026-12-13): off by
/// default — nothing about this device is broadcast until the user turns
/// discovery on. When on, the mDNS-discovered peers on this network are
/// listed with a Connect action that dials into the usual consent flow.
fn lan_discovery_settings_view() -> View {
    let AppUi {
        sync_handle,
        vault_session,
        keyhive,
        error_msg,
        directory,
        connected_peers,
        lan_discovery,
        lan_peers,
        lan_status,
        ..
    } = app_ui();
    let toggle_lan = {
        move || {
            let on = !lan_discovery.get();
            let Some(session) = vault_session.with(|v| v.clone()) else {
                error_msg.set(Some("the vault session is not open".to_string()));
                return;
            };
            let Some(sh) = sync_handle.with(|s| s.clone()) else {
                error_msg.set(Some(
                    "connecting is ready once the app finishes opening".to_string(),
                ));
                return;
            };
            // OFF the render thread: attach/detach the mDNS swarm below
            // binds sockets and assumes a tokio context — inline here it
            // froze the app (the render thread never runs a runtime).
            spawn_detached(async move {
                let note = match sh.set_lan_discovery(on) {
                    crate::sync::LanDiscoveryChange::AttachedNow => Some(
                        "LAN discovery is on: this device is now visible to peers on this network.".to_string(),
                    ),
                    crate::sync::LanDiscoveryChange::StopsNextLaunch => Some(
                        "LAN discovery queued off: the advertisement stops the next time you open Galvanized.".to_string(),
                    ),
                    crate::sync::LanDiscoveryChange::AttachFailed => {
                        error_msg.set(Some(
                            "could not start LAN discovery: this network may not allow it".to_string(),
                        ));
                        None
                    }
                    crate::sync::LanDiscoveryChange::Noop => None,
                };
                let mut session = session;
                session.record_lan_discovery(on);
                vault_session.with(|v| *v = Some(session));
                lan_discovery.set(on);
                if let Some(note) = note {
                    lan_status.set(Some(note));
                }
                crate::spawn_vault_snapshot(vault_session, keyhive);
            });
        }
    };
    view()
        .gap_1()
        .child(text(
            "Find peers on the same network without exchanging tickets. Off by default.",
        ))
        // The setting as a base switch (a control that takes effect at
        // once); its look is the app's track/thumb tokens.
        .child(
            view().flex_row().items_center().gap_2().child(
                lan_switch()
                    .checked(move || lan_discovery.get())
                    .on_change(move |_: &bool| toggle_lan())
                    .track_class("flex w-[36px] h-[20px] rounded-full p-[2px] transition-colors")
                    .thumb_class("h-4 w-4 rounded-full transition-transform checked:translate-x-4")
                    .track_style(|s| {
                        s.bg(move || {
                            if lan_discovery.get() {
                                theme().primary
                            } else {
                                theme().muted
                            }
                        })
                    })
                    .thumb_style(|s| s.bg(move || theme().primary_foreground))
                    .child(text("LAN discovery").text_size(px(14.0))),
            ),
        )
        .child(when(
            move || lan_status.get().is_some(),
            move || {
                text(move || lan_status.get().unwrap_or_default())
                    .text_size(px(12.0))
                    .text_color(move || theme().muted_foreground)
                    .into_element()
            },
        ))
        .child(when(
            move || lan_discovery.get(),
            move || {
                // Rows go through `each`, not a snapshot list: a `when` body
                // runs once (reactivity — what runs, and when), so the
                // discovered-peers list must be a reactive region or it
                // only refreshed on a view swap.
                view()
                    .gap_1()
                    .child(when(
                        move || lan_peers.get().is_empty(),
                        move || {
                            text("No peers discovered on this network yet")
                                .text_size(px(13.0))
                                .text_color(move || theme().muted_foreground)
                        },
                    ))
                    .child(each(move || lan_peers.get(), |id| id.clone(), {
                        let sync_handle = sync_handle;
                        let directory = directory;
                        let connected_peers = connected_peers;
                        let vault_session = vault_session;
                        let keyhive = keyhive;
                        let error_msg = error_msg;
                        move |item: ReadSignal<String>, _index: ReadSignal<usize>| {
                            let sync_handle = sync_handle;
                            let directory = directory;
                            let connected_peers = connected_peers;
                            let vault_session = vault_session;
                            let keyhive = keyhive;
                            let error_msg = error_msg;
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(
                                    text(move || {
                                        let id = item.get();
                                        format!("…{}", &id[id.len().saturating_sub(12)..])
                                    })
                                    .text_size(px(13.0)),
                                )
                                .child(Button::secondary("Connect", move || {
                                    let Some(sh) = sync_handle.with(|s| s.clone()) else {
                                        error_msg.set(Some(
                                            "connecting is ready once the app finishes opening"
                                                .to_string(),
                                        ));
                                        return;
                                    };
                                    dial_lan_peer(
                                        sh,
                                        item.get(),
                                        directory,
                                        connected_peers,
                                        vault_session,
                                        keyhive,
                                        error_msg,
                                    );
                                }))
                        }
                    }))
            },
        ))
}

/// Your connection address and its rotation (ticket 003 item C): the
/// endpoint id is like a phone number — stable across restarts until the
/// user gets a new one. Rotation queues into the vault and applies next
/// boot; contacts learn it from the first dial (contacts exchange), or
/// from a fresh ticket sent out-of-band.
fn endpoint_settings_view() -> View {
    let AppUi {
        sync_handle,
        vault_session,
        keyhive,
        error_msg,
        rotate_status,
        ..
    } = app_ui();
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
                .child(Button::secondary(
                    "Get a New Address",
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
        }
    ))
}

/// The address book (ticket 001 decision 2 / 002): the synced directory's
/// roster — pressable avatar rows (identity-hue initial disc, status dot,
/// petname → display name → short key) with a search filter and the
/// quick-add panel. Connected peers sort first, then alphabetically.
/// Press opens the per-contact page (the `open_doc` pattern), which
/// replaces the roster until ← Back. Reads go through the hoisted
/// `records` signal — see the comment in [`address_book_view`].
fn address_book_view() -> View {
    let AppUi {
        contact_records: records,
        connected_peers,
        open_contact,
        shared_docs,
        doc_anchors,
        keyhive,
        add_open,
        ..
    } = app_ui();
    // Shared documents (002 mechanics 9): probe the opened contact's access
    // to every doc; only written while the same contact stays open, cleared
    // when none is open.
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
    // Read state through the hoisted `records` signal DIRECTLY — a read
    // through the `directory` Stored is untracked (nsh-core: Stored reads
    // subscribe nothing), so neither a `when` flip nor a `dynamic` region
    // below would ever re-run on boot's rehydrate. `Signal::set` from the
    // directory binding's rehydrate notifies these tracked reads.
    // One dynamic region re-running whenever any read changes: the rows
    // re-make on a hydrate, a ticket re-aim, a connect, or a disconnect.
    // The quick-add panel and the search field stay OUTSIDE the dynamic
    // region: re-creating a text input per keystroke (their signals are
    // read by the rows' filter) would jump the caret — only the roster
    // rebuilds under typing.
    let open_contact_for_search = open_contact.clone();
    view()
        .gap_2()
        .child(when(add_open, quick_add_panel))
        .child(when(
            move || open_contact_for_search.get().is_none(),
            roster_search_field,
        ))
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
                        .child(Button::secondary("← Back", move || {
                            open_contact.set(None)
                        }))
                        .child(
                            text("This contact is no longer in the directory.")
                                .text_size(px(13.0))
                                .text_color(move || theme().muted_foreground),
                        )
                        .into_element();
                };
                contact_page(record).into_element()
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
/// The live readout rows themselves (only rendered while a connection is
/// tracked for this contact): the summary lines and the sparkline.
fn contact_telemetry_rows(telemetry: Signal<TelemetrySnapshot>, identity_hex: &str) -> View {
    view().gap_1().children(
        telemetry
            .get()
            .contacts
            .get(identity_hex)
            .into_iter()
            .flat_map(telemetry_summary_rows),
    )
}

/// A contact's per-ALPN readout as rows: one summary line (rate + totals)
/// and the latency line (direct vs relay split) per ALPN, then the
/// sparkline fed from the 60-sample ring. The protocol-internal fragments
/// (bandwidth estimate, cwnd, MTU, lost) live in [`telemetry_debug_rows`].
fn telemetry_summary_rows(tele: &ContactTelemetry) -> Vec<Text> {
    let mut rows = Vec::new();
    for (alpn, row) in &tele.by_alpn {
        let line = format!(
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
        rows.push(
            text(line)
                .text_size(px(13.0))
                .text_color(move || theme().foreground),
        );
        // Latency line: direct vs relay shown separately (the same wire
        // estimate, split by path kind).
        if let Some(latencies) = latency_line(row) {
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

/// The protocol-internal fragments (bandwidth estimate, congestion window,
/// MTU, lost bytes) as their own line per ALPN: collapsed under Details on
/// the contact page instead of parked next to every summary line.
fn telemetry_debug_rows(tele: &ContactTelemetry) -> Vec<Text> {
    tele.by_alpn
        .iter()
        .filter_map(|(alpn, row)| {
            let mut parts = Vec::new();
            if let Some(bw) = row.bandwidth_estimate {
                parts.push(format!("est {bw}b/s"));
            }
            if let Some(cwnd) = row.cwnd {
                parts.push(format!("cwnd {}", fmt_bytes(cwnd)));
            }
            if let Some(mtu) = row.current_mtu {
                parts.push(format!("mtu {mtu}"));
            }
            if row.lost_bytes > 0 {
                parts.push(format!("lost {}", row.lost_bytes));
            }
            (!parts.is_empty()).then(|| {
                text(format!("{}: {}", alpn_label(alpn), parts.join(" · ")))
                    .text_size(px(12.0))
                    .text_color(move || theme().muted_foreground)
            })
        })
        .collect()
}

/// A contact's debug fragments as rows for the Details disclosure (empty
/// when no connection is tracked or no ALPN reports internals).
fn contact_telemetry_debug(telemetry: Signal<TelemetrySnapshot>, identity_hex: &str) -> Vec<Text> {
    telemetry
        .get()
        .contacts
        .get(identity_hex)
        .into_iter()
        .flat_map(telemetry_debug_rows)
        .collect()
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
/// The per-contact page (ticket 002's ruled shape, reimagined
/// 2026-12-13): a header block — avatar, display name, live state dot,
/// press-to-copy identity chip — over task sections: Connection (their
/// ticket [Copy], [Redial], the wire readout with its protocol internals
/// under Details), Details (the petname and the private, never-synced
/// phone/email/notes fields, each writing through to the directory doc as
/// you type), the read-only Shared documents probe, and a Danger zone for
/// Remove Contact (confirm → revoke-all → unregister → unpin).
///
/// The page reads the record snapshot untracked: it re-runs only when the
/// contact opens/closes, so the metadata inputs survive external record
/// writes (each keystroke writes the directory, so a tracked record read
/// would rebuild the input out from under every keystroke). The live
/// pieces — connection state, shared documents — are reactive closures
/// inside.
///
/// The wire readout reads the hoisted `telemetry` signal (per
/// KNOWN_TRAPS: a read through the `Stored` sync handle is untracked, so
/// the rows cannot live on the handle).
fn contact_page(record: ContactRecord) -> View {
    let AppUi {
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
        ..
    } = app_ui();
    let identity_hex = record.identity_hex.clone();
    let hex_for_state = identity_hex.clone();
    let hex_for_fields = identity_hex.clone();
    let hex_for_remove_c = identity_hex.clone();
    let display_name = record
        .petname
        .clone()
        .or(record.display_name.clone())
        .unwrap_or_else(|| truncate_hex(&record.identity_hex, 12));
    let hex_for_state_label = hex_for_state.clone();
    let state = move || connected_peers_state(&connected_peers, &hex_for_state_label);

    let ticket = record
        .ticket
        .as_ref()
        .and_then(|t| ConnectionCard::from_str(t).ok());
    let petname_stored = record.petname.clone().filter(|p| !p.is_empty());

    // Metadata inputs: seeded from the record snapshot when the page opens.
    // Each on_change writes ONE field into the directory doc (upsert
    // semantics keep every other field); the local signal keeps the input
    // stable while typing.
    let petname_input = signal(record.petname.clone().unwrap_or_default());
    let phone_input = signal(record.phone.clone().unwrap_or_default());
    let email_input = signal(record.email.clone().unwrap_or_default());
    let notes_input = signal(record.notes.clone().unwrap_or_default());
    let details_open = signal(false);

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

    // ── Header: avatar + name + state dot + press-to-copy identity chip.
    // The dot's colors are theme facts (`up` while connected, `faint`
    // otherwise), read once into the closure.
    let connected_color = theme().color("up").unwrap_or_else(|| theme().primary);
    let idle_color = theme().color("faint").unwrap_or_else(|| theme().muted);
    let state_for_dot = state.clone();
    let header = view()
        .flex_row()
        .items_center()
        .gap_3()
        .child(avatar(
            avatar_initial(&display_name),
            avatar_hue(&record.identity_hex),
            40.0,
        ))
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .flex_col()
                .gap_1()
                .child(
                    text(display_name.clone())
                        .text_size(px(18.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme().foreground),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(status_dot(
                            move || {
                                if state_for_dot() == "Connected" {
                                    connected_color
                                } else {
                                    idle_color
                                }
                            },
                            9.0,
                        ))
                        .child(
                            text(state)
                                .text_size(px(13.0))
                                .text_color(move || theme().muted_foreground),
                        ),
                ),
        )
        .child(hex_text(record.identity_hex.clone(), 16));

    // ── Connection: their ticket, the wire readout, and Redial.
    let redial = {
        let directory = directory;
        let connected_peers = connected_peers;
        let vault_session = vault_session;
        let keyhive = keyhive;
        let error_msg = error_msg;
        let redial_unreachable = redial_unreachable;
        let sh = sync_handle.with(|s| s.clone());
        let card = ticket.clone();
        move || {
            let (Some(sh), Some(card)) = (sh.as_ref().cloned(), card.clone()) else {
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
    };
    let telemetry_summary = {
        let telemetry = telemetry;
        let cond_hex = hex_for_state.clone();
        let rows_hex = hex_for_state.clone();
        let debug_hex = hex_for_state.clone();
        let details_open = details_open;
        when(
            move || {
                telemetry
                    .get()
                    .contacts
                    .get(&cond_hex)
                    .is_some_and(|t| !t.by_alpn.is_empty())
            },
            move || {
                let telemetry = telemetry;
                let telemetry_for_debug = telemetry.clone();
                let details_open = details_open;
                let toggle_open = details_open.clone();
                view()
                    .gap_2()
                    .child(contact_telemetry_rows(telemetry, &rows_hex))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .px_1()
                            .py(px(2.0))
                            .rounded_sm()
                            .hover(|s| s.bg(move || theme().muted))
                            .on_press(move || toggle_open.set(!toggle_open.get_untracked()))
                            .child(
                                text("Details")
                                    .text_size(px(12.0))
                                    .text_color(move || theme().muted_foreground),
                            )
                            .child(
                                text(move || if details_open.get() { "▾" } else { "▸" })
                                    .text_size(px(12.0))
                                    .text_color(move || theme().muted_foreground),
                            ),
                    )
                    .child({
                        let debug_hex_call = debug_hex.clone();
                        when(
                            move || details_open.get(),
                            move || {
                                view().gap_1().px_1().children(contact_telemetry_debug(
                                    telemetry_for_debug,
                                    &debug_hex_call,
                                ))
                            },
                        )
                    })
            },
        )
        .otherwise(move || {
            text("No live connection — the wire readout fills in while they're connected.")
                .text_size(px(13.0))
                .text_color(move || theme().muted_foreground)
        })
    };
    let mut connection_section = Section::new("Connection");
    if ticket.is_some() {
        connection_section = connection_section.with_action(Button::primary("Redial", redial));
    }
    let connection_section = connection_section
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
        .child(match &ticket {
            Some(_) => view()
                .flex_row()
                .gap_2()
                .child(Button::secondary(
                    "Copy Their Ticket",
                    {
                        let raw = record.ticket.clone();
                        move || {
                            if let Some(raw) = raw.clone() {
                                set_clipboard(raw);
                            }
                        }
                    },
                ))
                .into_element(),
            None => text("No ticket stored yet — one travels on the first ticket\nexchange (either side of a paste or invite).")
                .text_size(px(13.0))
                .text_color(move || theme().muted_foreground)
                .into_element(),
        })
        .child(telemetry_summary);

    // ── Details: the petname field and the private metadata editor. Every
    // field writes through on change; Remove Petname also clears the local
    // input so the field tells the record's truth.
    let phone_row = view()
        .flex_row()
        .gap_3()
        .child(
            write_through_input(phone_input, {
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
            })
            .placeholder("Phone…")
            .flex_1(),
        )
        .child(
            write_through_input(email_input, {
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
            })
            .placeholder("Email…")
            .flex_1(),
        );
    let phone_email = {
        let hex_col = hex_for_fields.clone();
        when(shell::desktop, move || phone_row.clone()).otherwise(move || {
            view().gap_2().children(vec![
                write_through_input(phone_input, {
                    let directory = directory;
                    let identity_hex = hex_col.clone();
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
                })
                .placeholder("Phone…")
                .into_element(),
                write_through_input(email_input, {
                    let directory = directory;
                    let identity_hex = hex_col.clone();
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
                })
                .placeholder("Email…")
                .into_element(),
            ])
        })
    };
    let details_section = Section::new("Details")
        .child(
            text("Petname — the name you call them by (as you type, the doc is the store):")
                .text_size(px(13.0))
                .text_color(move || theme().muted_foreground),
        )
        .child(
            write_through_input(petname_input, {
                let directory = directory;
                let identity_hex = hex_for_fields.clone();
                let error_msg = error_msg;
                move |value| {
                    set_field(
                        &directory,
                        &identity_hex,
                        &error_msg,
                        set_petname,
                        value.to_owned(),
                    );
                }
            })
            .placeholder("e.g. alice…"),
        )
        .child({
            let hex_remove = hex_for_fields.clone();
            when(
                move || petname_stored.is_some(),
                move || {
                    let directory = directory;
                    let identity_hex = hex_remove.clone();
                    let error_msg = error_msg;
                    let petname_input = petname_input;
                    Button::secondary("Remove Petname", move || {
                        set_field(
                            &directory,
                            &identity_hex,
                            &error_msg,
                            set_petname,
                            String::new(),
                        );
                        petname_input.set(String::new());
                    })
                },
            )
        })
        .child(
            text("My notes (private — the directory doc's group is you alone):")
                .text_size(px(13.0))
                .text_color(move || theme().muted_foreground),
        )
        .child(phone_email)
        .child(
            write_through_input(notes_input, {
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
            })
            .placeholder("Notes…"),
        );

    // ── Shared documents (read-only; access probed per doc) ──
    let shared_section = Section::new("Shared documents")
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
                        .child(
                            text(label)
                                .text_size(px(13.0))
                                .text_color(move || theme().muted_foreground),
                        )
                })
                .collect::<Vec<_>>(),
        );

    // ── Danger zone: Remove Contact (destructive; confirm → revoke-all →
    // remove) ──
    let danger_section = Section::new("Danger zone").child(Button::danger(
        "Remove Contact",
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
                    redial_unreachable.update(|l| forget(l, &gone));
                    // A revocation mints membership ops: re-seal the
                    // vault archive (the ticket-008 snapshot hooks).
                    crate::spawn_vault_snapshot(vault_session, keyhive);
                    open_contact.set(None);
                });
            }
        },
    ));

    view()
        .gap_3()
        .child(Button::secondary("← Back", move || {
            open_contact.set(None)
        }))
        .child(header)
        .child(connection_section)
        .child(details_section)
        .child(shared_section)
        .child(danger_section)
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
    if let Err(e) = directory.with(|d| d.upsert_contact(&update)) {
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

/// The display label for a record: petname → display name → short key
/// (the ruled fallback order, shared by the roster and the page).
fn contact_label(record: &ContactRecord) -> String {
    record
        .petname
        .clone()
        .or(record.display_name.clone())
        .unwrap_or_else(|| truncate_hex(&record.identity_hex, 12))
}

/// The roster's search field (outside the dynamic region — see
/// [`address_book_view`] — so typing never rebuilds it under the caret).
fn roster_search_field() -> View {
    view().child(input_field(app_ui().roster_search).placeholder("Search contacts…"))
}

/// The quick-add panel: two fields (the peer's ticket, and the petname to
/// give their record) plus Add & Connect / Cancel. The Connect press runs
/// [`add_contact_flow`]; the panel closes and its fields clear only on a
/// successful dial, so a failed connection leaves the ticket in place for
/// a retry (its failure surfaces on the notice layer).
fn quick_add_panel() -> View {
    let AppUi {
        add_card_input,
        add_petname,
        add_open,
        ..
    } = app_ui();
    view()
        .gap_2()
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(move || theme().border)
        .bg(move || theme().muted)
        .child(
            text("Add a contact: paste their ticket, then connect. They confirm on their side before the pairing completes.")
                .text_size(px(13.0))
                .text_color(move || theme().muted_foreground),
        )
        .child(
            input_field(add_card_input)
                .placeholder("Their ticket (base32)…")
                .auto_focus(true)
                .on_submit(move |_text: &str| add_contact_flow()),
        )
        .child(input_field(add_petname).placeholder("What you call them (optional)…"))
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(Button::primary("Add & Connect", || add_contact_flow()))
                .child(
                    Button::secondary("Cancel", move || {
                        add_open.set(false);
                        add_card_input.set(String::new());
                        add_petname.set(String::new());
                    })
                    .flex_1(),
                ),
        )
}

/// The Address Book's quick-add flow: parse the panel's ticket, then add
/// and connect exactly like the paste flow — a known Contact reconnects
/// right away (the fresh ticket re-aims the redial); a first sighting
/// keeps the invite gate, per the ruling. The petname field rides the
/// record either way. Parse and readiness failures surface on the notice
/// layer; the panel stays open for the retry.
fn add_contact_flow() {
    let AppUi {
        sync_handle,
        directory,
        add_card_input,
        add_petname,
        add_open,
        connected_peers,
        vault_session,
        keyhive,
        error_msg,
        redial_unreachable,
        ..
    } = app_ui();
    let raw = add_card_input.get_untracked();
    if raw.trim().is_empty() {
        error_msg.set(Some("paste the contact's ticket to add them".to_string()));
        return;
    }
    let Ok(card) = ConnectionCard::from_str(&raw) else {
        error_msg.set(Some("could not parse the ticket".to_string()));
        return;
    };
    let petname = {
        let petname = add_petname.get_untracked();
        let petname = petname.trim().to_string();
        (!petname.is_empty()).then_some(petname)
    };
    let Some(sh) = sync_handle.with(|s| s.clone()) else {
        error_msg.set(Some(
            "connecting is ready once the app finishes opening".to_string(),
        ));
        return;
    };
    let known = directory.with(|d| {
        d.contacts()
            .get()
            .iter()
            .any(|r| r.identity_hex == card.keyhive_id)
    });
    let add_and_connect = {
        let directory = directory;
        let add_card_input = add_card_input;
        let add_petname = add_petname;
        let add_open = add_open;
        let connected_peers = connected_peers;
        let vault_session = vault_session;
        let keyhive = keyhive;
        let error_msg = error_msg;
        let redial_unreachable = redial_unreachable;
        move |card: ConnectionCard| {
            spawn_detached(async move {
                connect_and_record(
                    sh,
                    card,
                    directory,
                    connected_peers,
                    add_card_input,
                    vault_session,
                    keyhive,
                    error_msg,
                    redial_unreachable,
                )
                .await;
                add_open.set(false);
                add_petname.set(String::new());
            });
        }
    };
    if known {
        // Already a Contact: connect right away; the record upsert (the
        // ticket + an optional new petname; the other fields keep).
        let mut record = ContactRecord::empty(card.keyhive_id.clone());
        record.ticket = Some(raw);
        record.petname = petname;
        if let Err(e) = directory.with(|d| d.upsert_contact(&record)) {
            error_msg.set(Some(e.to_string()));
        }
        add_and_connect(card);
        return;
    }
    // First sighting of this Keyhive identity: ask before adding, per the
    // ticket ruling.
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
        let mut record = ContactRecord::empty(card.keyhive_id.clone());
        record.ticket = Some(raw);
        record.petname = petname;
        if let Err(e) = directory.with(|d| d.upsert_contact(&record)) {
            error_msg.set(Some(e.to_string()));
        }
        add_and_connect(card);
    });
}

/// The contact roster: the empty state (with the quick-add affordance),
/// the no-match line under an active filter, or the pressable avatar rows.
/// Reads tracked by the caller's `dynamic` region: rows re-make on every
/// record, connection, or filter change. Connected peers sort first, then
/// alphabetically by the fallback label (ruled 2026-12-13); the row's dot
/// carries the state (`up` while connected, `down` while a stored number
/// failed this boot, nothing when idle).
fn roster_view(
    records: Signal<Vec<ContactRecord>>,
    connected_peers: Signal<Vec<String>>,
    open_contact: Signal<Option<String>>,
) -> View {
    let AppUi {
        roster_search,
        add_open,
        redial_unreachable,
        ..
    } = app_ui();
    let connected: std::collections::HashSet<String> = connected_peers.get().into_iter().collect();
    let unreachable: std::collections::HashSet<String> =
        redial_unreachable.get().into_iter().collect();
    let mut contacts = records.get();
    let query = roster_search.get();
    let query = query.trim().to_lowercase();
    if !query.is_empty() {
        contacts.retain(|record| {
            contact_label(record).to_lowercase().contains(&query)
                || record.identity_hex.contains(&query)
        });
    }
    if contacts.is_empty() {
        if query.is_empty() {
            return view()
                .gap_2()
                .child(
                    text("Your address book is empty.")
                        .text_size(px(14.0))
                        .text_color(move || theme().muted_foreground),
                )
                .child(
                    text("Add someone by pasting their ticket — they connect right after you both confirm.")
                        .text_size(px(13.0))
                        .text_color(move || theme().muted_foreground),
                )
                .child({
                    let add_open = add_open.clone();
                    Button::secondary("Add your first contact", move || {
                        add_open.set(true)
                    })
                });
        }
        return view().child(
            text(format!("No contacts match \"{query}\"."))
                .text_size(px(13.0))
                .text_color(move || theme().muted_foreground),
        );
    }
    let count = contacts.len();
    let connected_count = contacts
        .iter()
        .filter(|record| connected.contains(&record.identity_hex))
        .count();
    let mut contacts = contacts;
    contacts.sort_by_key(|record| {
        (
            !connected.contains(&record.identity_hex),
            contact_label(record).to_lowercase(),
            record.identity_hex.clone(),
        )
    });
    view()
        .gap_1()
        .child(
            text(format!(
                "{count} contact{} · {connected_count} connected",
                if count == 1 { "" } else { "s" }
            ))
            .text_size(px(12.0))
            .tabular_nums()
            .text_color(move || theme().muted_foreground),
        )
        .children(contacts.into_iter().map(|record| {
            let identity_hex = record.identity_hex.clone();
            let open_contact = open_contact.clone();
            let connected = connected.contains(&identity_hex);
            let unreachable = unreachable.contains(&identity_hex);
            let initial = avatar_initial(&contact_label(&record));
            let hue = avatar_hue(&identity_hex);
            let id_for_press = identity_hex;
            view()
                .px_2()
                .py_1()
                .rounded(px(4.0))
                .flex_row()
                .gap_2()
                .items_center()
                .hover(|s| s.bg(move || theme().muted))
                .active(|s| s.bg(move || theme().accent))
                .on_press(move || open_contact.set(Some(id_for_press.clone())))
                .child(avatar(initial, hue, 28.0))
                .child(
                    text(contact_label(&record))
                        .text_size(px(14.0))
                        .text_color(move || theme().foreground),
                )
                .child(view().flex_1())
                .child(when(
                    move || connected || unreachable,
                    move || {
                        status_dot(
                            move || {
                                if connected {
                                    theme().color("up").unwrap_or_else(|| theme().primary)
                                } else {
                                    theme().color("down").unwrap_or_else(|| theme().muted)
                                }
                            },
                            9.0,
                        )
                    },
                ))
                .child(badge(truncate_hex(&record.identity_hex, 8)))
                .child(text("▸").text_color(move || theme().muted_foreground))
        }))
}

/// A contact's connection-state label (two states today: the dial-in-flight
/// state arrives with the status bridge rework).
#[allow(
    dead_code,
    reason = "kept for the contact page's status line until the status bridge rework"
)]
fn connected_peers_state(connected_peers: &Signal<Vec<String>>, identity_hex: &str) -> String {
    if connected_peers.get().iter().any(|p| p == identity_hex) {
        "Connected".to_string()
    } else {
        "Disconnected".to_string()
    }
}

/// A power level as a label (the shared-documents rows, ticket 002).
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
fn share_view(idx: usize) -> View {
    let AppUi {
        doc_anchors,
        share_rows,
        share_open,
        saving,
        contact_records,
        keyhive,
        directory,
        vault_session,
        error_msg,
        ..
    } = app_ui();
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
                .child(Button::secondary("Back", {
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
                            .description("You have picked access levels that are not applied yet.")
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
                }))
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
                .child(Button::primary(
                    move || {
                        if saving.get() { "Saving…" } else { "Save" }
                    },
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
        .child(access_picker(row_index, share_rows.clone()))
        .child(
            text(move || {
                pending_state_text(&contact_records, &anchor_str, &identity_hex, row_live)
            })
            .text_size(px(12.0))
            .text_color(move || theme().muted_foreground),
        )
}

/// The access picker for one row: the five positions (None / Relay / Read
/// / Edit / Admin) as a [`nsh_base::ToggleGroup`]. Pressing one picks its
/// level (the pressed states read the rows signal live, so a pick settles
/// without a re-render); the group's arrow keys move between the
/// positions.
fn access_picker(row_index: usize, share_rows: Signal<Vec<ShareRow>>) -> ToggleGroupElement {
    let options = [
        ("None", None),
        ("Relay", Some(keyline::power::Power::Relay)),
        ("Read", Some(keyline::power::Power::Read)),
        ("Edit", Some(keyline::power::Power::Edit)),
        ("Admin", Some(keyline::power::Power::Admin)),
    ];
    toggle_group()
        .axis(Some(Axis::Horizontal))
        .flex_row()
        .gap_1()
        .children(options.into_iter().map(move |(label, level)| {
            controls::access_pick(
                label,
                move || {
                    share_rows
                        .get()
                        .get(row_index)
                        .is_some_and(|row| row.chosen == level)
                },
                move |_: &bool| {
                    share_rows.update(|current| {
                        if let Some(row) = current.get_mut(row_index) {
                            row.chosen = level;
                        }
                    });
                },
            )
        }))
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

fn documents_view() -> impl IntoElement {
    let AppUi {
        keyhive,
        doc_anchors,
        doc_handles,
        sync_handle,
        open_doc,
        fetch_input,
        vault_session,
        error_msg,
        namestore,
        ..
    } = app_ui();
    Section::new("Documents")
        .with_action(Button::secondary("New Document", {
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
                            sedimentree_core::loose_commit::id::CommitId::new(*digest.as_bytes()),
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
                                        doc_anchors.update(|v| v.push(format!("automerge:{a}")));
                                        // Publish the empty-snapshot anchor
                                        // so peers can fetch before the
                                        // first edit, then track heads.
                                        // (doc_handle was built first above:
                                        // its save() seeded the keyhive doc.)
                                        let sh = sync_handle.with(|s| s.clone());
                                        if let Some(sh) = sh {
                                            let sed_id = crate::sync::hex_to_sed_id(&doc_id_hex);
                                            let doc = doc_handle.read(|am| am.clone());
                                            if let Err(e) =
                                                sh.publish_document(&doc, sed_id, &[]).await
                                            {
                                                tracing::warn!(?e, "failed to publish document");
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
        }))
        .child(
            when(
                move || !doc_anchors.get().is_empty(),
                move || {
                    let doc_anchors = doc_anchors;
                    let open_doc = open_doc;
                    view().gap_1().children({
                        doc_anchors
                            .get()
                            .iter()
                            .enumerate()
                            .map(|(i, a)| {
                                let a = a.to_string();
                                let a_for_label = a.clone();
                                let a_for_label_color = a.clone();
                                let a_for_copy = a.clone();
                                let a_for_badge = a.clone();
                                // Petnames from the synced namestore (Q5-a):
                                // a named document shows its first petname
                                // path as its label; the anchor rides as the
                                // row's id badge. The binding's signal is
                                // copied out of the Stored (untracked read) so
                                // the LABEL closure can track it — a pin now
                                // updates the label live.
                                let entries_signal = namestore.with(|ns| ns.entries());
                                let unnamed = a_for_badge;
                                let open_doc = open_doc;
                                view()
                                    .flex_1()
                                    .flex_row()
                                    .items_center()
                                    .min_h(px(30.0))
                                    // The split control: one row, two press
                                    // targets — the left opens the document, the
                                    // right (the id badge) copies it. No nested
                                    // presses: the halves are siblings.
                                    .child(
                                        view()
                                            .flex_1()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .hover(|s| s.bg(move || theme().muted))
                                            .active(|s| s.bg(move || theme().accent))
                                            .on_press(move || open_doc.set(Some(i)))
                                            .child(
                                                text(move || {
                                                    entries_signal
                                                        .get()
                                                        .into_iter()
                                                        .find(|entry| entry.target == a_for_label)
                                                        .map(|entry| entry.path)
                                                        .unwrap_or_else(|| {
                                                            "Untitled document".to_string()
                                                        })
                                                })
                                                .text_size(px(14.0))
                                                .text_color(move || {
                                                    if entries_signal.get().iter().any(|entry| {
                                                        entry.target == a_for_label_color
                                                    }) {
                                                        theme().foreground
                                                    } else {
                                                        theme().muted_foreground
                                                    }
                                                }),
                                            )
                                            .child(view().flex_1()),
                                    )
                                    .child(
                                        // The doc id badge: automerge-yellow, no
                                        // scheme prefix, press copies the full
                                        // anchor (with the scheme — paste-ready).
                                        badge_doc(
                                            truncate_hex(
                                                unnamed
                                                    .strip_prefix("automerge:")
                                                    .unwrap_or(&unnamed),
                                                12,
                                            ),
                                            move || {
                                                set_clipboard(a_for_copy.clone());
                                            },
                                        ),
                                    )
                            })
                            .collect::<Vec<_>>()
                    })
                },
            )
            .otherwise(move || {
                text("No documents yet — press New Document.")
                    .text_size(px(13.0))
                    .text_color(move || theme().muted_foreground)
            }),
        )
        // Fetch document from a remote peer
        .child(
            input_field(fetch_input).placeholder("Paste a doc anchor to fetch (automerge:...)..."),
        )
        .child(Button::secondary("Fetch Document", {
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
                                            "document not found on any connected peer".to_string(),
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
        }))
}

/// The paste-a-ticket flow (ticket 003): a known contact connects right
/// away (the fresh ticket re-aims the redial); a first sighting asks
/// before adding and connecting, per the ruling. Shared by the Connect
/// button and Enter in the paste field.
fn connect_ticket_flow() {
    let AppUi {
        sync_handle,
        directory,
        connect_input,
        connected_peers,
        vault_session,
        keyhive,
        error_msg,
        redial_unreachable,
        ..
    } = app_ui();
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
        if let Err(e) = directory.with(|d| d.upsert_contact(&record)) {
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
        if let Err(e) = directory.with(|d| d.upsert_contact(&record)) {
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

/// The Contacts tab's ticket exchange (ticket 003): share your ticket,
/// paste a peer's ticket to add and connect (consent alerts gate first
/// sightings and answering invites), and the connected/unreachable peer
/// lists. The connection address itself lives on the Settings tab.
fn connections_view() -> View {
    let AppUi {
        sync_handle,
        directory,
        connection_card,
        connect_input,
        connected_peers,
        vault_session,
        keyhive,
        error_msg,
        redial_unreachable,
        ..
    } = app_ui();
    view()
        .gap_2()
        // Exchange a ticket with a peer. A known contact connects
        // automatically (the fresh ticket re-aims the redial); a first
        // sighting asks before adding and connecting, per the ruling.
        // (Your own ticket copies from the Copy Ticket button above.)
        .child(
            input_field(connect_input)
                .placeholder("Paste a ticket...")
                .on_submit(move |_text: &str| connect_ticket_flow()),
        )
        .child(Button::primary("Connect", move || connect_ticket_flow()))
        // Peers whose stored number could not be dialed this boot (ticket
        // 003 item C): they may have rotated — exchange tickets with them
        // again, or wait for their first dial to teach the new number.
        // (The connected roster moved to the Address Book's badges.)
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
                    if let Err(e) = directory.with(|d| d.upsert_contact(&refresh)) {
                        error_msg.set(Some(e.to_string()));
                    }
                }
                if let Some(input) = clear_input_on_ok {
                    input.set(String::new());
                }
                let reached = card.keyhive_id.clone();
                redial_unreachable.update(|l| mark_reached(l, &reached));
                crate::spawn_vault_snapshot(vault_session, keyhive);
            }
            Err(e) => {
                tracing::error!(?e, "connect: dial failed");
                error_msg.set(Some(e.to_string()));
                let failed = card.keyhive_id.clone();
                redial_unreachable.update(|l| mark_unreachable(l, &failed));
            }
        }
    })
}

/// The LAN-peers Connect action (ticket 003/013): dial a discovered
/// endpoint id, then the same bookkeeping as the ticket dial — roster
/// push, contact record (with the peer's fresh line as ticket), vault
/// snapshot. Errors surface on `error_msg`.
pub(crate) fn dial_lan_peer(
    sh: SyncHandle,
    endpoint_id: String,
    directory: Stored<DirectoryBinding>,
    connected_peers: Signal<Vec<String>>,
    vault_session: Stored<Option<UnlockedVault>>,
    keyhive: Stored<Option<KeyhiveHandle>>,
    error_msg: Signal<Option<String>>,
) -> Spawned<()> {
    spawn_detached(async move {
        match sh.connect_lan_peer(&endpoint_id).await {
            Ok((peer, peer_line)) => {
                connected_peers.update(|p| p.push(peer.to_string()));
                if let Some(line) = peer_line {
                    let mut refresh = ContactRecord::empty(line.keyhive_id.clone());
                    refresh.ticket = Some(line.to_string());
                    if let Err(e) = directory.with(|d| d.upsert_contact(&refresh)) {
                        error_msg.set(Some(e.to_string()));
                    }
                }
                crate::spawn_vault_snapshot(vault_session, keyhive);
            }
            Err(e) => {
                tracing::error!(?e, "lan dial failed");
                error_msg.set(Some(e.to_string()));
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
/// The block editor: a vertical block list over the doc's `block_editor:[...]`
/// field — text, h1-h6, bullets, ordered items, to-dos, quotes, tables — each
/// with a drag handle that grabs it (then moves ↑/↓; pointer reordering has
/// no move events on 0.8.1, so the grabbed block offers the two arrows).
fn block_editor_view(
    doc_view: DocView<DocData>,
    data: Signal<DocData>,
    can_edit: Signal<bool>,
) -> View {
    let grabbed = signal(None::<usize>);
    // The doc view in a Stored (Copy) so every sub-closure can capture it.
    let doc_view = stored(doc_view);
    // Seed legacy docs: a body's lines become text blocks once.
    {
        let data = data.clone();
        let doc_view = doc_view.clone();
        effect(move || {
            let blocks = data.get().blocks;
            if blocks.as_ref().map(|b| b.is_empty()).unwrap_or(true) {
                let body = data.get().body;
                if !body.is_empty() {
                    let lines: Vec<Block> = body.lines().map(|l| Block::new("text", l)).collect();
                    doc_view.with(|dv| dv.update(|d| d.blocks = Some(lines)));
                }
            }
        });
    }
    view().gap_2().child(dynamic(move || {
        let grabbed_idx = grabbed.get();
        let blocks = data.get().blocks.unwrap_or_default();
        let mut rows: Vec<AnyElement> = blocks
            .iter()
            .enumerate()
            .map(|(i, block)| {
                let held = grabbed_idx == Some(i);
                let moves = if held {
                    view().flex_col().gap(px(2.0)).children([
                        text("\u{2191}")
                            .text_size(px(13.0))
                            .text_color(move || theme().muted_foreground)
                            .role(AccessibilityRole::Button)
                            .label("Move block up")
                            .on_press({
                                let grabbed = grabbed.clone();
                                let doc_view = doc_view.clone();
                                move || {
                                    grabbed.set(Some(i.saturating_sub(1)));
                                    if i > 0 {
                                        doc_view.with(|dv| {
                                            dv.update(|d| {
                                                d.blocks.as_mut().map(|bs| bs.swap(i, i - 1));
                                            });
                                        });
                                    }
                                }
                            }),
                        text("\u{2193}")
                            .text_size(px(13.0))
                            .text_color(move || theme().muted_foreground)
                            .role(AccessibilityRole::Button)
                            .label("Move block down")
                            .on_press({
                                let grabbed = grabbed.clone();
                                let doc_view = doc_view.clone();
                                move || {
                                    grabbed.set(Some(i + 1));
                                    doc_view.with(|dv| {
                                        dv.update(|d| {
                                            d.blocks.as_mut().map(|bs| {
                                                if i + 1 < bs.len() {
                                                    bs.swap(i, i + 1);
                                                }
                                            });
                                        });
                                    });
                                }
                            }),
                    ])
                } else {
                    view()
                };
                let grip = view().flex_row().items_center().gap_1().child(moves).child(
                    text("\u{283F}")
                        .text_size(px(14.0))
                        .text_color(move || {
                            if held {
                                theme().primary
                            } else {
                                theme().muted_foreground
                            }
                        })
                        .role(AccessibilityRole::Button)
                        .label("Reorder block")
                        .on_press({
                            let grabbed = grabbed.clone();
                            move || {
                                let g = grabbed.get();
                                grabbed.set(if g == Some(i) { None } else { Some(i) });
                            }
                        }),
                );
                let data = data.clone();
                // Stored (Copy) so every field's on_change can take its own
                // copy of the write-through closure.
                let edit_doc_view = stored(doc_view);
                let set_text = move |v: &str| {
                    edit_doc_view.with(|dv| {
                        dv.get().update(|d| {
                            if let Some(bs) = d.blocks.as_mut() {
                                bs[i].text = v.to_owned();
                            }
                        });
                    });
                };
                let item_num = blocks[..i].iter().filter(|b| b.kind == block.kind).count() + 1;
                let field = match block.kind.as_str() {
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                        let sizes = [22.0, 19.0, 16.0, 15.0, 14.0, 13.0];
                        let level: usize = block.kind[1..].parse().unwrap_or(1);
                        let size = sizes[(level - 1).min(5)];
                        view().flex_row().items_center().child(
                            input()
                                .flex_1()
                                .value(move || {
                                    data.get()
                                        .blocks
                                        .as_ref()
                                        .map(|bs| bs[i].text.clone())
                                        .unwrap_or_default()
                                })
                                .on_change(set_text)
                                .text_size(px(size))
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                    }
                    "bullet" => view()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(
                            text("\u{2022}")
                                .text_size(px(14.0))
                                .text_color(move || theme().muted_foreground),
                        )
                        .child(
                            input()
                                .flex_1()
                                .value(move || {
                                    data.get()
                                        .blocks
                                        .as_ref()
                                        .map(|bs| bs[i].text.clone())
                                        .unwrap_or_default()
                                })
                                .on_change(set_text),
                        ),
                    "ordered" => view()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(
                            text(format!("{item_num}."))
                                .text_size(px(14.0))
                                .tabular_nums()
                                .text_color(move || theme().muted_foreground),
                        )
                        .child(
                            input()
                                .flex_1()
                                .value(move || {
                                    data.get()
                                        .blocks
                                        .as_ref()
                                        .map(|bs| bs[i].text.clone())
                                        .unwrap_or_default()
                                })
                                .on_change(set_text),
                        ),
                    "todo" => {
                        let checked = {
                            let data = data.clone();
                            move || {
                                data.get()
                                    .blocks
                                    .as_ref()
                                    .map(|bs| bs[i].checked)
                                    .unwrap_or(false)
                            }
                        };
                        let checked_for_value = checked.clone();
                        let checked_for_bg = checked.clone();
                        let checked_for_mark = checked;
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                todo_checkbox()
                                    .checked(checked_for_value)
                                    .on_change({
                                        let doc_view = doc_view.clone();
                                        move |checked: &bool| {
                                            doc_view.with(|dv| {
                                                dv.update(|d| {
                                                    if let Some(bs) = d.blocks.as_mut() {
                                                        bs[i].checked = *checked;
                                                    }
                                                });
                                            });
                                        }
                                    })
                                    .indicator_class(
                                        "w-4 h-4 rounded-sm border-1 items-center justify-center",
                                    )
                                    .indicator_style(|s| {
                                        s.border_color(move || theme().border).bg(move || {
                                            if checked_for_bg() {
                                                theme().primary
                                            } else {
                                                theme().background
                                            }
                                        })
                                    })
                                    .indicator(
                                        text("\u{2713}")
                                            .text_size(px(12.0))
                                            .text_color(move || theme().primary_foreground)
                                            .opacity(move || {
                                                if checked_for_mark() { 1.0_f32 } else { 0.0_f32 }
                                            }),
                                    ),
                            )
                            .child(
                                input()
                                    .flex_1()
                                    .value(move || {
                                        data.get()
                                            .blocks
                                            .as_ref()
                                            .map(|bs| bs[i].text.clone())
                                            .unwrap_or_default()
                                    })
                                    .on_change(set_text),
                            )
                    }
                    "quote" => view()
                        .flex_row()
                        .items_center()
                        .pl_2()
                        .border_l_1()
                        .border_color(move || theme().border)
                        .child(
                            input()
                                .flex_1()
                                .value(move || {
                                    data.get()
                                        .blocks
                                        .as_ref()
                                        .map(|bs| bs[i].text.clone())
                                        .unwrap_or_default()
                                })
                                .on_change(set_text),
                        ),
                    "table" => view().flex_col().gap_1().children(
                        block
                            .rows
                            .clone()
                            .unwrap_or_default()
                            .into_iter()
                            .enumerate()
                            .map(|(ri, row)| {
                                view()
                                    .flex_row()
                                    .gap_1()
                                    .children(row.iter().enumerate().map(|(ci, _)| {
                                        let doc_view = doc_view.clone();
                                        let data = data.clone();
                                        input()
                                            .flex_1()
                                            .value(move || {
                                                data.get()
                                                    .blocks
                                                    .as_ref()
                                                    .and_then(|bs| bs[i].rows.clone())
                                                    .and_then(|rows| rows.get(ri).cloned())
                                                    .and_then(|row| row.get(ci).cloned())
                                                    .unwrap_or_default()
                                            })
                                            .on_change(move |v: &str| {
                                                doc_view.with(|dv| {
                                                    let dv = dv.clone();
                                                    dv.update(|d| {
                                                        if let Some(bs) = d.blocks.as_mut() {
                                                            if let Some(rows) = bs[i].rows.as_mut()
                                                            {
                                                                if let Some(row) = rows.get_mut(ri)
                                                                {
                                                                    row[ci] = v.to_owned();
                                                                }
                                                            }
                                                        }
                                                    });
                                                });
                                            })
                                    }))
                            }),
                    ),
                    _ => view().flex_row().items_center().child(
                        input()
                            .flex_1()
                            .value(move || {
                                data.get()
                                    .blocks
                                    .as_ref()
                                    .map(|bs| bs[i].text.clone())
                                    .unwrap_or_default()
                            })
                            .on_change(set_text),
                    ),
                };
                view()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .bg(move || {
                        if held {
                            theme().secondary
                        } else {
                            theme().background
                        }
                    })
                    .rounded_md()
                    .child(grip)
                    .child(field)
                    .into_element()
            })
            .collect();
        rows.push(
            // The add row: one text block at the end.
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    text("\u{FF0B} Block")
                        .text_size(px(13.0))
                        .text_color(move || theme().muted_foreground)
                        .role(AccessibilityRole::Button)
                        .label("Add a text block")
                        .on_press({
                            let doc_view = doc_view.clone();
                            let grabbed = grabbed.clone();
                            move || {
                                let count =
                                    data.get().blocks.as_ref().map(|b| b.len()).unwrap_or(0);
                                grabbed.set(Some(count));
                                doc_view.with(|dv| {
                                    let dv = dv.clone();
                                    dv.update(|d| {
                                        d.blocks
                                            .as_mut()
                                            .map(|bs| bs.push(Block::new("text", "")))
                                            .unwrap_or_else(|| {
                                                d.blocks = Some(vec![Block::new("text", "")])
                                            });
                                    });
                                });
                            }
                        }),
                )
                .into_element(),
        );
        view().flex_col().gap_1().children(rows).into_element()
    }))
}

fn typed_editor_view(
    doc_view: DocView<DocData>,
    idx: usize,
    on_share: impl Fn() + Clone + 'static,
) -> View {
    let AppUi {
        doc_anchors,
        open_doc,
        keyhive,
        member_input,
        power_level,
        can_edit,
        is_admin,
        vault_session,
        error_msg,
        namestore,
        ..
    } = app_ui();
    let data = doc_view.data();
    let title_view = doc_view.clone();
    let body_view = doc_view.clone();
    // The title header's petname: the first entry pinned to this doc's
    // anchor, else the id shows. `renaming` swaps the header for the
    // rename field; Enter pins the draft (the petname lives in the synced
    // namestore, ticket 008 Q5-a).
    let anchor = doc_anchors.get().get(idx).cloned().unwrap_or_default();
    // The anchor rides in a Signal so every header closure captures only
    // Copy handles (tracked reads included) and stays cloneable.
    let anchor = signal(anchor);
    let entries_signal = namestore.with(|ns| ns.entries());
    let petname_now_named = move || {
        entries_signal
            .get()
            .into_iter()
            .find(|entry| entry.target == anchor.get())
            .map(|entry| entry.path)
    };
    let petname_now_shown = petname_now_named;
    let renaming = signal(false);
    let draft = signal(petname_now_named().unwrap_or_default());
    let title_press = move || {
        draft.set(petname_now_named().unwrap_or_default());
        renaming.set(true);
    };
    let commit = move || {
        let petname = draft.get_untracked();
        if petname.is_empty() {
            return;
        }
        let ns = namestore.with(|ns| ns.clone());
        if let Ok(parsed) = onomancy::parse_anchor(&anchor.get_untracked())
            && let Err(e) = ns.pin(&petname, &parsed)
        {
            error_msg.set(Some(e.to_string()));
        }
        renaming.set(false);
    };
    let commit_cancel = move || renaming.set(false);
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
                .child(Button::secondary("Back", move || open_doc.set(None)))
                .child(when(
                    move || is_admin.get(),
                    move || {
                        let on_share = on_share.clone();
                        Button::secondary("Share", on_share)
                    },
                ))
                // The title header: the registered petname (press to
                // rename — it turns into the text field), else the
                // automerge id badge in its place. (A `dynamic` region: the
                // three states swap wholesale, no nested press targets.)
                .child(dynamic(move || {
                    if renaming.get() {
                        // The field grows; Save / Cancel stay beside it
                        // (w_full on the input would push them out of view).
                        return view()
                            .flex_row()
                            .flex_1()
                            .items_center()
                            .gap_2()
                            .child(
                                input()
                                    .flex_1()
                                    .value(move || draft.get())
                                    .on_change(move |v: &str| draft.set(v.to_owned()))
                                    .placeholder("Petname\u{2026}"),
                            )
                            .child(Button::primary("Save", commit))
                            .child(Button::secondary("Cancel", commit_cancel))
                            .into_element();
                    }
                    if petname_now_shown().is_some() {
                        return view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                text(move || petname_now_named().unwrap_or_default())
                                    .text_size(px(16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || theme().foreground)
                                    .role(AccessibilityRole::Button)
                                    .label("Rename document")
                                    .on_press(title_press.clone()),
                            )
                            .child(badge_doc(
                                truncate_hex(
                                    anchor
                                        .get()
                                        .strip_prefix("automerge:")
                                        .unwrap_or(anchor.get().as_str()),
                                    12,
                                ),
                                move || {
                                    set_clipboard(anchor.get());
                                },
                            ))
                            .into_element();
                    }
                    // The id badge stands in as the title; its press opens
                    // the rename field (the header contract).
                    badge_doc(
                        truncate_hex(
                            anchor
                                .get()
                                .strip_prefix("automerge:")
                                .unwrap_or(anchor.get().as_str()),
                            12,
                        ),
                        title_press.clone(),
                    )
                    .into_element()
                })),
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
        // The block editor — the body's structured form. Same edit gate.
        .child(block_editor_view(
            doc_view.clone(),
            data.clone(),
            can_edit.clone(),
        ))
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
                    toggle_group()
                        .axis(Some(Axis::Horizontal))
                        .flex_row()
                        .gap_2()
                        .children(
                            [
                                ("relay", "Relay"),
                                ("read", "Read"),
                                ("edit", "Edit"),
                                ("admin", "Admin"),
                            ]
                            .map(|(value, label)| {
                                controls::access_pick(
                                    label,
                                    move || power_level.get() == value,
                                    move |_: &bool| power_level.set(value.to_string()),
                                )
                            }),
                        ),
                )
                .child({
                    let keyhive = keyhive;
                    let member_input = member_input;
                    let power_level = power_level;
                    let doc_anchors = doc_anchors;
                    let can_edit = can_edit;
                    let vault_session = vault_session;
                    let error_msg = error_msg;
                    Button::primary("Grant Access", move || {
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
                        let anchor_str = doc_anchors.get().get(idx).cloned().unwrap_or_default();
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
                    })
                }),
        )
}
