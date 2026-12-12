//! The notifications inbox: the durable home for invitations and similar
//! notifications, collected and viewed rather than one-shot alert dialogs.
//!
//! A real sealed Keyhive document like the directory document — owner-only
//! content keys, so it re-materializes from the durable blob store after
//! restart and syncs E2EE across the owner's devices by construction.
//! Producers write records; the alerts still fire (both — a record outlives
//! the dialog, which is what closes the missed-alert race). A record is
//! durable until explicitly deleted: unread entries show in the inbox
//! (newest first), read entries hide from it and are reviewable in the
//! archive view, and deletion is the only exit. Acting on a record marks it
//! read and keeps the outcome in its status.
//!
//! Schema (Automerge root map, key [`INBOX_KEY`]):
//!
//! ```text
//! "galvanized.inbox" → {
//!     "schema": 1,
//!     "records": {
//!         "<record id>": {
//!             "kind": "share-invite",        // data-driven string tag
//!             "payload": "<json>",           // the kind's payload shape
//!             "arrived_at": 1733900000000,   // unix millis
//!             "read": false,
//!             "status": "accepted",          // when acted on
//!         },
//!         ...
//!     },
//! }
//! ```

use automerge::{Automerge, ObjType, ReadDoc, transaction::Transactable};

use crate::doc_binding::AnchoredDoc;
use nsh_core::prelude::*;

/// The root key under which the inbox data lives. Contains `/`-free
/// punctuation so it never collides with an ordinary petname path.
pub const INBOX_KEY: &str = "galvanized.inbox";

/// The schema marker stored under the inbox map.
const SCHEMA: u64 = 1;

/// The share request's record kind (`crate::shares` producers).
pub const KIND_SHARE_INVITE: &str = "share-invite";

/// The contacts invitation's record kind (the contacts drain producers).
pub const KIND_CONTACT_INVITE: &str = "contact-invite";

/// One durable inbox record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InboxRecord {
    /// Unique record id (random hex at write time).
    pub id: String,
    /// The record kind's string tag — new kinds are additive tags with
    /// their payload shape, not new storage.
    pub kind: String,
    /// The kind's payload as JSON (`StoredShareInvite`, the contact
    /// invite's identity + ticket, and so on).
    pub payload: String,
    /// Unix millis when the record arrived (the inbox sorts on this).
    pub arrived_at: u64,
    /// Whether the user has seen it (an action marks it read).
    pub read: bool,
    /// The outcome, when acted on ("accepted" / "declined" and kin); the
    /// archive view shows what happened.
    pub status: Option<String>,
}

/// Why an inbox write failed.
#[derive(Debug, thiserror::Error)]
pub enum InboxError {
    /// The inbox document is not bound yet (boot has not minted or
    /// adopted it).
    #[error("the inbox document is not ready yet")]
    NotReady,
    /// An Automerge operation failed.
    #[error("automerge error: {0}")]
    Automerge(String),
    /// The record was malformed (e.g. no id or kind).
    #[error("invalid inbox record: {0}")]
    InvalidRecord(String),
}

/// The initial inbox document content.
pub fn initial_doc() -> Result<Automerge, InboxError> {
    let mut doc = Automerge::new();
    let mut tx = doc.transaction();
    let inbox = tx
        .put_object(automerge::ROOT, INBOX_KEY, ObjType::Map)
        .map_err(|e| InboxError::Automerge(e.to_string()))?;
    tx.put(&inbox, "schema", SCHEMA)
        .map_err(|e| InboxError::Automerge(e.to_string()))?;
    tx.put_object(&inbox, "records", ObjType::Map)
        .map_err(|e| InboxError::Automerge(e.to_string()))?;
    tx.commit();
    Ok(doc)
}

/// What the inbox document holds: the records, most recent first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InboxData {
    pub records: Vec<InboxRecord>,
}

