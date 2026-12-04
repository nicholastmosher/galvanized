//! The directory document: the durable home for the app's contact records
//! (ticket 008 Q5-a).
//!
//! A real sealed Keyhive document published through the same app-doc path
//! as ordinary documents — owner-only content keys (the CGKA group of one),
//! so it re-materializes locally from the durable blob store after restart
//! and syncs E2EE across the owner's devices by construction. It holds the
//! state that has no upstream plumbing today:
//!
//! - per-contact records: the identity hex, the contact **card bytes** the
//!   peer sent, and the full **connection card** encoding (for re-dial);
//! - an optional display name per contact.
//!
//! Schema (Automerge root map, key [`DIRECTORY_KEY`]):
//!
//! ```text
//! "galvanized.directory" → {
//!     "schema": 2,
//!     "contacts": {
//!         "<identity hex>": {
//!             "contactCard": "<contact card hex>",   // when known
//!             "connectionCard": "<ConnectionCard>",  // when dialed
//!             "name": "<display name>",              // when set
//!         },
//!         ...
//!     },
//! }
//! ```

use automerge::{Automerge, ObjType, ReadDoc, transaction::Transactable};

use crate::doc_binding::AnchoredDoc;
use nsh_core::prelude::*;

/// The root key under which the directory data lives. Contains `/`-free
/// punctuation so it never collides with an ordinary petname path.
pub const DIRECTORY_KEY: &str = "galvanized.directory";

/// The schema marker stored under the directory map.
const SCHEMA: u64 = 2;

/// One durable contact record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContactRecord {
    /// The contact's identity (Ed25519 verifying key, hex — the keyhive
    /// `IndividualId` the hive knows).
    pub identity_hex: String,
    /// The contact card hex the peer shared, when known.
    pub contact_card_hex: Option<String>,
    /// The full `ConnectionCard` encoding for them (endpoints + contact
    /// card) — the re-dial affordance — when one has been exchanged.
    pub connection_card: Option<String>,
    /// An optional display name.
    pub display_name: Option<String>,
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
    tx.put_object(directory, "contacts", ObjType::Map)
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
        contacts.push(ContactRecord {
            identity_hex,
            contact_card_hex: field("contactCard"),
            connection_card: field("connectionCard"),
            display_name: field("name"),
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
    if let Some(card) = &record.contact_card_hex {
        tx.put(&contact, "contactCard", card)
            .map_err(|e| DirectoryError::Automerge(e.to_string()))?;
    }
    if let Some(card) = &record.connection_card {
        tx.put(&contact, "connectionCard", card)
            .map_err(|e| DirectoryError::Automerge(e.to_string()))?;
    }
    if let Some(name) = &record.display_name {
        tx.put(&contact, "name", name)
            .map_err(|e| DirectoryError::Automerge(e.to_string()))?;
    }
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
            contact_card_hex: None,
            connection_card: None,
            display_name: None,
        }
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

            // Add a contact, then re-add it with only a connection card:
            // the stored contact card must survive (upsert semantics).
            let mut first = record(&"cc".repeat(32));
            first.contact_card_hex = Some("contact-card-hex".to_string());
            binding.add_contact(first).expect("add contact");
            assert_eq!(binding.contacts().get().len(), 1);

            let mut second = record(&"cc".repeat(32));
            second.connection_card = Some("EP card".to_string());
            binding.add_contact(second).expect("update contact");

            let stored = &binding.contacts().get()[0];
            assert_eq!(
                stored.contact_card_hex.as_deref(),
                Some("contact-card-hex"),
                "the earlier field survives the upsert"
            );
            assert_eq!(stored.connection_card.as_deref(), Some("EP card"));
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
