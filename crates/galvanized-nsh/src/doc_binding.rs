//! Two-way binding between an Automerge document and NSH signals.
//!
//! This is the NSH-native adaptation of `plugin-form`'s `HydrateAs` /
//! `ReconcileAs` pattern. Instead of GPUI entities with trait-based bindings,
//! it uses NSH's signal system: the document state lives in a [`Signal<T>`],
//! local edits reconcile into the Automerge doc, and [`AutomergeBinding::rehydrate`]
//! pushes doc state back into the signal (for remote changes or manual refresh).
//!
//! For a local-only prototype this uses [`Arc<Mutex<Automerge>>`] directly. When
//! samod's `DocHandle` is plugged in, the `with_document` / `changes()` API maps
//! directly onto this shape — the `DocHandle` already wraps `Arc<Mutex<...>>`
//! and provides the same synchronous `with_document` closure.

use std::sync::{Arc, Mutex};

use automerge::Automerge;
use autosurgeon::{Hydrate, Reconcile, hydrate, reconcile};
use nsh_core::prelude::*;

/// A two-way binding between an Automerge document and an NSH signal.
///
/// The signal ([`AutomergeBinding::data`]) holds the hydrated document state.
/// Local edits go through [`AutomergeBinding::update`], which mutates the
/// value, reconciles it into the doc in a transaction, and updates the signal.
/// [`AutomergeBinding::rehydrate`] reads the doc and pushes the state back into
/// the signal — for simulating remote changes or refreshing after external doc
/// modifications.
///
/// `T` must implement [`autosurgeon::Hydrate`] + [`autosurgeon::Reconcile`]
/// (so it can be read from and written to an Automerge doc) and `Clone +
/// PartialEq` (so it can live in a [`Signal`]).
///
/// # Thread model
///
/// The `Automerge` doc is guarded by a [`Mutex`]. `update` and `rehydrate`
/// lock it briefly on the engine thread — microseconds for a small document.
/// For a large document, the reconcile can move to a background task (see
/// `plugin-form`'s notes on the value-based binding shape), but the signal
/// update stays on the engine thread.
pub struct AutomergeBinding<T: Hydrate + Reconcile + Clone + PartialEq + 'static> {
    doc: Arc<Mutex<Automerge>>,
    data: Signal<T>,
}

impl<T: Hydrate + Reconcile + Clone + PartialEq + Default + 'static> AutomergeBinding<T> {
    /// Create a new binding with a fresh, empty Automerge document.
    #[must_use]
    pub fn new() -> Self {
        Self::from_doc(Automerge::new())
    }

    /// Create a binding from an existing Automerge document.
    ///
    /// Performs an initial hydrate to populate the signal from the doc. If the
    /// doc is empty (no reconciled values yet), the signal starts at
    /// `T::default()`.
    #[must_use]
    pub fn from_doc(doc: Automerge) -> Self {
        let doc = Arc::new(Mutex::new(doc));
        let data = signal(T::default());
        let binding = Self { doc, data };
        binding.rehydrate();
        binding
    }
}

impl<T: Hydrate + Reconcile + Clone + PartialEq + 'static> AutomergeBinding<T> {
    /// The signal holding the hydrated document state.
    ///
    /// Use this in view bindings: `text(move || binding.data().get().title)`.
    /// Reading the signal subscribes, so bindings update when the doc changes.
    #[must_use]
    pub fn data(&self) -> Signal<T> {
        self.data
    }

    /// Apply a local edit: mutate the value, then reconcile into the doc.
    ///
    /// The signal is updated optimistically — the new value is set immediately
    /// after the doc write. Automerge no-ops unchanged scalars at the op layer,
    /// so reconciling the whole struct on every edit costs nothing for fields
    /// that didn't change.
    pub fn update(&self, f: impl FnOnce(&mut T)) {
        let mut new_value = self.data.get_untracked();
        f(&mut new_value);
        if let Ok(mut doc) = self.doc.lock() {
            let mut tx = doc.transaction();
            let _ = reconcile(&mut tx, &new_value);
            let _ = tx.commit();
        }
        self.data.set(new_value);
    }

    /// Re-hydrate from the Automerge document into the signal.
    ///
    /// Call this after the doc is modified externally (a remote sync, or to
    /// simulate a remote change in testing). If the doc is empty or the hydrate
    /// fails, the signal keeps its current value.
    pub fn rehydrate(&self) {
        if let Ok(doc) = self.doc.lock() {
            if let Ok(value) = hydrate::<_, T>(&*doc) {
                self.data.set(value);
            }
        }
    }

    /// Directly modify the Automerge document, bypassing the signal.
    ///
    /// After calling this, call [`rehydrate`](Self::rehydrate) to push the
    /// changes into the signal. This is how a "remote change" is simulated
    /// locally: the doc is modified as if a peer wrote to it, then the binding
    /// re-hydrates from the doc.
    pub fn modify_doc(&self, f: impl FnOnce(&mut Automerge)) {
        if let Ok(mut doc) = self.doc.lock() {
            f(&mut doc);
        }
    }
}