/// Read the inbox records out of a document, unread-or-read alike (the
/// views filter), most recent first.
#[must_use]
pub fn read(doc: &Automerge) -> InboxData {
    let Ok(Some((automerge::Value::Object(_), inbox))) = doc.get(automerge::ROOT, INBOX_KEY) else {
        return InboxData::default();
    };
    let Ok(Some((_, records_obj))) = doc.get(&inbox, "records") else {
        return InboxData::default();
    };
    let mut records = Vec::new();
    for item in doc.map_range(&records_obj, ..) {
        let Ok(Some((_, record))) = doc.get(&records_obj, item.key.to_string()) else {
            continue;
        };
        let string_field = |key: &str| -> Option<String> {
            doc.get(&record, key)
                .ok()
                .flatten()
                .and_then(|(value, _)| match value {
                    automerge::Value::Scalar(s) => s.to_str().map(|s| s.to_owned()),
                    _ => None,
                })
        };
        let read_field = match doc.get(&record, "read").ok().flatten() {
            Some((automerge::Value::Scalar(s), _)) => s.to_bool().unwrap_or(false),
            _ => false,
        };
        let arrived_field = match doc.get(&record, "arrived_at").ok().flatten() {
            Some((automerge::Value::Scalar(s), _)) => s.to_u64().unwrap_or_default(),
            _ => 0,
        };
        let Some(id) = string_field("id") else {
            continue;
        };
        let Some(kind) = string_field("kind") else {
            continue;
        };
        records.push(InboxRecord {
            id,
            kind,
            payload: string_field("payload").unwrap_or_default(),
            arrived_at: arrived_field,
            read: read_field,
            status: string_field("status"),
        });
    }
    records.sort_by(|a, b| {
        b.arrived_at
            .cmp(&a.arrived_at)
            .then_with(|| a.id.cmp(&b.id))
    });
    InboxData { records }
}

/// Insert or replace one record by id on the inbox document.
pub fn upsert_record(doc: &mut Automerge, record: &InboxRecord) -> Result<(), InboxError> {
    if record.id.is_empty() || record.kind.is_empty() {
        return Err(InboxError::InvalidRecord(format!(
            "record {:?} is missing an id or kind",
            record.id
        )));
    }
    let inbox = match doc.get(automerge::ROOT, INBOX_KEY) {
        Ok(Some((automerge::Value::Object(_), inbox))) => inbox,
        _ => {
            return Err(InboxError::InvalidRecord(
                "document has no inbox map (not an inbox document?)".to_string(),
            ));
        }
    };
    let records = match doc.get(&inbox, "records") {
        Ok(Some((_, records))) => records,
        Ok(None) => {
            return Err(InboxError::InvalidRecord(
                "document has no records map".to_string(),
            ));
        }
        Err(_) => {
            return Err(InboxError::InvalidRecord(
                "document has no records map".to_string(),
            ));
        }
    };
    let mut tx = doc.transaction();
    let stored = match tx.get(&records, &record.id) {
        Ok(Some((automerge::Value::Object(_), stored))) => stored,
        _ => tx
            .put_object(&records, &record.id, ObjType::Map)
            .map_err(|e| InboxError::Automerge(e.to_string()))?,
    };
    tx.put(&stored, "id", record.id.as_str())
        .map_err(|e| InboxError::Automerge(e.to_string()))?;
    tx.put(&stored, "kind", record.kind.as_str())
        .map_err(|e| InboxError::Automerge(e.to_string()))?;
    tx.put(&stored, "payload", record.payload.as_str())
        .map_err(|e| InboxError::Automerge(e.to_string()))?;
    tx.put(&stored, "arrived_at", record.arrived_at)
        .map_err(|e| InboxError::Automerge(e.to_string()))?;
    tx.put(&stored, "read", record.read)
        .map_err(|e| InboxError::Automerge(e.to_string()))?;
    if let Some(status) = &record.status {
        tx.put(&stored, "status", status.as_str())
            .map_err(|e| InboxError::Automerge(e.to_string()))?;
    }
    tx.commit();
    Ok(())
}

