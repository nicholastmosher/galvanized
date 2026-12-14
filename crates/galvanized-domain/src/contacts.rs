//! The domain of the address book (ticket 002/014, contacts-first): the
//! contact model every consumer speaks, and the port the app drives to keep
//! it.
//!
//! Nothing here depends on the adapters — no `automerge`, `keyhive`,
//! `iroh`, or NSH types — per the ruled crate direction (Nick, 2026-12-13:
//! "Adapters depend on the domain crate, the domain crate depends on none
//! of them"). The records' durable home is the synced directory document;
//! its adapter lives in `galvanized-nsh/src/directory.rs` and the sync
//! substrate below it (decision B: the substrate stays beneath the
//! domain). The port is intentionally synchronous: every operation is a
//! local, CRDT-backed record edit, not a network call; network-shaped
//! concerns (untrusted peer frames, policy gates) stay at the adapter
//! edges.

use serde::{Deserialize, Serialize};

/// One share request saved for a contact, not delivered yet: the dial
/// sweep redelivers it and clears the entry on success. `access` carries
/// the granted level's wire tag (never `none`) and `doc_anchor` the
/// anchored document (`automerge:<bs58check>`) exactly as the request
/// frame does.
///
/// Plain data (no invariants beyond wellformedness at use sites), so the
/// derives are safe to keep here: any decoded value is a valid
/// `PendingShare`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingShare {
    /// Idempotency id of the request frame this entry stands for.
    pub invite_id: String,
    /// The anchored document the frame invites the contact to hold.
    pub doc_anchor: String,
    /// The granted access level's wire tag.
    pub access: String,
}

/// One durable contact record.
///
/// Every `Option` field keeps the upsert semantics: `None` means "leave
/// whatever is stored untouched" — an upsert never erases a field the
/// caller does not know about. `Some(value)` replaces the stored value
/// (`Some(vec![])` clears, for `pending_shares`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContactRecord {
    /// The contact's identity (Ed25519 verifying key, hex — the keyhive
    /// `IndividualId` the hive knows).
    pub identity_hex: String,
    /// The peer's ticket (the combined contact/connection card, base32 —
    /// `ConnectionCard` with their Keyhive ID + endpoint line): the last
    /// pasted ticket, or the line their exchange/redial delivered.
    pub ticket: Option<String>,
    /// An optional display name.
    pub display_name: Option<String>,
    /// An optional petname: the name this user calls the contact by (a
    /// record field, not an Onomancy pin — the record carries no document
    /// anchor of its own; petname → display name → short key is the row
    /// fallback order).
    pub petname: Option<String>,
    /// Private contact metadata — phone. Never synchronized to peers: the
    /// directory doc's CGKA group is the owner alone.
    pub phone: Option<String>,
    /// Private contact metadata — email.
    pub email: Option<String>,
    /// Private contact metadata — freeform notes.
    pub notes: Option<String>,
    /// The share requests saved for this contact and not delivered yet.
    /// `None` leaves the stored entries untouched on an upsert (the same
    /// keep semantics as every other field); `Some(entries)` replaces
    /// them — `Some(vec![])` clears.
    pub pending_shares: Option<Vec<PendingShare>>,
}

impl ContactRecord {
    /// An all-fields-absent record: the upsert keeps every existing field
    /// the caller does not set explicitly.
    #[must_use]
    pub fn empty(identity_hex: impl Into<String>) -> Self {
        Self {
            identity_hex: identity_hex.into(),
            ticket: None,
            display_name: None,
            petname: None,
            phone: None,
            email: None,
            notes: None,
            pending_shares: None,
        }
    }

    /// The record-level invariants.
    ///
    /// # Errors
    ///
    /// - [`DirectoryError::InvalidRecord`] when the identity is missing.
    pub fn validate(&self) -> Result<(), DirectoryError> {
        validate_identity_hex(&self.identity_hex)
    }
}

/// Why a directory operation failed.
///
/// Expressed in the domain's terms: storage failures (Automerge,
/// encoding) arrive mapped into [`DirectoryError::Storage`] by the
/// adapter; the domain never says which store it ran on.
#[derive(Debug, thiserror::Error)]
pub enum DirectoryError {
    /// The directory document is not bound yet (boot has not minted or
    /// adopted it).
    #[error("the directory document is not ready yet")]
    NotReady,
    /// A storage operation failed (mapped from the adapter's store).
    #[error("storage error: {0}")]
    Storage(String),
    /// The record was malformed (e.g. no identity).
    #[error("invalid contact record: {0}")]
    InvalidRecord(String),
}

