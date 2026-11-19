//! Onomancy name system: petnames and doc anchors over an Automerge document.
//!
//! Uses the real `onomancy_core` and `onomancy_automerge` crates. The
//! namestore is an Automerge document whose root-level keys are petname
//! paths (segments joined by `/`) and whose values are
//! `automerge:<bs58check-doc-id>` reference strings.
//!
//! [`NameStoreBinding`] wraps the doc + a reactive signal of edges, so the
//! UI updates when entries are pinned or unpinned. Writes go through
//! [`PetnameStore`](onomancy_automerge::petname::PetnameStore); reads
//! through [`DocumentNamestore`](onomancy_automerge::namestore::DocumentNamestore).

use std::sync::{Arc, Mutex};

use automerge::Automerge;
use ed25519_dalek::VerifyingKey;
use nsh_core::prelude::*;
use onomancy_automerge::{
    namestore::DocumentNamestore,
    petname::{PetnameStore, WriteError as PetnameWriteError},
};
use onomancy_core::{anchor::doc::DocAnchor, name::segment::Segment};

/// A name entry for display: a petname path and its target doc anchor.
#[derive(Clone, PartialEq)]
pub struct NameEntry {
    /// The petname path (e.g., `"alice"`, `"team/brooke"`).
    pub path: String,
    /// The target document anchor (e.g., `"automerge:3RFyJz…"`).
    pub target: String,
}

/// Why a petname write failed.
#[derive(Debug)]
pub enum PinError {
    /// A path segment was invalid (empty, `.`, `..`, contains `/` or `#`).
    InvalidSegment(String),
    /// The path was empty.
    EmptyPath,
    /// The Automerge transaction failed.
    Automerge(String),
}

impl std::fmt::Display for PinError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidSegment(msg) => write!(f, "invalid path segment: {msg}"),
            Self::EmptyPath => write!(f, "path must have at least one segment"),
            Self::Automerge(msg) => write!(f, "automerge error: {msg}"),
        }
    }
}

/// A two-way binding between an Automerge namestore document and an NSH signal.
///
/// Writes ([`pin`](Self::pin) / [`unpin`](Self::unpin)) go through
/// [`PetnameStore`] and immediately rehydrate the signal. The signal
/// ([`entries`](Self::entries)) holds the current edge list for display.
///
/// `Clone` (the doc is `Arc`-based), so it can be cloned into NSH closures.
#[derive(Clone)]
pub struct NameStoreBinding {
    doc: Arc<Mutex<Automerge>>,
    entries: Signal<Vec<NameEntry>>,
}

impl NameStoreBinding {
    /// Create a new namestore with a fresh, empty Automerge document.
    #[must_use]
    pub fn new() -> Self {
        let doc = Arc::new(Mutex::new(Automerge::new()));
        let entries = signal(Vec::new());
        Self { doc, entries }
    }

    /// The signal holding the current name entries, sorted by path.
    /// Use in view bindings to display the namestore.
    #[must_use]
    pub fn entries(&self) -> Signal<Vec<NameEntry>> {
        self.entries
    }

    /// Bind a petname `path` to a `target` doc anchor.
    ///
    /// Writes through `PetnameStore::pin`, then rehydrates the signal.
    pub fn pin(&self, path: &str, target: &DocAnchor) -> Result<(), PinError> {
        let segments = parse_segments(path)?;
        {
            let mut doc = self.doc.lock().expect("namestore doc mutex");
            PetnameStore::new(&mut doc)
                .pin(&segments, target)
                .map_err(|e| match e {
                    PetnameWriteError::EmptyPath => PinError::EmptyPath,
                    PetnameWriteError::Automerge(msg) => PinError::Automerge(msg.to_string()),
                    PetnameWriteError::MissingEdge => PinError::EmptyPath,
                })?;
        }
        self.rehydrate();
        Ok(())
    }

