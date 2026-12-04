//! Two-way binding between Automerge documents and NSH signals.
//!
//! # Architecture
//!
//! ```text
//! DocHandle  (shared Automerge doc + version signal)
//!   ├── DocView<T>        (typed: whole-struct, like serde)
//!   ├── DocView<PartialT>  (typed: partial struct — reads only its fields)
//!   └── JsonDocView        (dynamic: reads all fields at runtime)
//! ```
//!
//! **[`DocHandle`]** owns the `Automerge` doc and a version signal that
//! bumps on every write. Multiple views share one handle; when any view
//! writes, all views re-hydrate.
//!
//! **[`DocBinding`]** is the trait. Implement it for a type that holds a
//! `DocHandle` + signals and knows how to re-read the doc.
//!
//! **[`DocView<T>`]** is the typed view for `T: Hydrate + Reconcile`
//! (i.e. `#[derive(Hydrate, Reconcile)]`). Different struct types on the
//! same `DocHandle` read only their fields — partial hydration, like serde.
//!
//! **[`JsonDocView`]** is the dynamic view: reads all root-level keys and
//! values at runtime without knowing the schema. Powers the JSON editor.
//!
//! **[`AutomergeBinding<T>`]** is the original Phase-1 wrapper, kept for
//! backward compatibility. It now wraps a `DocView<T>`.

use std::sync::{Arc, Mutex};

use automerge::{Automerge, ObjId, ObjType, ReadDoc, Value, transaction::Transactable};
use autosurgeon::{Hydrate, Reconcile, hydrate, reconcile};
use nsh_core::prelude::*;

// ============================================================================
// DocHandle: the shared document
// ============================================================================

/// A shared handle to an Automerge document.
///
/// Multiple views ([`DocView`], [`JsonDocView`]) can read from and write
/// to the same doc through one `DocHandle`. Every write bumps a version
/// signal, so views that subscribe (via [`DocBinding::auto_rehydrate`])
/// re-hydrate automatically.
///
/// `Clone` (the doc is `Arc`-based), so it can be cloned into NSH closures.
#[derive(Clone)]
pub struct DocHandle {
    doc: Arc<Mutex<Automerge>>,
    version: Signal<u64>,
    /// Bumped only by [`replace_doc`](Self::replace_doc) (remote changes).
    /// [`DocView`] watches this instead of `version` so local writes
    /// don't trigger a re-hydrate (which would clobber the user's caret).
    remote_version: Signal<u64>,
    /// The automerge heads as of the last successful publish (delta-only
    /// publishing, ticket 004 item 2). Empty until the first publish, and
    /// reset by `replace_doc` (a fetched doc is a different history).
    published_heads: Signal<Vec<automerge::ChangeHash>>,
}

impl DocHandle {
    /// Create a handle with a fresh, empty Automerge document.
    #[must_use]
    pub fn new() -> Self {
        Self::from_doc(Automerge::new())
    }

    /// Create a handle from an existing Automerge document.
    #[must_use]
    pub fn from_doc(doc: Automerge) -> Self {
        Self {
            doc: Arc::new(Mutex::new(doc)),
            version: signal(0_u64),
            remote_version: signal(0_u64),
            published_heads: signal(Vec::new()),
        }
    }

    /// The version signal — subscribe to be notified of writes.
    #[must_use]
    pub fn version(&self) -> Signal<u64> {
        self.version
    }

    /// The remote version signal — bumped only by [`replace_doc`]( Self::replace_doc).
    /// [`DocView`] watches this to re-hydrate on remote changes
    /// without clobbering local edits.
    #[must_use]
    pub fn remote_version(&self) -> Signal<u64> {
        self.remote_version
    }

    /// The automerge heads as of the last successful publish. Empty when
    /// nothing has been published yet (fresh handle).
    #[must_use]
    pub fn published_heads(&self) -> Vec<automerge::ChangeHash> {
        self.published_heads.get()
    }