/// The one invariant every record (or bare identity) must carry.
///
/// # Errors
///
/// - [`DirectoryError::InvalidRecord`] when the identity is empty.
pub fn validate_identity_hex(identity_hex: &str) -> Result<(), DirectoryError> {
    if identity_hex.is_empty() {
        return Err(DirectoryError::InvalidRecord(
            "contact record has no identity".to_string(),
        ));
    }
    Ok(())
}

/// Whether the directory knows the identity (reads through the port;
/// tolerant — an unbound store knows nothing).
#[must_use]
pub fn knows_identity(store: &impl DirectoryStore, identity_hex: &str) -> bool {
    matches!(
        store.read(),
        Ok(data) if data
            .contacts
            .iter()
            .any(|record| record.identity_hex == identity_hex)
    )
}

/// Re-aim a known contact's ticket onto a line the peer just handed us
/// (the endpoint-line handover: the peer's current line arrives on every
/// completed exchange, and a peer who rotated their endpoint teaches the
/// new number to every contact on their first dial).
///
/// Only the ticket is written — the upsert keep-semantics preserve every
/// other stored field. `Ok(false)` means the store does not know the peer
/// (nothing written; e.g. a first sighting waits behind the invite gate),
/// which also covers an unbound store.
///
/// # Errors
///
/// - [`DirectoryError::InvalidRecord`] when the identity is missing.
/// - [`DirectoryError::Storage`] when the store fails.
pub fn refresh_known_ticket(
    store: &impl DirectoryStore,
    identity_hex: &str,
    ticket: &str,
) -> Result<bool, DirectoryError> {
    if !knows_identity(store, identity_hex) {
        return Ok(false);
    }
    let mut record = ContactRecord::empty(identity_hex);
    record.ticket = Some(ticket.to_string());
    store.upsert_contact(&record)?;
    Ok(true)
}

/// The contact gate's decision for an identified peer: known Contacts are
/// admitted without a prompt; a first sighting asks before adding (the
/// consent gate — the prompt itself stays with the UI).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Consent {
    /// Known Contact: proceed (no prompt).
    Admit,
    /// First sighting: the user must consent before any record is made.
    Seek,
}

/// The gate decision for `identity_hex` (reads through the port; an
/// unbound store is a first sighting).
#[must_use]
pub fn consent_for(store: &impl DirectoryStore, identity_hex: &str) -> Consent {
    if knows_identity(store, identity_hex) {
        Consent::Admit
    } else {
        Consent::Seek
    }
}

/// What the directory document holds, read tolerantly (missing pieces are
/// `None`/empty — the caller surfaces anomalies).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DirectoryData {
    /// The namestore document id (hex), when recorded.
    pub namestore_hex: Option<String>,
    /// The contact records, sorted by identity hex.
    pub contacts: Vec<ContactRecord>,
}

/// The address book's port: what the app drives to keep contacts.
///
/// Implemented in `galvanized-nsh` by the directory-document binding (the
/// adapter owning the sealed, synced doc). The reactive re-hydration and
/// the sync-side merge stay with the adapter (decision B: the substrate
/// stays beneath the domain) — the port carries the data operations only.
pub trait DirectoryStore {
    /// Read the current directory contents.
    ///
    /// Field-tolerant: missing pieces are `None`/empty — the caller
    /// surfaces anomalies.
    ///
    /// # Errors
    ///
    /// - [`DirectoryError::NotReady`] while the adapter has no bound
    ///   document.
    fn read(&self) -> Result<DirectoryData, DirectoryError>;

    /// Add or refresh a contact record. Fields the record leaves `None`
    /// are kept as stored (never erased); removing a caller means
    /// removing the record, not blanking its fields.
    ///
    /// # Errors
    ///
    /// - [`DirectoryError::InvalidRecord`] when the identity is missing.
    /// - [`DirectoryError::NotReady`] while the adapter has no bound
    ///   document.
    /// - [`DirectoryError::Storage`] when the store fails.
    fn upsert_contact(&self, record: &ContactRecord) -> Result<(), DirectoryError>;