    /// Remove the edge at `path`.
    pub fn unpin(&self, path: &str) -> Result<(), PinError> {
        let segments = parse_segments(path)?;
        {
            let mut doc = self.doc.lock().expect("namestore doc mutex");
            PetnameStore::new(&mut doc)
                .unpin(&segments)
                .map_err(|e| match e {
                    PetnameWriteError::EmptyPath => PinError::EmptyPath,
                    PetnameWriteError::Automerge(msg) => PinError::Automerge(msg.to_string()),
                    PetnameWriteError::MissingEdge => PinError::EmptyPath,
                })?;
        }
        self.rehydrate();
        Ok(())
    }

    /// Re-read the Automerge doc through `DocumentNamestore` and push
    /// the edges into the signal.
    pub fn rehydrate(&self) {
        let doc = self.doc.lock().expect("namestore doc mutex");
        let ns = DocumentNamestore::new(doc.clone());
        let entries: Vec<NameEntry> = ns
            .edges()
            .into_iter()
            .map(|(path, anchor)| NameEntry {
                path,
                target: format!("automerge:{anchor}"),
            })
            .collect();
        self.entries.set(entries);
    }
}

impl Default for NameStoreBinding {
    fn default() -> Self {
        Self::new()
    }
}

/// Why a hex-to-anchor conversion failed.
#[derive(Debug)]
pub enum AnchorError {
    /// The hex string was invalid.
    InvalidHex,
    /// The bytes were not exactly 32.
    WrongLength,
    /// The bytes are not a valid ed25519 curve point.
    NotACurvePoint,
    /// The string does not start with `automerge:`.
    MissingScheme,
    /// The bs58check payload was malformed (bad characters or checksum).
    MalformedBase58Check,
    /// The payload was a legacy 16-byte Automerge document ID.
    LegacyDocumentId,
}

impl std::fmt::Display for AnchorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidHex => write!(f, "invalid hex string"),
            Self::WrongLength => write!(f, "document ID must be exactly 32 bytes"),
            Self::NotACurvePoint => write!(f, "not a valid ed25519 verifying key"),
            Self::MissingScheme => write!(f, "anchor must start with `automerge:`"),
            Self::MalformedBase58Check => write!(f, "malformed bs58check payload"),
            Self::LegacyDocumentId => write!(f, "legacy 16-byte Automerge document ID"),
        }
    }
}

/// Convert a hex-encoded 32-byte document ID (from `KeyhiveHandle::create_document`)
/// to a Onomancy [`DocAnchor`].
///
/// The Keyhive `DocumentId` is an ed25519 verifying key (32 bytes). A
/// `DocAnchor` wraps the same `VerifyingKey`, so the conversion is direct.
pub fn hex_to_doc_anchor(hex_id: &str) -> Result<DocAnchor, AnchorError> {
    let bytes = hex::decode(hex_id).map_err(|_| AnchorError::InvalidHex)?;
    let key_bytes: [u8; 32] = bytes
        .as_slice()
        .try_into()
        .map_err(|_| AnchorError::WrongLength)?;
    let key = VerifyingKey::from_bytes(&key_bytes).map_err(|_| AnchorError::NotACurvePoint)?;
    Ok(DocAnchor::from(key))
}

/// Parse an `automerge:<bs58check>` anchor string into a [`DocAnchor`].
///
/// This is the inverse of `format!("automerge:{anchor}")` — it strips
/// the `automerge:` scheme prefix and decodes the bs58check payload.
pub fn parse_anchor(raw: &str) -> Result<DocAnchor, AnchorError> {
    use onomancy_core::anchor::doc::{DocAnchor as DA, ParseDocAnchorError, SCHEME_PREFIX};
    let bs58_part = raw
        .strip_prefix(SCHEME_PREFIX)
        .ok_or(AnchorError::MissingScheme)?;
    DA::parse(bs58_part).map_err(|e| match e {
        ParseDocAnchorError::MalformedBase58Check => AnchorError::MalformedBase58Check,
        ParseDocAnchorError::LegacyDocumentId => AnchorError::LegacyDocumentId,
        ParseDocAnchorError::NotACurvePoint => AnchorError::NotACurvePoint,
        ParseDocAnchorError::WrongLength => AnchorError::WrongLength,
    })
}

