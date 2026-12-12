//! The directory document: the durable home for the app's contact records
//! (ticket 008 Q5-a).
//!
//! A real sealed Keyhive document published through the same app-doc path
//! as ordinary documents — owner-only content keys (the CGKA group of one),
//! so it re-materializes locally from the durable blob store after restart
//! and syncs E2EE across the owner's devices by construction. It holds the
//! state that has no upstream plumbing today:
//!
//! - per-contact records: the identity hex, the peer's current **ticket**
//!   (`ConnectionCard`, re-aimed on every exchange and redial, ticket 003
//!   item C); an optional display name, petname, and the private contact
//!   **metadata** (phone/email/notes — the 2026-11-24 ruling keeps these
//!   away from peers; one owner-only doc does exactly that while syncing
//!   across the user's own devices).
//!
//! Schema (Automerge root map, key [`DIRECTORY_KEY`]):
//!
//! ```text
//! "galvanized.directory" → {
//!     "schema": 5,
//!     "namestore": "<doc-id hex>",
//!     "contacts": {
//!         "<identity hex>": {
//!             "ticket": "<the peer's ticket>",  // when a ticket arrived
//!             "name": "<display name>",          // when set
//!             "petname": "<petname>",            // when set
//!             "phone": "<phone>",                // when set
//!             "email": "<email>",                // when set
//!             "notes": "<notes>",                // when set
//!             "pending_shares": "<json array>",  // when undelivered shares exist
//!         },
//!         ...
//!     },
//! }
//! ```
//!
//! v4 adds the petname + metadata fields (v3 kept one ticket per contact
//! — the contact-card bytes no longer ride records; the contacts/0
//! protocol exchanges them live). v5 adds the pending-shares field: the
//! share requests this user saved but could not deliver yet, one entry
//! per request (`shares::PendingShare`); the dial sweep redelivers them
//! and clears the entries on success. `read` is field-tolerant: v3 / v4
//! documents adopt unchanged and the new fields hydrate as `None` / empty.

use automerge::{transaction::Transactable, Automerge, ObjType, ReadDoc};

use crate::doc_binding::AnchoredDoc;
use nsh_core::prelude::*;

/// The root key under which the directory data lives. Contains `/`-free
/// punctuation so it never collides with an ordinary petname path.
pub const DIRECTORY_KEY: &str = "galvanized.directory";

/// The schema marker stored under the directory map.
const SCHEMA: u64 = 5;

/// One share request saved for a contact, not delivered yet: the dial
/// sweep redelivers it and clears the entry on success. `access` carries
/// the granted level's wire tag (`shares::ACCESS_TAGS`, never `none`) and
/// `doc_anchor` the anchored document (`automerge:<bs58check>`) exactly
/// as the request frame does.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PendingShare {
    /// Idempotency id of the request frame this entry stands for.
    pub invite_id: String,
    /// The anchored document the frame invites the contact to hold.
    pub doc_anchor: String,
    /// The granted access level's wire tag.
    pub access: String,
}

/// One durable contact record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContactRecord {
    /// The contact's identity (Ed25519 verifying key, hex — the keyhive
    /// `IndividualId` the hive knows).
    pub identity_hex: String,
    /// The peer's ticket (the combined contact/connection card, base32 —
    /// `ConnectionCard` with their Keyhive ID + endpoint line): the last
    /// pasted ticket, or the line their exchange/redial delivered (ticket
    /// 003 item C — every introduction now trades lines symmetrically).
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
    /// the caller does not set explicitly (ticket 003/002 upsert semantics).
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
}

/// Why a directory write failed.
#[derive(Debug, thiserror::Error)]
pub enum DirectoryError {
    /// The directory document is not bound yet (boot has not minted or
    /// adopted it).
    #[error("the directory document is not ready yet")]
    NotReady,
    /// An Automerge operation failed.
    #[error("automerge error: {0}")]
    Automerge(String),
    /// The record was malformed (e.g. no identity).
    #[error("invalid contact record: {0}")]
    InvalidRecord(String),
}