    /// Remove a contact's record. A no-op when the identity is absent
    /// (idempotent — the Remove Contact flow calls it after revoking
    /// grants).
    ///
    /// # Errors
    ///
    /// - [`DirectoryError::InvalidRecord`] when the identity is missing.
    /// - [`DirectoryError::NotReady`] while the adapter has no bound
    ///   document.
    /// - [`DirectoryError::Storage`] when the store fails.
    fn remove_contact(&self, identity_hex: &str) -> Result<(), DirectoryError>;

    /// Replace one contact's pending-share entries in place. The record's
    /// other fields ride through unchanged; passing an empty list clears
    /// the entries.
    ///
    /// # Errors
    ///
    /// - [`DirectoryError::InvalidRecord`] when no record exists for the
    ///   identity.
    /// - [`DirectoryError::NotReady`] while the adapter has no bound
    ///   document.
    /// - [`DirectoryError::Storage`] when the store fails.
    fn set_pending_shares(
        &self,
        identity_hex: &str,
        shares: Vec<PendingShare>,
    ) -> Result<(), DirectoryError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDENTITY: &str = "abababababababababababababababababababababababababababababababab";
    const OTHER: &str = "cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd";

    /// A test-only in-memory adapter mirroring the directory adapter's
    /// semantics (keep-on-upsert, sorted reads, NotReady while unbound),
    /// so the port is drivable without automerge. Interior mutability via
    /// `RefCell` — single-threaded tests only.
    #[derive(Default)]
    struct FakeStore {
        data: std::cell::RefCell<Option<DirectoryData>>,
    }

    impl FakeStore {
        fn bound(data: DirectoryData) -> Self {
            Self {
                data: std::cell::RefCell::new(Some(data)),
            }
        }
    }

    impl DirectoryStore for FakeStore {
        fn read(&self) -> Result<DirectoryData, DirectoryError> {
            self.data.borrow().clone().ok_or(DirectoryError::NotReady)
        }

        fn upsert_contact(&self, record: &ContactRecord) -> Result<(), DirectoryError> {
            record.validate()?;
            let mut data_guard = self.data.borrow_mut();
            let data = data_guard.as_mut().ok_or(DirectoryError::NotReady)?;
            if let Some(existing) = data
                .contacts
                .iter_mut()
                .find(|known| known.identity_hex == record.identity_hex)
            {
                // Keep semantics: an incoming `None` leaves the stored
                // field untouched.
                if record.ticket.is_some() {
                    existing.ticket = record.ticket.clone();
                }
                if record.display_name.is_some() {
                    existing.display_name = record.display_name.clone();
                }
                if record.petname.is_some() {
                    existing.petname = record.petname.clone();
                }
                if record.phone.is_some() {
                    existing.phone = record.phone.clone();
                }
                if record.email.is_some() {
                    existing.email = record.email.clone();
                }
                if record.notes.is_some() {
                    existing.notes = record.notes.clone();
                }
                if record.pending_shares.is_some() {
                    existing.pending_shares = record.pending_shares.clone();
                }
            } else {
                data.contacts.push(record.clone());
            }
            data.contacts
                .sort_by(|a, b| a.identity_hex.cmp(&b.identity_hex));
            Ok(())
        }

        fn remove_contact(&self, identity_hex: &str) -> Result<(), DirectoryError> {
            validate_identity_hex(identity_hex)?;
            let mut data_guard = self.data.borrow_mut();
            let data = data_guard.as_mut().ok_or(DirectoryError::NotReady)?;
            data.contacts
                .retain(|known| known.identity_hex != identity_hex);
            Ok(())
        }

        fn set_pending_shares(
            &self,
            identity_hex: &str,
            shares: Vec<PendingShare>,
        ) -> Result<(), DirectoryError> {
            let mut data_guard = self.data.borrow_mut();
            let data = data_guard.as_mut().ok_or(DirectoryError::NotReady)?;
            let known = data
                .contacts
                .iter_mut()
                .find(|record| record.identity_hex == identity_hex)
                .ok_or_else(|| {
                    DirectoryError::InvalidRecord(format!("no record for identity {identity_hex}"))
                })?;
            known.pending_shares = Some(shares);
            Ok(())
        }
    }