/// Parse a petname path string into [`Segment`]s.
///
/// `"alice"` → `[Segment("alice")]`; `"team/brooke"` → `[Segment("team"), Segment("brooke")]`.
fn parse_segments(path: &str) -> Result<Vec<Segment>, PinError> {
    path.split('/')
        .map(|s| Segment::parse(s).map_err(|e| PinError::InvalidSegment(e.to_string())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::element::reactive::Runtime;

    #[test]
    fn pin_and_rehydrate() {
        let runtime = Runtime::default();
        let _guard = runtime.enter();
        Owner::detached().run(|| {
            let binding = NameStoreBinding::new();

            // Fresh: no entries.
            assert!(binding.entries().get().is_empty());

            // Create a dummy doc anchor from a known key.
            let key = ed25519_dalek::SigningKey::from_bytes(&[7u8; 32]);
            let anchor = DocAnchor::from(key.verifying_key());

            // Pin "alice" → anchor.
            binding.pin("alice", &anchor).expect("pin works");

            // Signal reflects the new entry.
            let entries = binding.entries().get();
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].path, "alice");
            assert!(entries[0].target.starts_with("automerge:"));

            // Unpin "alice".
            binding.unpin("alice").expect("unpin works");
            assert!(binding.entries().get().is_empty());
        });
    }

    #[test]
    fn pin_nested_path() {
        let runtime = Runtime::default();
        let _guard = runtime.enter();
        Owner::detached().run(|| {
            let binding = NameStoreBinding::new();
            let key = ed25519_dalek::SigningKey::from_bytes(&[8u8; 32]);
            let anchor = DocAnchor::from(key.verifying_key());

            binding
                .pin("team/brooke", &anchor)
                .expect("nested pin works");

            let entries = binding.entries().get();
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].path, "team/brooke");
        });
    }

    #[test]
    fn hex_to_doc_anchor_round_trips() {
        // Use a real verifying key (from a signing key).
        let signing_key = ed25519_dalek::SigningKey::from_bytes(&[7u8; 32]);
        let verifying_key = signing_key.verifying_key();
        let hex_id = hex::encode(verifying_key.to_bytes());
        let anchor = hex_to_doc_anchor(&hex_id).expect("converts");
        let anchor_str = format!("automerge:{anchor}");
        assert!(anchor_str.starts_with("automerge:"));
        // The bs58check part decodes back to the verifying key's bytes.
        let bs58_part = &anchor_str["automerge:".len()..];
        let bytes = bs58::decode(bs58_part)
            .with_check(None)
            .into_vec()
            .expect("decodes");
        assert_eq!(bytes, verifying_key.to_bytes().to_vec());
    }

    #[test]
    fn parse_anchor_round_trips() {
        let signing_key = ed25519_dalek::SigningKey::from_bytes(&[7u8; 32]);
        let anchor = DocAnchor::from(signing_key.verifying_key());
        let anchor_str = format!("automerge:{anchor}");
        let reparsed = parse_anchor(&anchor_str).expect("roundtrips");
        assert_eq!(reparsed, anchor);
    }

    #[test]
    fn parse_anchor_rejects_missing_scheme() {
        assert!(parse_anchor("not-an-anchor").is_err());
        assert!(parse_anchor("3RFyJz").is_err());
    }

    #[test]
    fn invalid_segments_are_rejected() {
        let runtime = Runtime::default();
        let _guard = runtime.enter();
        Owner::detached().run(|| {
            let binding = NameStoreBinding::new();
            let anchor =
                DocAnchor::from(ed25519_dalek::SigningKey::from_bytes(&[7u8; 32]).verifying_key());

            // Empty segment (double slash).
            assert!(binding.pin("a//b", &anchor).is_err());
            // Dot segment.
            assert!(binding.pin("a/./b", &anchor).is_err());
            // Hash segment.
            assert!(binding.pin("a/#b", &anchor).is_err());
        });
    }
}