    /// Record that this document's current heads were published. Call only
    /// after a successful publish; on failure the pointer must stay put so
    /// the next publish retries the same delta.
    pub fn set_published_heads(&self, heads: Vec<automerge::ChangeHash>) {
        self.published_heads.set(heads);
    }

    /// Replace the internal Automerge doc with a new one (e.g. fetched
    /// from a remote peer). Bumps the version so all views
    /// re-hydrate.
    /// Replace the internal Automerge doc with a new one (used for the
    /// INITIAL materialization of a fetched document, when the local doc is
    /// empty). Bumps the version so all views re-hydrate.
    ///
    /// For subsequent remote updates, use [`merge_remote`](Self::merge_remote)
    /// instead: `replace_doc` wholesale-clobbers, so any write that landed
    /// while the fetch was in flight would be lost (the "undoes a
    /// keystroke" bug).
    pub fn replace_doc(&self, doc: Automerge) {
        {
            let mut old_doc = self.doc.lock().expect("doc mutex");
            *old_doc = doc;
        }
        self.remote_version.update(|v| *v += 1);
        // The replaced doc is a different history (the remote's); our
        // publish bookkeeping no longer describes it. Reset so the next
        // local edit publishes the full history under our signature
        // (publisher-authorized per the 006 materializer model).
        self.published_heads.set(Vec::new());
    }

    /// Merge a fetched document into the local doc with CRDT semantics —
    /// never a clobber. Returns `true` when the merge **added** changes,
    /// and only then bumps the remote version so views re-hydrate. Our own
    /// publish echo (the responder's heads of our own push) therefore
    /// merges as a no-op and does not disturb in-flight keystrokes.
    ///
    /// Leaves `published_heads` alone: the pointer still describes what we
    /// published, independent of what we merged.
    pub fn merge_remote(&self, remote: Automerge) -> bool {
        let mut remote = remote;
        let added = {
            let mut doc = self.doc.lock().expect("doc mutex");
            let before = doc.get_heads();
            // automerge's `merge` returns the post-merge heads, not the
            // added changes — detect the change by heads diff.
            let after = match doc.merge(&mut remote) {
                Ok(heads) => heads,
                Err(e) => {
                    tracing::warn!(error = %e, "merge_remote failed; keeping local doc");
                    return false;
                }
            };
            after != before
        };
        if !added {
            return false;
        }
        self.remote_version.update(|v| *v += 1);
        true
    }

    /// Read from the doc (no notification).
    pub fn read<R>(&self, f: impl FnOnce(&Automerge) -> R) -> R {
        let doc = self.doc.lock().expect("doc mutex");
        f(&*doc)
    }

    /// Write to the doc in a closure, then bump the version so all views
    /// re-hydrate. The closure receives `&mut Automerge`; it should open
    /// and commit its own transaction.
    pub fn write<R>(&self, f: impl FnOnce(&mut Automerge) -> R) -> R {
        let result = {
            let mut doc = self.doc.lock().expect("doc mutex");
            f(&mut *doc)
        };
        self.version.update(|v| *v += 1);
        result
    }
}

impl Default for DocHandle {
    fn default() -> Self {
        Self::new()
    }
}

/// A document bound to its keyhive id (hex; == sedimentree id): the pair
/// the app's special documents keep so republishing, merging, and head
/// routing know WHICH anchored document they are acting on (ticket 008
/// Q5-a).
#[derive(Clone)]
pub struct AnchoredDoc {
    /// The keyhive document id (hex; also the sedimentree id and the
    /// onomancy doc anchor payload).
    pub doc_hex: String,
    /// The local document handle.
    pub handle: DocHandle,
}

impl AnchoredDoc {
    /// Bind a handle to its id.
    #[must_use]
    pub fn new(doc_hex: String, handle: DocHandle) -> Self {
        Self { doc_hex, handle }
    }
}

// ============================================================================
// DocBinding: the trait
// ============================================================================

