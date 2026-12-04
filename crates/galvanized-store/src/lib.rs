//! Durable storage assembly for Galvanized's Subduction + Keyhive node.
//!
//! Pure Rust — no NSH/GPUI dependencies — so the components here survive a
//! framework change. `galvanized-nsh` wraps this layer with its UI.
//!
//! Components:
//!
//! - [`FsKeyhiveStorage`] — filesystem [`KeyhiveStorage`] (SUK archives +
//!   events), copied from the subduction CLI's implementation (ticket 008
//!   Q2: "copy from CLI").
//! - [`paths`] — the on-disk layout under the app data dir
//!   (`sedimentree.redb`, `.keyhive/`, `vaults.sqlite`) and open helpers
//!   over `subduction_redb_storage::RedbStorage` (ticket 008 Q1).

pub mod fs_keyhive_storage;
pub mod paths;

pub use fs_keyhive_storage::{FsKeyhiveStorage, FsKeyhiveStorageError};
pub use paths::{StoreBundle, data_dir, peer_data_dir, set_data_dir_override, standard_data_dir};
