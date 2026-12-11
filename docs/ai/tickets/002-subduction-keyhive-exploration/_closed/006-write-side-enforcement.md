# 006 — Write-side access enforcement: Edit-gated materialization + editor guard

**Status:** DONE (implemented 2026-11-28; **runtime-verified by Nick's
smoke the same day** — see Verification).
**Depends on:** 005 (SUK port — DONE; this gap was found by its runtime
smoke). Couples with 004 (fragment-level sync — see Caveats).

> Nick's smoke run of 005 (2026-11-28) confirmed the SUK port works
> end-to-end — connect ✓, contacts ✓, create + grant ✓, fetch-iff-granted ✓,
> deny-iff-not ✓ — and exposed the write-side gap: **a peer granted only
> Read could still edit the document, and the edit synced to all peers.**
> Nick ruled Option 1 (chat, 2026-11-28; recorded in
> `docs/ai/memory/DECISIONS.md`, 2026-11-28 second entry).

## Why Read peers could write

The Q2-A ruling adopted upstream's **two-half** model:

1. **Transport half.** `subduction_keyhive`'s put gate only requires the
   *connected requestor* to hold ≥ `Relay` (`PUT_POWER`,
   `subduction_keyhive/src/policy.rs:74-78`, commit `389da7f`). Relays push
   content they did not author, readers push CGKA ops; author-based put gates
   diverge on revocation arrival order (sedimentree only grows).
2. **Read-time half (was missing everywhere, upstream included).**
   `subduction_keyhive`'s module docs: *"Whether an author's write counts
   (including revocation retention watermarks) is the materializer's
   decision, made at read time from the commits and certificates."* No
   materializer ships in subduction (`automerge_subduction_ingest` is an
   upload CLI; `automerge_subduction_wasm` has no render logic) — it is the
   reading app's duty. `galvanized-nsh`'s `fetch_document` concatenated every
   blob and `Automerge::load`ed it, so Read-authored commits rendered on
   every peer.

## Mechanism (as ruled — Option 1)

- **Storage stays permissive.** All commits are stored and signature-verified
  as before; sedimentree only grows.
- **Render filter.** When materializing a document, drop every commit whose
  **author** holds less than [`Power::Edit`] on that document in the local
  hive ([`Keyhive::access_for_doc(author, doc)]). Replicas converge on the
  same filtered set because certificates are SUK-synced (005).
- **Editor guard.** The UI disables the title/body editors below `Edit`.
  UX only, explicitly not the enforcement.
- The transport put gate is **unchanged** (requestor ≥ `Relay`, per Q2-A).

### Implementation

- `crates/galvanized-nsh/src/sync.rs`
  - `SyncHandle::fetch_document` now materializes: it streams the tree via
    `Subduction::load_and_watch(sed_id)` — whose `StoredItem::Commit`/
    `Fragment` items carry `VerifiedMeta::verified_author()` — and keeps only
    blobs whose author ≥ `Edit` (`authorize_render`). The same call registers
    a push subscription for the document, feeding ticket 004's live sync.
  - Collecting stops when the local scan is checked **and** one peer round
    completes, or when `MATERIALIZE_COLLECT_WINDOW` (5s) elapses — upstream's
    `initial_load_complete` is crate-private, so the window is the deadline.
    Later peer rounds still update via the heads observer (live-sync refetch).
  - `SyncHandle` now holds `hive: Arc<async_lock::Mutex<Hive>>` (shared with
    the SUK protocol) for the access queries.
  - Dropped items log `sync: dropping item (author holds < Edit on the
    document)` with author/access/doc context.
- `crates/galvanized-nsh/src/ui/mod.rs`
  - `recompute_can_edit(keyhive, doc_anchors, idx, can_edit)` — resolves the
    local identity's access over the doc at `idx`; `can_edit` false on any
    unknown.
  - `typed_editor_view` renders editable title/body inputs only when
    `can_edit`; otherwise a read-only view with a muted
    "Read-only: your access to this document is below Edit." note.
  - `can_edit` recomputes when the doc opens (`effect` in `dashboard_view` on
    `open_doc`/`doc_anchors` changes) and after every successful grant
    (self-grant case). Caveat: a grant received *while the doc is open*
    from a remote peer does not re-trigger until the doc list or selection
    changes.

## Caveats (ratified as prototype-grade)

- **Whole-document snapshots.** Publishing one `doc.save()` blob per
  publish means a dropped commit drops a whole snapshot. Fine for
  "unauthorized views don't render"; proper granularity is ticket 004's move
  to change-level commits, where the filter becomes per-change and
  revocation watermarks become meaningful.
- **Revocation retention.** Current-membership filtering drops a revoked
  author's *entire* history at render. Upstream handles
  post-revocation-pre-revocation commits via `RetentionWatermark =
  ContentHeads<ChangeId>` (Keyline). Restore that with 004's change-level
  sync.

## Verification

- COMPILED: `cargo check --workspace` green; `cargo test -p galvanized-nsh`
  15 passed (incl. `render_filter_gates_by_power`: Admin renders, Read
  dropped, unknown dropped, with real signed items; `editor_grant_levels_
  order_admin_over_edit` guards the Power ordering); `cargo fmt` clean.
- **RUNTIME-VERIFIED (Nick, 2026-11-28, two peers):** Read-granted peer
  received the document as **read-only** (editor guard) **and still
  received live sync** (the `load_and_watch` push subscription); after the
  owner escalated the grant to **Admin**, propagation converged within a
  minute and a re-fetch made the document editable (the `can_edit`
  recompute triggered on the doc-list/anchor change, as documented).
  Enforcement core additionally unit-tested with real signed items.
- Not directly exercised through the UI: the in-depth case where a Read
  peer's edit *is* committed anyway — the editor guard makes that path
  require circumventing the app, which is when the transport/ingest gates
  are the only defense and the materializer drops the render. Covered by
  the unit test at the filter level.

## Out of scope (here)

Change-level commits + watermark semantics (004), SUK event-store
persistence, E2EE content (`try_encrypt_content`).