/// A reactive view onto an Automerge document.
///
/// Implementations hold a [`DocHandle`] and one or more signals, and
/// re-hydrate from the doc when it changes. Call [`auto_rehydrate`](Self::auto_rehydrate)
/// once after construction to set up automatic re-hydration: it subscribes
/// to the handle's version signal and calls [`rehydrate`](Self::rehydrate)
/// on every write.
///
/// # Multiple views on one document
///
/// ```text
/// let handle = DocHandle::new();
/// let title_view = DocView::<TitleData>::new(handle.clone());
/// let body_view  = DocView::<BodyData>::new(handle.clone());
/// let json_view  = JsonDocView::new(handle);
/// ```
///
/// When `title_view` writes, the version bumps, and `body_view` and
/// `json_view` both re-hydrate. Each reads only the fields its struct
/// declares — partial hydration, like serde.
pub trait DocBinding: Clone + 'static {
    /// The shared document handle.
    fn doc_handle(&self) -> &DocHandle;

    /// Re-read the document and update this view's signals.
    fn rehydrate(&self);

    /// Set up automatic re-hydration when the doc changes.
    /// Call once after construction, in the component's body.
    fn auto_rehydrate(&self) {
        let remote_version = self.doc_handle().remote_version();
        let this = self.clone();
        effect(move || {
            remote_version.get();
            this.rehydrate();
        });
    }
}

// ============================================================================
// DocView<T>: typed whole-struct view
// ============================================================================

/// A typed view of an Automerge document, for `T: Hydrate + Reconcile`.
///
/// The whole struct is hydrated from / reconciled into the doc root.
/// Use different struct types on the same [`DocHandle`] for partial views:
/// a struct with only `title` reads just the `title` field, like serde.
///
/// # Example
///
/// ```ignore
/// #[derive(Default, Clone, PartialEq, autosurgeon::Hydrate, autosurgeon::Reconcile)]
/// struct DocData { title: String, body: String }
///
/// let handle = DocHandle::new();
/// let view = DocView::<DocData>::new(handle);
/// view.update(|d| d.title = "Hello".to_string());
/// text(move || view.data().get().title)
/// ```
pub struct DocView<T>
where
    T: Hydrate + Reconcile + Clone + PartialEq + Default + 'static,
{
    handle: DocHandle,
    data: Signal<T>,
}

impl<T> DocView<T>
where
    T: Hydrate + Reconcile + Clone + PartialEq + Default + 'static,
{
    /// Create a typed view over `handle`. Performs an initial hydrate
    /// and sets up auto-rehydration.
    #[must_use]
    pub fn new(handle: DocHandle) -> Self {
        let data = signal(T::default());
        let view = Self { handle, data };
        view.rehydrate();
        view.auto_rehydrate();
        view
    }

    /// The signal holding the hydrated struct. Read in view bindings:
    /// `text(move || view.data().get().title)`.
    #[must_use]
    pub fn data(&self) -> Signal<T> {
        self.data
    }

    /// Apply a local edit: mutate the struct, then reconcile into the doc.
    /// Other views on the same handle are notified automatically.
    pub fn update(&self, f: impl FnOnce(&mut T)) {
        let mut new_value = self.data.get_untracked();
        f(&mut new_value);
        self.handle.write(|am| {
            let mut tx = am.transaction();
            let _ = reconcile(&mut tx, &new_value);
            let _ = tx.commit();
        });
        self.data.set(new_value);
    }
}

impl<T> Clone for DocView<T>
where
    T: Hydrate + Reconcile + Clone + PartialEq + Default + 'static,
{
    fn clone(&self) -> Self {
        Self {
            handle: self.handle.clone(),
            data: self.data,
        }
    }
}

impl<T> DocBinding for DocView<T>
where
    T: Hydrate + Reconcile + Clone + PartialEq + Default + 'static,
{
    fn doc_handle(&self) -> &DocHandle {
        &self.handle
    }
    fn rehydrate(&self) {
        let value = self
            .handle
            .read(|am| hydrate::<_, T>(am).unwrap_or_default());
        self.data.set(value);
    }
}

// ============================================================================
// JsonDocView: dynamic view (all fields at runtime)
// ============================================================================