/// The initial directory document content, bound to `namestore_hex`. The
/// namestore anchor lives here so the app keeps ONE pointer record (the
/// vault carries both anchors; the directory repeats its own namestore for
/// redundancy when the vault is unavailable).
pub fn initial_doc(namestore_hex: &str) -> Result<Automerge, DirectoryError> {
    let mut doc = Automerge::new();
    let mut tx = doc.transaction();
    let directory = tx
        .put_object(automerge::ROOT, DIRECTORY_KEY, ObjType::Map)
        .map_err(|e| DirectoryError::Automerge(e.to_string()))?;
    tx.put(&directory, "schema", SCHEMA)
        .map_err(|e| DirectoryError::Automerge(e.to_string()))?;
    tx.put(&directory, "namestore", namestore_hex)
        .map_err(|e| DirectoryError::Automerge(e.to_string()))?;
    tx.put_object(&directory, "contacts", ObjType::Map)
        .map_err(|e| DirectoryError::Automerge(e.to_string()))?;
    tx.commit();
    Ok(doc)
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

/// Read the directory data out of a document.
#[must_use]
pub fn read(doc: &Automerge) -> DirectoryData {
    let Ok(Some((automerge::Value::Object(_), directory))) =
        doc.get(automerge::ROOT, DIRECTORY_KEY)
    else {
        return DirectoryData::default();
    };
    let namestore_hex = doc
        .get(&directory, "namestore")
        .ok()
        .flatten()
        .and_then(|(value, _)| match value {
            automerge::Value::Scalar(s) => s.to_str().map(str::to_owned),
            _ => None,
        });
    let Ok(Some((automerge::Value::Object(_), contacts_obj))) = doc.get(&directory, "contacts")
    else {
        return DirectoryData {
            namestore_hex,
            contacts: Vec::new(),
        };
    };
    let mut contacts = Vec::new();
    for item in doc.map_range(&contacts_obj, ..) {
        let identity_hex = item.key.to_string();
        let Ok(Some((automerge::Value::Object(_), contact))) =
            doc.get(&contacts_obj, item.key.to_string())
        else {
            continue;
        };
        let field = |key: &str| -> Option<String> {
            doc.get(&contact, key)
                .ok()
                .flatten()
                .and_then(|(value, _)| match value {
                    automerge::Value::Scalar(s) => s.to_str().map(|s| s.to_owned()),
                    _ => None,
                })
        };
        let pending_shares = field("pending_shares")
            .and_then(|json| {
                serde_json::from_str::<Vec<PendingShare>>(&json)
                    .map_err(|e| {
                        tracing::debug!(error = %e, "directory: unreadable pending-shares field treated as empty")
                    })
                    .ok()
            });
        contacts.push(ContactRecord {
            identity_hex,
            ticket: field("ticket"),
            display_name: field("name"),
            petname: field("petname"),
            phone: field("phone"),
            email: field("email"),
            notes: field("notes"),
            pending_shares,
        });
    }
    contacts.sort_by(|a, b| a.identity_hex.cmp(&b.identity_hex));
    DirectoryData {
        namestore_hex,
        contacts,
    }
}

/// Upsert a contact record on the directory document. The upsert keeps
/// previously known fields the new record does not carry (e.g. a stored
/// connection card survives re-adding the contact from a plain contact
/// card).
pub fn upsert_contact(doc: &mut Automerge, record: &ContactRecord) -> Result<(), DirectoryError> {
    if record.identity_hex.is_empty() {
        return Err(DirectoryError::InvalidRecord(
            "contact record has no identity".to_string(),
        ));
    }
    let directory = match doc.get(automerge::ROOT, DIRECTORY_KEY) {
        Ok(Some((automerge::Value::Object(_), directory))) => directory,
        _ => {
            return Err(DirectoryError::InvalidRecord(
                "document has no directory map (not a directory document?)".to_string(),
            ));
        }
    };
    let contacts = match doc.get(&directory, "contacts") {
        Ok(Some((automerge::Value::Object(_), contacts))) => contacts,
        _ => {
            let mut tx = doc.transaction();
            let contacts = tx
                .put_object(&directory, "contacts", ObjType::Map)
                .map_err(|e| DirectoryError::Automerge(e.to_string()))?;
            tx.commit();
            contacts
        }
    };
    let mut tx = doc.transaction();
    let contact = match tx.get(&contacts, &record.identity_hex) {
        Ok(Some((automerge::Value::Object(_), contact))) => contact,
        _ => tx
            .put_object(&contacts, &record.identity_hex, ObjType::Map)
            .map_err(|e| DirectoryError::Automerge(e.to_string()))?,
    };
    if let Some(ticket) = &record.ticket {
        tx.put(&contact, "ticket", ticket)
            .map_err(|e| DirectoryError::Automerge(e.to_string()))?;
    }
    if let Some(name) = &record.display_name {
        tx.put(&contact, "name", name)
            .map_err(|e| DirectoryError::Automerge(e.to_string()))?;
    }
    if let Some(petname) = &record.petname {
        tx.put(&contact, "petname", petname)
            .map_err(|e| DirectoryError::Automerge(e.to_string()))?;
    }
    if let Some(phone) = &record.phone {
        tx.put(&contact, "phone", phone)
            .map_err(|e| DirectoryError::Automerge(e.to_string()))?;
    }
    if let Some(email) = &record.email {
        tx.put(&contact, "email", email)
            .map_err(|e| DirectoryError::Automerge(e.to_string()))?;
    }
    if let Some(notes) = &record.notes {
        tx.put(&contact, "notes", notes)
            .map_err(|e| DirectoryError::Automerge(e.to_string()))?;
    }
    // The pending-shares list rides one JSON scalar: single-writer
    // last-write-wins keeps the upsert-keep semantics trivial (`None` =
    // untouched), and entries are only ever written by this user's own
    // share-save / dial-delivery flows.
    if let Some(pending) = &record.pending_shares {
        let json =
            serde_json::to_string(pending).map_err(|e| DirectoryError::Automerge(e.to_string()))?;
        tx.put(&contact, "pending_shares", json)
            .map_err(|e| DirectoryError::Automerge(e.to_string()))?;
    }
    tx.commit();
    Ok(())
}

/// Delete a contact's record from the directory map. A no-op when the
/// identity is absent (idempotent removal — the Remove Contact flow calls
/// it after revoking grants).
pub fn remove_contact(doc: &mut Automerge, identity_hex: &str) -> Result<(), DirectoryError> {
    if identity_hex.is_empty() {
        return Err(DirectoryError::InvalidRecord(
            "contact record has no identity".to_string(),
        ));
    }
    let directory = match doc.get(automerge::ROOT, DIRECTORY_KEY) {
        Ok(Some((automerge::Value::Object(_), directory))) => directory,
        _ => {
            return Err(DirectoryError::InvalidRecord(
                "document has no directory map (not a directory document?)".to_string(),
            ));
        }
    };
    let contacts = match doc.get(&directory, "contacts") {
        Ok(Some((automerge::Value::Object(_), contacts))) => contacts,
        _ => return Ok(()),
    };
    if doc.get(&contacts, identity_hex).ok().flatten().is_none() {
        return Ok(());
    }
    let mut tx = doc.transaction();
    tx.delete(&contacts, identity_hex)
        .map_err(|e| DirectoryError::Automerge(e.to_string()))?;
    tx.commit();
    Ok(())
}

/// A binding between the synced directory document and an NSH signal
/// (ticket 008 Q5-a), mirroring [`crate::onomancy::NameStoreBinding`].
/// The binding starts disowned; on boot the app mints or adopts the
/// directory document and hands it over via [`Self::set_doc`].
#[derive(Clone)]
pub struct DirectoryBinding {
    doc: Option<AnchoredDoc>,
    contacts: Signal<Vec<ContactRecord>>,
}

impl DirectoryBinding {
    /// Create a disowned binding around an existing signal.
    #[must_use]
    pub fn new(contacts: Signal<Vec<ContactRecord>>) -> Self {
        Self {
            doc: None,
            contacts,
        }
    }

    /// The signal holding the current contact records.
    #[must_use]
    pub fn contacts(&self) -> Signal<Vec<ContactRecord>> {
        self.contacts
    }

    /// The bound synced document, when the boot has minted or adopted it.
    #[must_use]
    pub fn doc(&self) -> Option<&AnchoredDoc> {
        self.doc.as_ref()
    }

    /// Bind (or re-bind) the synced directory document and rehydrate the
    /// contacts signal from it.
    pub fn set_doc(&mut self, doc: AnchoredDoc) {
        self.doc = Some(doc);
        self.rehydrate();
    }

    /// Merge a remote update of the directory document (CRDT merge, never a
    /// clobber) and rehydrate. A no-op (with a warning) while disowned.
    pub fn merge_remote(&mut self, remote: Automerge) {
        let Some(doc) = &self.doc else {
            tracing::warn!(
                "directory: remote update arrived before the document was bound; dropped"
            );
            return;
        };
        if doc.handle.merge_remote(remote) {
            tracing::info!("directory: merged remote change");
        }
        self.rehydrate();
    }

    /// Add (or refresh, keeping unknown-fields-intact) a contact record on
    /// the synced document, then rehydrate.
    pub fn add_contact(&self, record: ContactRecord) -> Result<(), DirectoryError> {
        let doc = self.doc.as_ref().ok_or(DirectoryError::NotReady)?;
        doc.handle
            .write(|d| upsert_contact(d, &record))
            .map_err(|e| e)?;
        self.rehydrate();
        Ok(())
    }

    /// Remove a contact's record from the synced document, then rehydrate.
    /// A no-op (Ok) when the identity is absent.
    pub fn remove_contact(&self, identity_hex: &str) -> Result<(), DirectoryError> {
        let doc = self.doc.as_ref().ok_or(DirectoryError::NotReady)?;
        doc.handle
            .write(|d| crate::directory::remove_contact(d, identity_hex))?;
        self.rehydrate();
        Ok(())
    }

    /// Replaces one contact's pending-share entries in place. The record's
    /// other fields ride through unchanged (read-modify-write on the same
    /// document): passing an empty list clears the entries (delivery
    /// succeeded) and a non-empty list is the sweep's redelivery state
    /// after saving shares the contact could not receive yet.
    pub fn set_pending_shares(
        &self,
        identity_hex: &str,
        shares: Vec<PendingShare>,
    ) -> Result<(), DirectoryError> {
        let mut record = self
            .doc
            .as_ref()
            .ok_or(DirectoryError::NotReady)?
            .handle
            .read(read)
            .contacts
            .into_iter()
            .find(|record| record.identity_hex == identity_hex)
            .ok_or(DirectoryError::InvalidRecord(format!(
                "no record for identity {identity_hex}"
            )))?;
        record.pending_shares = Some(shares);
        self.add_contact(record)
    }

    /// Re-read the document and push the contact records into the signal.
    fn rehydrate(&self) {
        let Some(doc) = &self.doc else { return };
        let contacts = doc.handle.read(read).contacts;
        self.contacts.set(contacts);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::element::reactive::Runtime;

    fn record(identity: &str) -> ContactRecord {
        ContactRecord {
            identity_hex: identity.to_string(),
            ticket: None,
            display_name: None,
            petname: None,
            phone: None,
            email: None,
            notes: None,
            pending_shares: None,
        }
    }

    fn pending(invite: &str) -> PendingShare {
        PendingShare {
            invite_id: invite.to_string(),
            doc_anchor: "automerge:5DoNotParseThisTestAnchor".to_string(),
            access: "edit".to_string(),
        }
    }

    #[test]
    fn pending_shares_round_trip_and_keep_on_other_refreshes() {
        let runtime = Runtime::default();
        let _guard = runtime.enter();
        Owner::detached().run(|| {
            let doc = initial_doc(&"aa".repeat(32)).expect("initial doc");
            let records = signal(Vec::new());
            let mut binding = DirectoryBinding::new(records);
            binding.set_doc(AnchoredDoc::new(
                "bb".repeat(32),
                crate::doc_binding::DocHandle::from_doc(doc),
            ));
            let identity = "cc".repeat(32);
            binding.add_contact(record(&identity)).expect("add record");

            // Recording two undelivered requests, then reading them back.
            binding
                .set_pending_shares(&identity, vec![pending("one"), pending("two")])
                .expect("set pending");
            let stored = &binding.contacts().get()[0];
            assert_eq!(
                stored.pending_shares.as_deref(),
                Some(&[pending("one"), pending("two")][..])
            );

            // A ticket refresh (an empty record upsert) must not touch the
            // stored entries: the keep semantics of every other field.
            let mut refresh = record(&identity);
            refresh.ticket = Some("EP ticket".to_string());
            binding.add_contact(refresh).expect("refresh");
            let stored = &binding.contacts().get()[0];
            assert_eq!(stored.ticket.as_deref(), Some("EP ticket"));
            assert_eq!(
                stored.pending_shares.as_deref(),
                Some(&[pending("one"), pending("two")][..])
            );

            // Delivery success clears the list.
            binding
                .set_pending_shares(&identity, Vec::new())
                .expect("clear pending");
            let stored = &binding.contacts().get()[0];
            assert_eq!(stored.pending_shares.as_deref(), Some(&[][..]));
        });
    }

    #[test]
    fn a_document_without_pending_shares_reads_tolerantly() {
        // A directory document minted before the pending-shares field,
        // plus a record whose field is corrupt, both read without error.
        let mut doc = initial_doc(&"aa".repeat(32)).expect("initial doc");
        let (_, directory) = doc
            .get(automerge::ROOT, DIRECTORY_KEY)
            .ok()
            .flatten()
            .expect("directory map present");
        let (_, contacts) = doc
            .get(&directory, "contacts")
            .ok()
            .flatten()
            .expect("contacts map present");
        let mut tx = doc.transaction();
        let contact = tx
            .put_object(&contacts, "cc".repeat(32), ObjType::Map)
            .expect("contact map");
        tx.put(&contact, "pending_shares", "definitely not json")
            .expect("corrupt field stored");
        tx.commit();

        let data = read(&doc);
        assert_eq!(data.contacts.len(), 1);
        assert!(data.contacts[0].pending_shares.is_none());
    }

    #[test]
    fn initial_doc_round_trip() {
        let doc = initial_doc(&"aa".repeat(32)).expect("initial doc");
        let data = read(&doc);
        assert_eq!(
            data.namestore_hex.as_deref(),
            Some("aa".repeat(32).as_str()),
            "the namestore pointer is recorded"
        );
        assert!(data.contacts.is_empty());
    }

    #[test]
    fn contacts_upsert_and_keep_unknown_fields() {
        let runtime = Runtime::default();
        let _guard = runtime.enter();
        Owner::detached().run(|| {
            let doc = initial_doc(&"aa".repeat(32)).expect("initial doc");
            let records = signal(Vec::new());
            let mut binding = DirectoryBinding::new(records);
            binding.set_doc(AnchoredDoc::new(
                "bb".repeat(32),
                crate::doc_binding::DocHandle::from_doc(doc),
            ));

            // Add a contact, then re-add it with only a fresh ticket: the
            // stored display name must survive (upsert semantics).
            let mut first = record("cc".repeat(32).as_str());
            first.display_name = Some("alice".to_string());
            binding.add_contact(first).expect("add contact");
            assert_eq!(binding.contacts().get().len(), 1);

            let mut second = record("cc".repeat(32).as_str());
            second.ticket = Some("EP ticket".to_string());
            binding.add_contact(second).expect("update contact");

            let stored = &binding.contacts().get()[0];
            assert_eq!(
                stored.display_name.as_deref(),
                Some("alice"),
                "the earlier field survives the upsert"
            );
            assert_eq!(stored.ticket.as_deref(), Some("EP ticket"));
        });
    }

    #[test]
    fn petname_and_metadata_fields_round_trip_and_keep() {
        let runtime = Runtime::default();
        let _guard = runtime.enter();
        Owner::detached().run(|| {
            let doc = initial_doc(&"aa".repeat(32)).expect("initial doc");
            let records = signal(Vec::new());
            let mut binding = DirectoryBinding::new(records);
            binding.set_doc(AnchoredDoc::new(
                "bb".repeat(32),
                crate::doc_binding::DocHandle::from_doc(doc),
            ));

            // Full v4 record: petname + metadata all round-trip.
            let full = ContactRecord {
                petname: Some("alice".to_string()),
                phone: Some("555 0100".to_string()),
                email: Some("alice@localhost".to_string()),
                notes: Some("met her at the relay".to_string()),
                ..record("cc".repeat(32).as_str())
            };
            binding.add_contact(full).expect("add full record");
            let stored = binding.contacts().get()[0].clone();
            assert_eq!(stored.petname.as_deref(), Some("alice"));
            assert_eq!(stored.phone.as_deref(), Some("555 0100"));
            assert_eq!(stored.email.as_deref(), Some("alice@localhost"));
            assert_eq!(stored.notes.as_deref(), Some("met her at the relay"));

            // A ticket-only refresh keeps petname + metadata (upsert
            // semantics: None means untouched).
            let mut refresh = record("cc".repeat(32).as_str());
            refresh.ticket = Some("fresh ticket".to_string());
            binding.add_contact(refresh).expect("refresh");
            let stored = binding.contacts().get()[0].clone();
            assert_eq!(stored.ticket.as_deref(), Some("fresh ticket"));
            assert_eq!(stored.petname.as_deref(), Some("alice"));
            assert_eq!(stored.phone.as_deref(), Some("555 0100"));
            assert_eq!(stored.notes.as_deref(), Some("met her at the relay"));

            // A v3-era document (no petname/metadata keys) reads with the
            // fields as None.
            let legacy = read(&initial_doc(&"aa".repeat(32)).expect("doc"));
            assert!(legacy.contacts.is_empty());
        });
    }

    #[test]
    fn add_contact_before_bound_is_not_ready() {
        let runtime = Runtime::default();
        let _guard = runtime.enter();
        Owner::detached().run(|| {
            let binding = DirectoryBinding::new(signal(Vec::new()));
            let err = binding
                .add_contact(record(&"cc".repeat(32)))
                .expect_err("disowned");
            assert!(matches!(err, DirectoryError::NotReady));
        });
    }

    #[test]
    fn remove_contact_drops_the_record_and_is_idempotent() {
        let runtime = Runtime::default();
        let _guard = runtime.enter();
        Owner::detached().run(|| {
            let doc = initial_doc(&"aa".repeat(32)).expect("initial doc");
            let records = signal(Vec::new());
            let mut binding = DirectoryBinding::new(records);
            binding.set_doc(AnchoredDoc::new(
                "bb".repeat(32),
                crate::doc_binding::DocHandle::from_doc(doc),
            ));
            let identity = "cc".repeat(32);
            let mut full = ContactRecord::empty(identity.clone());
            full.petname = Some("alice".to_string());
            full.notes = Some("before removal".to_string());
            binding.add_contact(full).expect("add");
            assert_eq!(binding.contacts().get().len(), 1);

            // Removal drops the record (and its petname/metadata with it).
            binding.remove_contact(&identity).expect("remove");
            assert!(binding.contacts().get().is_empty());

            // Idempotent: removing an absent identity is Ok, and a fresh
            // record for the same identity works.
            binding
                .remove_contact(&identity)
                .expect("idempotent remove");
            binding
                .add_contact(ContactRecord::empty(identity))
                .expect("re-add after removal");
            assert_eq!(binding.contacts().get().len(), 1);
        });
    }

    #[test]
    fn read_tolerates_an_ordinary_document() {
        // A doc without the directory key reads as empty data.
        let data = read(&Automerge::new());
        assert_eq!(data, DirectoryData::default());
    }

    #[test]
    fn invalid_records_are_rejected() {
        // A record with no identity is refused.
        let mut doc = initial_doc(&"aa".repeat(32)).expect("initial doc");
        assert!(matches!(
            upsert_contact(&mut doc, &record("")),
            Err(DirectoryError::InvalidRecord(_))
        ));
        // So is a document with no directory map.
        let mut plain = Automerge::new();
        assert!(matches!(
            upsert_contact(&mut plain, &record("cc".repeat(32).as_str())),
            Err(DirectoryError::InvalidRecord(_))
        ));
    }
}
