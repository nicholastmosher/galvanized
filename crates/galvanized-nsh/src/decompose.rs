//! Automerge ↔ Sedimentree decomposition and materialization
//! (ticket 004 item 1: change-level commits).
//!
//! Mirrors upstream `automerge_subduction_ingest::ingest_automerge`:
//! [`decompose`] maps automerge's fragment tree onto a
//! [`sedimentree_core::sedimentree::Sedimentree`] — level-0 fragments become
//! [`LooseCommit`]s (one automerge change per blob; per-change granularity)
//! and level-1+ fragments become [`Fragment`]s (bundled spans, kept for
//! sync-bandwidth dedup only).
//!
//! [`render`] materializes a set of verified items into an [`Automerge`] by
//! applying change chunks in causal (topological) order. Items whose
//! dependencies were dropped — e.g. by the author-power render filter
//! (ticket 006) — stall deterministically, so every replica renders the
//! same result from the same authorized set. This is the prototype stance
//! on revocation: a dropped author's change and everything causally
//! dependent on it is skipped; upstream's `RetentionWatermark` refines this
//! once change-level commits cover the whole history.

use std::collections::{BTreeMap, BTreeSet};

use automerge::Automerge;
use sedimentree_core::{
    blob::{Blob, BlobMeta},
    fragment::Fragment,
    id::SedimentreeId,
    loose_commit::{LooseCommit, id::CommitId},
    sedimentree::Sedimentree,
};

/// One renderable item: a verified change chunk with its causal placement.
/// Built from a `StoredItem` payload after the author-power filter and fed
/// to [`render`].
#[derive(Debug, Clone)]
pub struct RenderItem {
    /// The verified blob: one automerge change chunk.
    pub blob: Blob,
    /// The `CommitId` (automerge change hash) this item is the head of.
    pub head: CommitId,
    /// The change hashes that must render before this one.
    pub parents: BTreeSet<CommitId>,
}