/// A dynamic value read from an Automerge document at runtime.
#[derive(Clone, PartialEq)]
pub enum JsonValue {
    /// A string.
    Str(String),
    /// An integer.
    Int(i64),
    /// A boolean.
    Bool(bool),
    /// Null.
    Null,
    /// A nested map (not expanded in this POC).
    Object,
    /// A list or text (not expanded in this POC).
    Array,
}

impl JsonValue {
    /// A short type label for display.
    #[must_use]
    pub fn type_label(&self) -> &'static str {
        match self {
            Self::Str(_) => "string",
            Self::Int(_) => "int",
            Self::Bool(_) => "bool",
            Self::Null => "null",
            Self::Object => "object",
            Self::Array => "array",
        }
    }
}

/// One key-value entry in the dynamic JSON view.
#[derive(Clone, PartialEq)]
pub struct JsonEntry {
    /// The root-level key.
    pub key: String,
    /// The value at that key.
    pub value: JsonValue,
}

/// A dynamic view of an Automerge document as a JSON-like structure.
///
/// Reads all root-level keys and their values at runtime, without knowing
/// the schema in advance. Powers the JSON editor UI.
///
/// Writes go through [`set_string`](Self::set_string),
/// [`set_int`](Self::set_int), and [`delete`](Self::delete), which write
/// directly to the doc and bump the version so all views re-hydrate.
pub struct JsonDocView {
    handle: DocHandle,
    entries: Signal<Vec<JsonEntry>>,
}

impl JsonDocView {
    /// Create a dynamic view over `handle`.
    #[must_use]
    pub fn new(handle: DocHandle) -> Self {
        let entries = signal(Vec::new());
        let view = Self { handle, entries };
        view.rehydrate();
        view.auto_rehydrate();
        view
    }

    /// The signal holding the current entries. Read in view bindings.
    #[must_use]
    pub fn entries(&self) -> Signal<Vec<JsonEntry>> {
        self.entries
    }

    /// Set a root-level key to a string value.
    pub fn set_string(&self, key: &str, value: &str) {
        self.handle.write(|am| {
            let mut tx = am.transaction();
            let _ = tx.put(automerge::ROOT, key, value);
            let _ = tx.commit();
        });
    }

    /// Set a root-level key to an integer value.
    pub fn set_int(&self, key: &str, value: i64) {
        self.handle.write(|am| {
            let mut tx = am.transaction();
            let _ = tx.put(automerge::ROOT, key, value);
            let _ = tx.commit();
        });
    }

    /// Set a root-level key to a boolean value.
    pub fn set_bool(&self, key: &str, value: bool) {
        self.handle.write(|am| {
            let mut tx = am.transaction();
            let _ = tx.put(automerge::ROOT, key, value);
            let _ = tx.commit();
        });
    }

    /// Delete a root-level key.
    pub fn delete(&self, key: &str) {
        self.handle.write(|am| {
            let mut tx = am.transaction();
            let _ = tx.delete(automerge::ROOT, key);
            let _ = tx.commit();
        });
    }
}

impl Clone for JsonDocView {
    fn clone(&self) -> Self {
        Self {
            handle: self.handle.clone(),
            entries: self.entries,
        }
    }
}

impl DocBinding for JsonDocView {
    fn doc_handle(&self) -> &DocHandle {
        &self.handle
    }
    fn rehydrate(&self) {
        let entries = self.handle.read(|am| read_json_entries(am));
        self.entries.set(entries);
    }
}

/// Read the root map of an Automerge doc as a list of `JsonEntry`s.
fn read_json_entries(am: &Automerge) -> Vec<JsonEntry> {
    am.keys(automerge::ROOT)
        .filter_map(|key| {
            let (value, _obj_id): (Value, ObjId) = am.get(automerge::ROOT, &key).ok()??;
            let json_value = value_to_json(&value);
            Some(JsonEntry {
                key: key.to_string(),
                value: json_value,
            })
        })
        .collect()
}