/// Delete one record by id. A no-op when the id is absent (idempotent —
/// deletion is the only exit, so the second press is harmless).
pub fn remove_record(doc: &mut Automerge, id: &str) -> Result<(), InboxError> {
    if id.is_empty() {
        return Err(InboxError::InvalidRecord("record has no id".to_string()));
    }
    let inbox = match doc.get(automerge::ROOT, INBOX_KEY) {
        Ok(Some((automerge::Value::Object(_), inbox))) => inbox,
        _ => {
            return Err(InboxError::InvalidRecord(
                "document has no inbox map (not an inbox document?)".to_string(),
            ));
        }
    };
    let records = match doc.get(&inbox, "records") {
        Ok(Some((_, records))) => records,
        _ => return Ok(()),
    };
    if doc.get(&records, id).ok().flatten().is_none() {
        return Ok(());
    }
    let mut tx = doc.transaction();
    tx.delete(&records, id)
        .map_err(|e| InboxError::Automerge(e.to_string()))?;
    tx.commit();
    Ok(())
}

/// A binding between the synced inbox document and an NSH signal, mirroring
/// [`crate::directory::DirectoryBinding`]. The binding starts disowned; on
/// boot the app mints or adopts the inbox document and hands it over via
/// [`Self::set_doc`].
#[derive(Clone)]
pub struct InboxBinding {
    doc: Option<AnchoredDoc>,
    records: Signal<Vec<InboxRecord>>,
}

impl InboxBinding {
    /// Create a disowned binding around an existing signal.
    #[must_use]
    pub fn new(records: Signal<Vec<InboxRecord>>) -> Self {
        Self { doc: None, records }
    }

    /// The signal holding the current records, most recent first. All
    /// records ride it; the inbox view filters unread, the archive view
    /// filters read.
    #[must_use]
    pub fn records(&self) -> Signal<Vec<InboxRecord>> {
        self.records
    }

    /// The bound synced document, when the boot has minted or adopted it.
    #[must_use]
    pub fn doc(&self) -> Option<&AnchoredDoc> {
        self.doc.as_ref()
    }

    /// Bind (or re-bind) the synced inbox document and rehydrate the
    /// records signal from it.
    pub fn set_doc(&mut self, doc: AnchoredDoc) {
        self.doc = Some(doc);
        self.rehydrate();
    }

    /// Merge a remote update of the inbox document (CRDT merge, never a
    /// clobber) and rehydrate. A no-op (with a warning) while disowned.
    pub fn merge_remote(&mut self, remote: Automerge) {
        let Some(doc) = &self.doc else {
            tracing::warn!("inbox: remote update arrived before the document was bound; dropped");
            return;
        };
        if doc.handle.merge_remote(remote) {
            tracing::info!("inbox: merged remote change");
        }
        self.rehydrate();
    }

    /// Add (or replace by id) a record on the synced document, then
    /// rehydrate.
    pub fn add_record(&self, record: InboxRecord) -> Result<(), InboxError> {
        let doc = self.doc.as_ref().ok_or(InboxError::NotReady)?;
        doc.handle.write(|d| upsert_record(d, &record))?;
        self.rehydrate();
        Ok(())
    }

    /// Act on a record: mark it read and keep the outcome in its status
    /// (the record stays, viewable in the archive).
    pub fn act_on(&self, id: &str, status: &str) -> Result<(), InboxError> {
        let doc = self.doc.as_ref().ok_or(InboxError::NotReady)?;
        let mut record = doc
            .handle
            .read(read)
            .records
            .into_iter()
            .find(|record| record.id == id)
            .ok_or_else(|| InboxError::InvalidRecord(format!("no record {id} to act on")))?;
        record.read = true;
        record.status = Some(status.to_string());
        doc.handle.write(|d| upsert_record(d, &record))?;
        self.rehydrate();
        Ok(())
    }

    /// Delete a record outright (the only exit). A no-op when absent.
    pub fn delete(&self, id: &str) -> Result<(), InboxError> {
        let doc = self.doc.as_ref().ok_or(InboxError::NotReady)?;
        doc.handle.write(|d| remove_record(d, id))?;
        self.rehydrate();
        Ok(())
    }

    /// Re-read the document and push the records into the signal.
    fn rehydrate(&self) {
        let Some(doc) = &self.doc else { return };
        let records = doc.handle.read(read).records;
        self.records.set(records);
    }
}

