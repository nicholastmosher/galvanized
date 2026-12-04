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
use std::sync::Mutex;

use crate::FsKeyhiveStorage;

/// The standard data dir for galvanized-nsh durable state.
///
/// Uses the workspace's `dirs` crate convention (plugin-vault precedent).
#[must_use]
pub fn standard_data_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("galvanized-nsh")
}

/// A per-peer development data dir: `<standard>/peer-<label>`.
///
/// Every durable store (vaults.sqlite, sedimentree.redb, blobs/, .keyhive/)
/// lives under the data dir, and each process may hold the redb file only
/// until it exits — so concurrent peers on one device need separate dirs.
#[must_use]
pub fn peer_data_dir(label: &str) -> PathBuf {
    standard_data_dir().join(format!("peer-{label}"))
}

/// The CLI's `--data-dir`/--peer resolution for this process, set before
/// the app spawns its tasks. `None` until a flag (or call) overrides.
static OVERRIDE: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Point this process at `dir` (or back to the standard resolution with
/// `None`). The native bin sets this from its `--data-dir`/--peer flags.
pub fn set_data_dir_override(dir: Option<PathBuf>) {
    *OVERRIDE.lock().expect("data-dir override mutex") = dir;
}

/// Resolve the session data dir from the overrides, in priority order:
///
/// 1. [`set_data_dir_override`] (the CLI flags);
/// 2. `GALVANIZED_DATA_DIR` env — an absolute dir for the whole node;
/// 3. `GALVANIZED_PEER` env — [`peer_data_dir`], the per-peer dev label;
/// 4. [`standard_data_dir`].
#[must_use]
pub fn data_dir() -> PathBuf {
    resolve_data_dir(
        OVERRIDE.lock().expect("data-dir override mutex").clone(),
        std::env::var("GALVANIZED_DATA_DIR").ok(),
        std::env::var("GALVANIZED_PEER").ok(),
    )
}

/// The resolution logic of [`data_dir`], over injectable sources (unit
/// tests cannot mutate the environment race-free). An empty peer label
/// means no label.
fn resolve_data_dir(
    cli: Option<PathBuf>,
    env_dir: Option<String>,
    env_peer: Option<String>,
) -> PathBuf {
    if let Some(dir) = cli {
        return dir;
    }
    if let Some(dir) = env_dir {
        return PathBuf::from(dir);
    }
    match env_peer {
        Some(label) if !label.is_empty() => peer_data_dir(&label),
        _ => standard_data_dir(),
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_dir_resolution_priority() {
        let custom = PathBuf::from("/tmp/gz-peer2");
        // The standard dir is the base case.
        assert_eq!(
            resolve_data_dir(None, None, None),
            standard_data_dir(),
            "no overrides: the standard dir"
        );
        // A peer label suffixed under the standard dir.
        assert_eq!(
            resolve_data_dir(None, None, Some("2".into())),
            standard_data_dir().join("peer-2")
        );
        // An explicit env dir beats the peer label.
        assert_eq!(
            resolve_data_dir(None, Some("/data/env".into()), Some("2".into())),
            PathBuf::from("/data/env")
        );
        // The CLI beats everything.
        assert_eq!(
            resolve_data_dir(
                Some(custom.clone()),
                Some("/data/env".into()),
                Some("2".into())
            ),
            custom
        );
        // An empty peer label falls back to the standard dir.
        assert_eq!(
            resolve_data_dir(None, None, Some(String::new())),
            standard_data_dir()
        );
        // The peer helper joins the label under the standard dir.
        assert_eq!(
            peer_data_dir("dev-a"),
            standard_data_dir().join("peer-dev-a")
        );
    }
}