    fn record_with(identity: &str, petname: &str, ticket: &str) -> ContactRecord {
        ContactRecord {
            identity_hex: identity.to_string(),
            ticket: Some(ticket.to_string()),
            display_name: None,
            petname: Some(petname.to_string()),
            phone: None,
            email: None,
            notes: None,
            pending_shares: None,
        }
    }

    #[test]
    fn empty_identity_rejected() {
        assert!(matches!(
            validate_identity_hex(""),
            Err(DirectoryError::InvalidRecord(_))
        ));
        validate_identity_hex(IDENTITY).expect("a populated identity is valid");
    }

    #[test]
    fn record_validate_carries_the_identity_invariant() {
        assert!(matches!(
            ContactRecord::empty("").validate(),
            Err(DirectoryError::InvalidRecord(_))
        ));
        ContactRecord::empty(IDENTITY)
            .validate()
            .expect("a populated record is valid");
    }

    #[test]
    fn pending_share_round_trips_over_json() {
        let share = PendingShare {
            invite_id: "invite-7".to_string(),
            doc_anchor: "automerge:5DoNotParseThisTestAnchor".to_string(),
            access: "edit".to_string(),
        };
        let encoded = serde_json::to_string(&share).expect("serialize");
        let decoded: PendingShare = serde_json::from_str(&encoded).expect("deserialize");
        assert_eq!(decoded, share);
    }

    #[test]
    fn default_snapshot_is_empty() {
        let data = DirectoryData::default();
        assert!(data.namestore_hex.is_none());
        assert!(data.contacts.is_empty());
    }

    #[test]
    fn knows_identity_reads_through_the_port() {
        let store = FakeStore::bound(DirectoryData {
            namestore_hex: None,
            contacts: vec![record_with(IDENTITY, "ann", "old")],
        });
        assert!(knows_identity(&store, IDENTITY));
        assert!(!knows_identity(&store, OTHER));
        assert!(!knows_identity(&FakeStore::default(), IDENTITY));
    }

    #[test]
    fn refresh_known_ticket_updates_only_the_ticket() {
        let store = FakeStore::bound(DirectoryData {
            namestore_hex: None,
            contacts: vec![record_with(IDENTITY, "ann", "old")],
        });
        let refreshed = refresh_known_ticket(&store, IDENTITY, "new").expect("refresh");
        assert!(refreshed);
        let known = store
            .data
            .borrow()
            .as_ref()
            .expect("bound")
            .contacts
            .first()
            .expect("record")
            .clone();
        assert_eq!(known.ticket.as_deref(), Some("new"));
        assert_eq!(known.petname.as_deref(), Some("ann"));
    }

    #[test]
    fn refresh_known_ticket_writes_nothing_when_unknown() {
        let store = FakeStore::bound(DirectoryData::default());
        let refreshed = refresh_known_ticket(&store, IDENTITY, "new").expect("refresh");
        assert!(!refreshed);
        assert!(
            store
                .data
                .borrow()
                .as_ref()
                .expect("bound")
                .contacts
                .is_empty()
        );
    }

    #[test]
    fn unbound_store_knows_nothing_and_reports_not_ready_on_writes() {
        let store = FakeStore::default();
        assert!(!knows_identity(&store, IDENTITY));
        let refreshed = refresh_known_ticket(&store, IDENTITY, "new").expect("reachable");
        assert!(
            !refreshed,
            "an unbound store is 'unknown' — not an error; the caller's stash semantics decide"
        );
        assert!(matches!(
            store.upsert_contact(&ContactRecord::empty(IDENTITY)),
            Err(DirectoryError::NotReady)
        ));
    }

    #[test]
    fn consent_gate_admits_known_and_seeks_unknown() {
        let store = FakeStore::bound(DirectoryData {
            namestore_hex: None,
            contacts: vec![record_with(IDENTITY, "ann", "old")],
        });
        assert_eq!(consent_for(&store, IDENTITY), Consent::Admit);
        assert_eq!(consent_for(&store, OTHER), Consent::Seek);
        assert_eq!(consent_for(&FakeStore::default(), IDENTITY), Consent::Seek);
    }
}
