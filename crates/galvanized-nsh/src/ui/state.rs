//! The app's shared UI state: one [`AppUi`] provided once by the [`App`]
//! root (crate::registry / lib.rs), read by the screens through
//! [`app_ui()`]. The handles are Copy — a read clones the struct for
//! nothing.

use crate::{
    VaultPhase,
    conn_telemetry::TelemetrySnapshot,
    directory::{ContactRecord, DirectoryBinding},
    doc_binding::DocHandle,
    keyhive::KeyhiveHandle,
    onomancy::NameStoreBinding,
    sync::{ConnectionCard, InviteRequest, SyncHandle},
    ui::{ShareRow, Tab},
};
use galvanized_store::StoreBundle;
use galvanized_vault::{UnlockedVault, Vault as IdentityVault};
use nsh_core::{element::use_context, prelude::*};

/// Every App-scoped signal handle the screens share, created once in
/// `App`'s body and provided as context. The four channel senders ride
/// along so the session boot (`vault_screen_view`) can wire the accept
/// loops without parameter threading.
#[derive(Clone)]
pub(crate) struct AppUi {
    // Identity + sync engine.
    pub(crate) keyhive: Stored<Option<KeyhiveHandle>>,
    pub(crate) sync_handle: Stored<Option<SyncHandle>>,
    pub(crate) identity: Signal<String>,

    // Vault ceremony (ticket 008).
    pub(crate) creating: Signal<bool>,
    pub(crate) error_msg: Signal<Option<String>>,
    pub(crate) stores: Stored<Option<StoreBundle>>,
    pub(crate) vault_db: Stored<Option<IdentityVault>>,
    pub(crate) vault_session: Stored<Option<UnlockedVault>>,
    pub(crate) vault_id: Stored<Option<String>>,
    pub(crate) vault_phase: Signal<VaultPhase>,
    /// Every vault row's id (the unlock screen's picker), in creation
    /// order; hydrated at boot from the vault registry.
    pub(crate) vault_ids: Signal<Vec<String>>,
    pub(crate) vault_error: Signal<Option<String>>,
    pub(crate) password: Signal<String>,
    pub(crate) password2: Signal<String>,

    // Durable bindings (the synced namestore + directory docs).
    pub(crate) namestore: Stored<NameStoreBinding>,
    pub(crate) directory: Stored<DirectoryBinding>,
    pub(crate) contact_records: Signal<Vec<ContactRecord>>,
    pub(crate) open_contact: Signal<Option<String>>,
    pub(crate) shared_docs: Signal<Vec<(String, String)>>,

    // The address book (the reimagined list, 2026-12-13): the roster's
    // search filter, and the quick-add panel (its open state and the two
    // fields it holds: the pasted ticket and the petname to give its
    // record — App-owned signals so the panel survives the roster's
    // dynamic-region rebuilds while typing).
    pub(crate) roster_search: Signal<String>,
    pub(crate) add_open: Signal<bool>,
    pub(crate) add_card_input: Signal<String>,
    pub(crate) add_petname: Signal<String>,

    // Documents (the sync-doc list and the typed editor).
    pub(crate) doc_anchors: Signal<Vec<String>>,
    pub(crate) doc_handles: Stored<Vec<DocHandle>>,
    pub(crate) open_doc: Signal<Option<usize>>,
    pub(crate) fetch_input: Signal<String>,
    pub(crate) json_key_input: Signal<String>,
    pub(crate) json_value_input: Signal<String>,

    // Access control (the editor guard + the share views).
    pub(crate) member_input: Signal<String>,
    pub(crate) power_level: Signal<String>,
    pub(crate) can_edit: Signal<bool>,
    pub(crate) is_admin: Signal<bool>,
    pub(crate) share_open: Signal<bool>,
    pub(crate) share_rows: Signal<Vec<ShareRow>>,
    pub(crate) saving: Signal<bool>,

    // P2P connections (the ticket exchange and the live roster).
    pub(crate) connection_card: Signal<String>,
    pub(crate) card_input: Signal<String>,
    pub(crate) connect_input: Signal<String>,
    pub(crate) connected_peers: Signal<Vec<String>>,
    pub(crate) redial_unreachable: Signal<Vec<String>>,
    pub(crate) rotate_status: Signal<Option<String>>,
    /// LAN discovery (ticket 003/013): the opt-in flag (mirrored from the
    /// vault payload at boot) and the mDNS-discovered endpoint ids on this
    /// network, polled by the sync runtime while discovery is on.
    pub(crate) lan_discovery: Signal<bool>,
    pub(crate) lan_peers: Signal<Vec<String>>,
    /// LAN discovery's informational note (on/off confirmations), separate
    /// from error_msg (the error norms: failures there, notes here).
    pub(crate) lan_status: Signal<Option<String>>,
    /// Discovery (ticket 002/013): the opt-in flag, mirrored from the
    /// vault payload at boot; the sweep loop joins/publishes/leaves by it.
    pub(crate) discovery: Signal<bool>,
    pub(crate) telemetry: Signal<TelemetrySnapshot>,

    // Accept-loop channels (the boot wires these to the sync engine).
    pub(crate) peer_tx: tokio::sync::mpsc::Sender<String>,
    pub(crate) disconn_tx: tokio::sync::mpsc::Sender<String>,
    pub(crate) invite_tx: tokio::sync::mpsc::Sender<InviteRequest>,
    pub(crate) peer_ticket_tx: tokio::sync::mpsc::Sender<ConnectionCard>,

    // Shell.
    pub(crate) active_tab: Signal<Tab>,
}

/// The app state provided by `App`: the nearest `AppUi` above the current
/// owner. Panics when nothing provided it (the app root provides it; a
/// screen reading it outside the render tree is a wiring bug).
pub(crate) fn app_ui() -> AppUi {
    use_context::<AppUi>().expect("the app state is provided by the App root")
}
