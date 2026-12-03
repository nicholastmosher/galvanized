//! On-disk layout for Galvanized's durable node state and open helpers.
//!
//! Everything lives under the app data dir (`dirs::data_dir()/galvanized-nsh/`
//! by default; ticket 008 P0), mirroring plugin-vault's convention:
//!
//! ```text
//! <data_dir>/vaults.sqlite             — encrypted identity vault (galvanized-vault)
//! <data_dir>/sedimentree.redb          — sedimentree commits/fragments metadata (Q1: RedbStorage)
//! <data_dir>/blobs/<bucket>/<digest>   — red-backed large blobs (>16 KiB inline)
//! <data_dir>/.keyhive/{archives,ops}/  — SUK events only (Q2/Q3: no archive secrets here)
//! ```
//!
//! Pure Rust; the NSH layer points the data dir and owns the unlock UX.

use std::path::PathBuf;

use crate::FsKeyhiveStorage;

/// The standard data dir for galvanized-nsh durable state.
///
/// Uses the workspace's `dirs` crate convention (plugin-vault precedent).
#[must_use]
pub fn data_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("galvanized-nsh")
}

/// A bundle of opened durable stores for one data dir. Cheap to clone —
/// the redb handle and directory paths are shared (ticket 008 Q1/Q2).
#[derive(Debug, Clone)]
pub struct StoreBundle {
    /// Root data dir; `sedimentree.redb`, `blobs/` and `.keyhive/` live
    /// beneath it.
    pub root: PathBuf,
    /// The durable sedimentree store (Q1: `RedbStorage`).
    pub sedimentree: subduction_redb_storage::RedbStorage,
    /// The SUK event store — events only; archives live in the vault (Q3).
    pub keyhive: FsKeyhiveStorage,
}

impl StoreBundle {
    /// Open (creating as needed) all durable stores rooted at `root`.
    ///
    /// # Errors
    ///
    /// Errors when the on-disk stores cannot be created/opened.
    pub fn open(root: PathBuf) -> Result<Self, String> {
        std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let sedimentree =
            subduction_redb_storage::RedbStorage::new(root.clone()).map_err(|e| e.to_string())?;
        let keyhive = FsKeyhiveStorage::new(root.join(".keyhive")).map_err(|e| e.to_string())?;
        Ok(Self {
            root,
            sedimentree,
            keyhive,
        })
    }

    /// The identity-vault sqlite path (opened by `galvanized-vault`).
    #[must_use]
    pub fn vault_path(&self) -> PathBuf {
        self.root.join("vaults.sqlite")
    }
}