/// What went wrong while mapping an Automerge document onto a
/// [`Sedimentree`].
#[derive(Debug, thiserror::Error)]
pub enum DecomposeError {
    /// A fragment failed to construct.
    #[error(transparent)]
    Fragment(#[from] sedimentree_core::fragment::InvalidFragment),
    /// A loose commit failed to construct.
    #[error(transparent)]
    LooseCommit(#[from] sedimentree_core::loose_commit::InvalidLooseCommit),
}

/// Decompose an Automerge document into a sedimentree and its blobs.
///
/// Level-0 fragments (one per change) become [`LooseCommit`]s whose head is
/// the change hash; level-1+ fragments become bundling [`Fragment`]s. Both
/// use automerge's own canonical encodings (`bundle_fragments`), so the
/// result is byte-compatible with what upstream's ingest tool produces.
/// The blobs are ordered fragments-first, loose after — the same shape
/// upstream uploads.
///
/// The items are unsigned here; [`Subduction::add_sedimentree`] signs each
/// with the publishing peer's signer at store time, which is what the
/// render filter validates.
///
/// # Errors
///
/// Errors if any fragment or loose commit fails wire-format validation.
pub fn decompose(
    doc: &Automerge,
    sedimentree_id: SedimentreeId,
) -> Result<(Sedimentree, Vec<Blob>), DecomposeError> {
    let loose = doc.fragments(0..=0);
    let cached = doc.fragments(1..);
    let loose_bytes = doc.bundle_fragments(loose.iter().cloned());
    let cached_bytes = doc.bundle_fragments(cached.iter().cloned());

    let mut fragments = Vec::with_capacity(cached.len());
    let mut blobs = Vec::with_capacity(cached.len() + loose.len());
    for (f, raw) in cached.iter().zip(cached_bytes) {
        let boundary: BTreeSet<CommitId> = f.boundary.iter().map(|h| CommitId::new(h.0)).collect();
        let checkpoints: Vec<CommitId> = f.checkpoints.iter().map(|h| CommitId::new(h.0)).collect();
        let blob = Blob::new(raw);
        let meta = BlobMeta::new(&blob);
        fragments.push(Fragment::new(
            sedimentree_id,
            CommitId::new(f.head.0),
            boundary,
            &checkpoints,
            meta,
        )?);
        blobs.push(blob);
    }

    let mut loose_commits = Vec::with_capacity(loose.len());
    for (f, raw) in loose.iter().zip(loose_bytes) {
        let head = CommitId::new(f.head.0);
        let parents: BTreeSet<CommitId> = f.boundary.iter().map(|p| CommitId::new(p.0)).collect();
        let blob = Blob::new(raw);
        let meta = BlobMeta::new(&blob);
        loose_commits.push(LooseCommit::new(sedimentree_id, head, parents, meta)?);
        blobs.push(blob);
    }

    Ok((Sedimentree::new(fragments, loose_commits), blobs))
}

/// Materialize authorized [`RenderItem`]s into an [`Automerge`].
///
/// Applies change chunks in topological order (Kahn's algorithm; among the
/// ready items the smallest head goes first, so the order is a deterministic
/// function of the set). A chunk that applies nothing — because its
/// dependencies were dropped or the chunk is unusable — stalls and takes its
/// causal future with it: rendering is the same deterministic function of
/// the authorized item set on every replica. Returns `None` when nothing
/// applied.
pub fn render(items: &[RenderItem]) -> Option<Automerge> {
    let mut pending: BTreeMap<CommitId, RenderItem> = BTreeMap::new();
    for item in items {
        pending.entry(item.head).or_insert_with(|| item.clone());
    }

    let mut applied: BTreeSet<CommitId> = BTreeSet::new();
    let mut doc = Automerge::new();
    loop {
        // The smallest-head item whose parents have all rendered.
        let next = pending
            .iter()
            .find(|(_, item)| item.parents.iter().all(|p| applied.contains(p)))
            .map(|(head, _)| *head);
        let Some(head) = next else {
            break;
        };
        let item = pending.remove(&head).expect("head came from pending");
        match doc.load_incremental(item.blob.as_slice()) {
            // A real change chunk applies at least one op.
            Ok(n) if n > 0 => {
                applied.insert(item.head);
            }
            Ok(_) => {
                tracing::warn!(
                    head = ?item.head,
                    "render: chunk applied zero ops; dropping it and everything causally after it"
                );
            }
            Err(e) => {
                tracing::warn!(
                    head = ?item.head,
                    error = %e,
                    "render: change chunk did not apply; dropping it and everything causally after it"
                );
            }
        }
    }

    if applied.is_empty() {
        return None;
    }
    Some(doc)
}

#[cfg(test)]
mod tests {
    use super::*;
    use automerge::transaction::Transactable;

    /// Build a small document with three sequential edits.
    fn sample_doc() -> (Automerge, Vec<automerge::ChangeHash>) {
        let mut doc = Automerge::new();
        let mut hashes = Vec::new();
        for (key, value) in [("title", "One"), ("body", "Two"), ("title", "Three")] {
            let mut tx = doc.transaction();
            let _ = tx.put(automerge::ROOT, key, value);
            let (hash, _) = tx.commit();
            hashes.push(hash.expect("a put always produces a change"));
        }
        (doc, hashes)
    }

    /// Pair each loose commit with its blob by metadata (the same digest
    /// pairing the storage layer performs).
    fn pair_items(sedimentree: &Sedimentree, blobs: &[Blob]) -> Vec<RenderItem> {
        sedimentree
            .loose_commits()
            .map(|c| {
                let blob = blobs
                    .iter()
                    .find(|b| b.meta() == *c.blob_meta())
                    .cloned()
                    .expect("every loose commit has its blob");
                RenderItem {
                    blob,
                    head: c.head(),
                    parents: c.parents().clone(),
                }
            })
            .collect()
    }

    #[test]
    fn decompose_render_round_trip() {
        let (doc, _hashes) = sample_doc();
        let sed_id = SedimentreeId::new([7u8; 32]);

        let (sedimentree, blobs) = decompose(&doc, sed_id).expect("decompose");

        // One loose commit per change; a fresh document has nothing cached at
        // level 1.
        assert_eq!(sedimentree.loose_commits().count(), 3, "level-0 per change");
        assert_eq!(sedimentree.fragments().count(), 0, "nothing bundled yet");
        assert_eq!(blobs.len(), 3);

        let items = pair_items(&sedimentree, &blobs);
        let rendered = render(&items).expect("change-level history renders");

        assert_eq!(rendered.get_heads(), doc.get_heads(), "same causal history");
        assert_eq!(rendered.save(), doc.save(), "byte-identical resave");
    }

    #[test]
    fn render_out_of_order_chunks_is_deterministic() {
        let (doc, _hashes) = sample_doc();
        let sed_id = SedimentreeId::new([7u8; 32]);
        let (sedimentree, blobs) = decompose(&doc, sed_id).expect("decompose");

        let mut items = pair_items(&sedimentree, &blobs);
        items.reverse();

        let rendered = render(&items).expect("topological ordering recovers it");
        assert_eq!(rendered.get_heads(), doc.get_heads(), "same causal history");
    }

    #[test]
    fn render_stalls_causal_future_of_missing_parents() {
        let (doc, hashes) = sample_doc();
        let sed_id = SedimentreeId::new([7u8; 32]);
        let (sedimentree, blobs) = decompose(&doc, sed_id).expect("decompose");

        // Keep only the LAST change: its predecessor was dropped, so it
        // stalls and the render is empty.
        let last_head = CommitId::new(hashes[2].0);
        let last = sedimentree
            .loose_commits()
            .find(|c| c.head() == last_head)
            .expect("third change exists");
        let blob = blobs
            .iter()
            .find(|b| b.meta() == *last.blob_meta())
            .cloned()
            .expect("blob for the last commit");
        let item = RenderItem {
            blob,
            head: last.head(),
            parents: last.parents().clone(),
        };

        let rendered = render(&[item]);
        assert!(rendered.is_none(), "nothing renders without the parent");
    }
}