/// Convert an automerge `Value` to a `JsonValue`.
fn value_to_json(value: &Value) -> JsonValue {
    match value {
        Value::Scalar(s) => match s.as_ref() {
            automerge::ScalarValue::Str(s) => JsonValue::Str(s.to_string()),
            automerge::ScalarValue::Int(i) => JsonValue::Int(*i),
            automerge::ScalarValue::Uint(u) => JsonValue::Int(*u as i64),
            automerge::ScalarValue::Boolean(b) => JsonValue::Bool(*b),
            automerge::ScalarValue::Null => JsonValue::Null,
            automerge::ScalarValue::Counter(_) => JsonValue::Str("(counter)".to_string()),
            automerge::ScalarValue::Timestamp(t) => JsonValue::Int(*t),
            automerge::ScalarValue::F64(f) => JsonValue::Int(*f as i64),
            automerge::ScalarValue::Bytes(_) => JsonValue::Str("(bytes)".to_string()),
            automerge::ScalarValue::Unknown { .. } => JsonValue::Null,
        },
        Value::Object(ObjType::Map | ObjType::Table) => JsonValue::Object,
        Value::Object(ObjType::List | ObjType::Text) => JsonValue::Array,
    }
}

// ============================================================================
// AutomergeBinding<T>: backward-compat wrapper (Phase 1 API)
// ============================================================================

/// The original Phase-1 binding, kept for backward compatibility.
/// Wraps a [`DocView<T>`] with its own [`DocHandle`].
pub struct AutomergeBinding<T>
where
    T: Hydrate + Reconcile + Clone + PartialEq + Default + 'static,
{
    view: DocView<T>,
}

impl<T: Hydrate + Clone + Reconcile + PartialEq + Default + 'static> AutomergeBinding<T> {
    #[must_use]
    pub fn new() -> Self {
        Self::from_doc(Automerge::new())
    }

    #[must_use]
    pub fn from_doc(doc: Automerge) -> Self {
        Self {
            view: DocView::new(DocHandle::from_doc(doc)),
        }
    }

    #[must_use]
    pub fn data(&self) -> Signal<T> {
        self.view.data()
    }

    pub fn update(&self, f: impl FnOnce(&mut T)) {
        self.view.update(f);
    }

    pub fn rehydrate(&self) {
        self.view.rehydrate();
    }

    pub fn modify_doc(&self, f: impl FnOnce(&mut Automerge)) {
        self.view.doc_handle().write(f);
    }
}

impl<T> Clone for AutomergeBinding<T>
where
    T: Hydrate + Reconcile + Clone + PartialEq + Default + 'static,
{
    fn clone(&self) -> Self {
        Self {
            view: self.view.clone(),
        }
    }
}