impl<T: Hydrate + Reconcile + Clone + PartialEq + 'static> Clone for AutomergeBinding<T> {
    fn clone(&self) -> Self {
        Self {
            doc: self.doc.clone(),
            data: self.data,
        }
    }
}

impl<T: Hydrate + Reconcile + Clone + PartialEq + Default + 'static> Default
    for AutomergeBinding<T>
{
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use nsh_core::element::reactive::Runtime;

    use super::*;

    #[derive(Clone, Default, PartialEq, autosurgeon::Hydrate, autosurgeon::Reconcile)]
    struct TestData {
        title: String,
        body: String,
    }

    /// Sets up a reactive runtime and a detached owner for signal-based tests.
    /// Signals require the engine's reactive graph; in a unit test we enter a
    /// standalone `Runtime` and run under a detached `Owner`.
    fn with_runtime<T>(f: impl FnOnce() -> T) -> T {
        let runtime = Runtime::default();
        let _guard = runtime.enter();
        Owner::detached().run(f)
    }

    #[test]
    fn update_writes_to_doc_and_signal() {
        with_runtime(|| {
            let binding = AutomergeBinding::<TestData>::new();

            // Fresh binding: signal is default (empty strings).
            let initial = binding.data().get_untracked();
            assert_eq!(initial.title, "");
            assert_eq!(initial.body, "");

            // Local edit: update title.
            binding.update(|d| {
                d.title = "Hello".to_string();
            });

            // Signal reflects the edit.
            let after = binding.data().get_untracked();
            assert_eq!(after.title, "Hello");

            // Doc reflects the edit (rehydrate reads from the doc).
            binding.rehydrate();
            let hydrated = binding.data().get_untracked();
            assert_eq!(hydrated.title, "Hello");
        })
    }

    #[test]
    fn modify_doc_then_rehydrate_simulates_remote_change() {
        with_runtime(|| {
            let binding = AutomergeBinding::<TestData>::new();

            // Simulate a "remote" write: modify the doc directly.
            binding.modify_doc(|am| {
                let mut tx = am.transaction();
                let _ = reconcile(
                    &mut tx,
                    &TestData {
                        title: "Remote".to_string(),
                        body: "From a peer".to_string(),
                    },
                );
                let _ = tx.commit();
            });

            // Signal hasn't changed yet (modify_doc bypasses the signal).
            let before = binding.data().get_untracked();
            assert_eq!(before.title, "");

            // Rehydrate pushes the doc state into the signal.
            binding.rehydrate();
            let after = binding.data().get_untracked();
            assert_eq!(after.title, "Remote");
            assert_eq!(after.body, "From a peer");
        })
    }

    #[test]
    fn from_doc_hydrates_existing_state() {
        with_runtime(|| {
            // Build a doc with data.
            let mut am = Automerge::new();
            {
                let mut tx = am.transaction();
                let _ = reconcile(
                    &mut tx,
                    &TestData {
                        title: "Pre-existing".to_string(),
                        body: "Already there".to_string(),
                    },
                );
                let _ = tx.commit();
            }

            let binding = AutomergeBinding::<TestData>::from_doc(am);
            let data = binding.data().get_untracked();
            assert_eq!(data.title, "Pre-existing");
            assert_eq!(data.body, "Already there");
        })
    }
}