/// A random record id (16 hex chars).
#[must_use]
pub fn new_record_id() -> String {
    use rand_0_8_5::{RngCore, rngs::OsRng};
    let mut bytes = [0u8; 8];
    OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::element::reactive::Runtime;

    fn record(id: &str, arrived: u64) -> InboxRecord {
        InboxRecord {
            id: id.to_string(),
            kind: KIND_SHARE_INVITE.to_string(),
            payload: format!(r#"{{"invite_id":"{id}"}}"#),
            arrived_at: arrived,
            read: false,
            status: None,
        }
    }

    #[test]
    fn initial_doc_round_trips_empty() {
        let doc = initial_doc().expect("initial doc");
        let data = read(&doc);
        assert!(data.records.is_empty());
    }

    #[test]
    fn records_round_trip_and_show_up_newest_first() {
        let mut doc = initial_doc().expect("initial doc");
        upsert_record(&mut doc, &record("older", 1_000)).expect("older record");
        upsert_record(&mut doc, &record("newer", 2_000)).expect("newer record");
        let data = read(&doc);
        assert_eq!(
            data.records
                .iter()
                .map(|r| r.id.as_str())
                .collect::<Vec<_>>(),
            vec!["newer", "older"],
            "the inbox sorts most recent first"
        );
    }

    #[test]
    fn acting_marks_read_and_keeps_the_status_and_the_record() {
        let doc = initial_doc().expect("initial doc");
        let runtime = Runtime::default();
        let _guard = runtime.enter();
        Owner::detached().run(|| {
            let mut binding = InboxBinding::new(signal(Vec::new()));
            binding.set_doc(crate::doc_binding::AnchoredDoc::new(
                "bb".repeat(32),
                crate::doc_binding::DocHandle::from_doc(doc),
            ));
            binding.add_record(record("one", 5_000)).expect("add");
            assert_eq!(binding.records().get().len(), 1);
            assert!(!binding.records().get()[0].read);
            // The unread filter (the inbox view's query): unacted records
            // only.
            assert_eq!(
                binding.records().get().iter().filter(|r| !r.read).count(),
                1,
            );
            binding.act_on("one", "accepted").expect("act");
            let stored = &binding.records().get()[0];
            assert!(stored.read, "acting marks the record read");
            assert_eq!(stored.status.as_deref(), Some("accepted"));
            // The record outlives the action — the archive view can show it.
            assert_eq!(binding.records().get().len(), 1);
            assert_eq!(
                binding.records().get().iter().filter(|r| !r.read).count(),
                0,
                "the acted record leaves the inbox view"
            );
            assert_eq!(
                binding.records().get().iter().filter(|r| r.read).count(),
                1,
                "the acted record shows in the archive view"
            );
        });
    }

    #[test]
    fn deletion_is_the_only_exit_and_is_idempotent() {
        let mut doc = initial_doc().expect("initial doc");
        upsert_record(&mut doc, &record("one", 5_000)).expect("add");
        let runtime = Runtime::default();
        let _guard = runtime.enter();
        Owner::detached().run(|| {
            let mut binding = InboxBinding::new(signal(Vec::new()));
            binding.set_doc(crate::doc_binding::AnchoredDoc::new(
                "bb".repeat(32),
                crate::doc_binding::DocHandle::from_doc(doc.clone()),
            ));
            assert_eq!(binding.records().get().len(), 1);
            binding.delete("one").expect("delete");
            assert!(binding.records().get().is_empty());
            // Idempotent: deleting again or an absent id changes nothing.
            binding.delete("one").expect("idempotent delete");
            binding.delete("absent").expect("absent delete is a no-op");
            assert!(binding.records().get().is_empty());
        });
    }

    #[test]
    fn writes_before_bound_are_not_ready() {
        let runtime = Runtime::default();
        let _guard = runtime.enter();
        Owner::detached().run(|| {
            let binding = InboxBinding::new(signal(Vec::new()));
            assert!(matches!(
                binding.add_record(record("one", 1)),
                Err(InboxError::NotReady)
            ));
        });
    }

    #[test]
    fn empty_records_are_rejected() {
        let mut doc = initial_doc().expect("initial doc");
        let mut blank = record("", 1);
        blank.kind = String::new();
        assert!(matches!(
            upsert_record(&mut doc, &blank),
            Err(InboxError::InvalidRecord(_))
        ));
    }

    #[test]
    fn an_ordinary_document_reads_as_empty() {
        let data = read(&Automerge::new());
        assert_eq!(data, InboxData::default());
    }
}