impl<T> Default for AutomergeBinding<T>
where
    T: Hydrate + Reconcile + Clone + PartialEq + Default + 'static,
{
    fn default() -> Self {
        Self::new()
    }
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use nsh_core::element::reactive::Runtime;

    use super::*;

    fn with_runtime<T>(f: impl FnOnce() -> T) -> T {
        let runtime = Runtime::default();
        let _guard = runtime.enter();
        Owner::detached().run(f)
    }

    #[derive(Clone, Default, PartialEq, autosurgeon::Hydrate, autosurgeon::Reconcile)]
    struct TestData {
        title: String,
        body: String,
    }

    #[test]
    fn doc_view_update_and_rehydrate() {
        with_runtime(|| {
            let handle = DocHandle::new();
            let view = DocView::<TestData>::new(handle);

            assert_eq!(view.data().get_untracked().title, "");

            view.update(|d| d.title = "Hello".to_string());
            assert_eq!(view.data().get_untracked().title, "Hello");
        });
    }

    #[test]
    fn merge_remote_applies_changes_and_bumps_remote_version() {
        with_runtime(|| {
            let local = DocHandle::new();
            let remote_doc = {
                let mut remote = Automerge::new();
                let mut tx = remote.transaction();
                let _ = tx.put(automerge::ROOT, "title", "from peer");
                tx.commit();
                remote
            };
            let remote_before = local.remote_version().get_untracked();

            let changed = local.merge_remote(remote_doc.clone());
            assert!(changed, "first merge adds changes");
            assert!(
                local.remote_version().get_untracked() > remote_before,
                "views re-hydrate after a real merge"
            );
            local.read(|am| {
                // The change is present in the local doc.
                assert!(!am.get_heads().is_empty());
            });

            // Merging the same data again is a no-op: no version bump, no
            // re-hydrate (the publish-echo case).
            let remote_after_1 = local.remote_version().get_untracked();
            let changed_again = local.merge_remote(remote_doc);
            assert!(!changed_again, "an echo merge adds nothing");
            assert_eq!(
                local.remote_version().get_untracked(),
                remote_after_1,
                "no re-hydrate on the echo"
            );
        });
    }

    #[test]
    fn merge_remote_preserves_in_flight_local_edits() {
        with_runtime(|| {
            let local = DocHandle::new();
            // Simulate: the user typed while a fetch was in flight.
            local.write(|am| {
                let mut tx = am.transaction();
                let _ = tx.put(automerge::ROOT, "title", "local keystroke");
                tx.commit();
            });
            // The fetched render predates the keystroke.
            let stale_remote = {
                let mut remote = Automerge::new();
                let mut tx = remote.transaction();
                let _ = tx.put(automerge::ROOT, "body", "from peer");
                tx.commit();
                remote
            };

            assert!(local.merge_remote(stale_remote), "remote change merges");
            local.read(|am| {
                let (value, _) = am
                    .get(automerge::ROOT, "title")
                    .expect("get succeeds")
                    .expect("local title exists");
                assert_eq!(
                    value,
                    automerge::Value::from("local keystroke"),
                    "the in-flight keystroke survived the merge"
                );
                let (value, _) = am
                    .get(automerge::ROOT, "body")
                    .expect("get succeeds")
                    .expect("remote body exists");
                assert_eq!(
                    value,
                    automerge::Value::from("from peer"),
                    "the remote change merged in"
                );
            });
        });
    }

    #[test]
    fn multiple_views_share_one_doc() {
        with_runtime(|| {
            let handle = DocHandle::new();

            // Two typed views with different partial structs.
            let title_view = DocView::<TestData>::new(handle.clone());
            // (In a real app, TitleOnly would have just `title`.)
            let json_view = JsonDocView::new(handle);

            // Write through the typed view.
            title_view.update(|d| {
                d.title = "Shared".to_string();
                d.body = "Body".to_string();
            });

            // Manually rehydrate the JSON view (in tests, the effect
            // from auto_rehydrate may not fire synchronously).
            json_view.rehydrate();

            // The JSON view sees the same data.
            let entries = json_view.entries().get_untracked();
            assert!(
                entries
                    .iter()
                    .any(|e| e.key == "title" && e.value == JsonValue::Str("Shared".to_string()))
            );
            assert!(
                entries
                    .iter()
                    .any(|e| e.key == "body" && e.value == JsonValue::Str("Body".to_string()))
            );
        });
    }

    #[test]
    fn json_view_set_and_delete() {
        with_runtime(|| {
            let handle = DocHandle::new();
            let view = JsonDocView::new(handle.clone());

            view.set_string("name", "Alice");
            view.set_int("age", 30);
            view.set_bool("admin", true);

            // Manually rehydrate (effects don't fire synchronously in tests).
            view.rehydrate();

            let entries = view.entries().get_untracked();
            assert_eq!(entries.len(), 3);

            view.delete("age");
            view.rehydrate();

            let entries = view.entries().get_untracked();
            assert_eq!(entries.len(), 2);
            assert!(entries.iter().all(|e| e.key != "age"));
        });
    }

    #[test]
    fn automerge_binding_still_works() {
        with_runtime(|| {
            let binding = AutomergeBinding::<TestData>::new();
            binding.update(|d| d.title = "Compat".to_string());
            assert_eq!(binding.data().get_untracked().title, "Compat");
        });
    }
}
