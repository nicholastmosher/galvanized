# 004 — Live-document sync over Subduction: signal-driven reconcile/hydrate

**Status:** DONE — all items implemented and runtime-verified (Nick's
smokes: pairing, grant-based doc sharing, read-only + live-sync, escalation,
delta-only typing). 2026-11-28.
**Depends on:** 003 (handler — landed), 005 (SUK port — DONE), 006
(Edit-gated materializer — DONE).

> **2026-11-28 status refresh** (after tickets 005/006): most of this
> ticket's plan landed with the NSH app work and the SUK port —
> `NshRemoteHeadsObserver` exists and drives re-renders; the engine is
> event-driven (no polling); editing auto-republishes on version bumps;
> and (from 006) **every fetch now subscribes** via
> `Subduction::load_and_watch(doc)`, so push subscriptions are already
> registered.
>
> **Item 1 (change-level commits) LANDED 2026-11-28** (`decompose.rs`,
> mirroring upstream `automerge_subduction_ingest`): `publish_document`
> now maps the document's fragment tree onto the sedimentree — one
> `LooseCommit` + change-chunk blob per automerge change, plus level-1
> bundle fragments for sync-bandwidth dedup — and `fetch_document`
> renders from authorized change chunks topologically (Kahn order; a
> chunk whose parent was dropped stalls with its causal future).
> Consequences: the 006 render filter is now per-change precise;
> revocation retention approximates upstream's watermark semantics
> (causal reachability of authorized chunks); unchanged chunks are not
> re-transferred (fingerprint diffing). Round-trip unit-tested
> byte-identically; ordering and stall semantics unit-tested.
>
> **Item 2 (published-heads tracking) LANDED 2026-11-28** (delta-only
> publish):
> - `DocHandle` tracks `published_heads` (the automerge heads at the last
>   successful publish; reset by `replace_doc` — a fetched doc is a
>   different history, so the next local edit re-publishes its full
>   history under the local publisher's signature, which the 006
>   materializer accepts).
> - `publish_document(doc, sed_id, since)` publishes only
>   `get_changes(since)`: one `LooseCommit` per new change (deps as
>   parents, change chunk as blob); no-op when nothing is new.
> - The never-edited case keeps UI parity with the pre-change-level
>   smoke: `publish_document` on a zero-change document emits an
>   **empty-snapshot anchor** (`empty_anchor`: current `save()` bytes as
>   one loose commit, head = blake3 of the blob) which the causal renderer
>   accepts as a zero-op applied item — so a shared new document is
>   fetchable and live-syncing before the first edit.
> - `dashboard_view`'s auto-republish effect skips when already current and
>   advances `published_heads` only after `Ok` (failed publishes retry
>   their delta on the next version bump).
>
> **Item 1+2 landed; optional items declined with findings, ticket closed**.
>
> **Item 1 (change-level commits) LANDED 2026-11-28** (`decompose.rs`,
> mirroring upstream `automerge_subduction_ingest`): `publish_document`
> maps the document's fragment tree onto the sedimentree — one
> `LooseCommit` + change-chunk blob per automerge change — and
> `fetch_document` renders from authorized change chunks topologically
> (Kahn order; a chunk whose parent was dropped stalls with its causal
> future). The 006 render filter is now per-change precise; revocation
> retention approximates upstream's watermark semantics (causal
> reachability of authorized chunks); unchanged chunks are not
> re-transferred (fingerprint diffing). Round-trip unit-tested
> byte-identically; ordering and stall semantics unit-tested.
>
> **Item 2 (published-heads tracking) LANDED 2026-11-28** (delta-only
> publish):
> - `DocHandle` tracks `published_heads` (automerge heads at the last
>   successful publish; reset by `replace_doc` — a fetched doc is a
>   different history, so the next local edit re-publishes its full
>   history under the local publisher's signature, which the 006
>   materializer accepts).
> - `publish_document(doc, sed_id, since)` publishes only
>   `get_changes(since)`; no-op when nothing is new.
> - The never-edited case keeps UI parity with the early smokes:
>   `publish_document` on a zero-change document emits an
>   **empty-snapshot anchor** (`empty_anchor`: current `save()` bytes as
>   one loose commit, head = blake3 of the blob) which the causal renderer
>   accepts as a zero-op applied item — so a shared new document is
>   fetchable and live-syncing before the first edit.
> - `dashboard_view`'s auto-republish effect skips when already current and
>   advances `published_heads` only after `Ok` (failed publishes retry
>   their delta on the next version bump).
>
> **Typing-jitter fix LANDED 2026-11-28** (from Nick's smoke feedback:
> fast typing undid keystrokes): the live-sync loop now **CRDT-merges**
> remote updates (`DocHandle::merge_remote`, heads-diff gating — automerge's
> `merge` returns post-merge heads, not added changes) instead of
> `replace_doc`, coalesces heads notifications per batch, and refetches
> only the doc a notification names. The echo of our own publish merges
> as a no-op. See KNOWN_TRAPS.
>
> **Optional items — both declined with findings**:
>
> - **Level-1 bundle rendering — declined.** Empirical finding (pinned by
>   `decompose_large_document_stays_change_level`): automerge's fragment
>   cache is call-order dependent — `fragments(0..=0)` first COMPACTS (56
>   of 64 changes bundled), `fragments(1..)` first yields no cache. Our
>   decompose probes `1..` first, so the sedimentree stays fully
>   per-change (64 loose commits, zero bundles). Level-0 covers every
>   change; bundles have no role between galvanized peers. Revisit only
>   for interop with peers publishing pre-compacted bundles.
> - **Persistent `load_and_watch` consumer — declined for now.** The
>   heads-driven coalesced loop is runtime-verified; the 5s collect
>   window is a cap, not the common path (early break at
>   `StorageChecked` + first `PeerSynced`). Stream-push semantics of a
>   persistent consumer could not be verified headlessly. Revisit on
>   latency regression.
>
> Runtime-verified (Nick, 2026-11-28): pairing + doc sharing, read-only
> + live sync, Read → Admin escalation, delta-only typing (smoke success).

## Depends on

- 001 (Subduction + Keyhive adoption — DECIDED)
- 003 (Iroh ProtocolHandler — REFINED)

## Problem

Automerge is designed for per-keystroke fidelity sync. Our current
NSH prototype publishes whole-document blobs via `add_sedimentree` and
polls for remote changes every 3 seconds. This is the wrong
granularity: it re-sends the entire document on every edit and
introduces multi-second latency for remote changes.

Subduction already has the primitives for live-change sync — we
just weren't using them.

## What Subduction already provides

### Incremental sync (`design/sync/incremental.md`)

> "Incremental sync propagates individual changes to subscribed
> and authorized peers as they happen."

When a peer calls `add_commit` / `add_fragment` locally, the
engine forwards a `LooseCommit` / `Fragment` message to subscribed
peers immediately (push-based, fire-and-forget). This is
per-change, not per-doc.

### Subscriptions (`design/sync/subscriptions.md`)

A peer sends `BatchSyncRequest { subscribe: true }` to opt into
live updates for a sedimentree. Subscribed + authorized peers receive
future commits/fragments as they happen.

### `RemoteHeadsObserver` (the notification mechanism)

```rust
pub trait RemoteHeadsObserver {
    fn on_remote_heads(&self, id: SedimentreeId, peer: PeerId, heads: RemoteHeads);
}
```

Called whenever a remote peer reports new heads (new data arrived).
`SyncHandler` has an `R: RemoteHeadsObserver` type parameter,
defaulting to `NoRemoteHeadsObserver`. By implementing a custom
observer, the application gets notified when remote data arrives.

This is the "changes() stream" equivalent — the signal that
triggers hydrate.

## Design

### Signal-driven flows

```
                         DocHandle
                        /          \
              version signal     doc (Automerge)
             /        \              |
    on write()     on replace_doc()  |
        |                |            |
   bump version     bump version      |
        |                |            |
   effect:             effect:       |
   publish changes   rehydrate all   |
   to peers           views (auto)   |
        |                             |
   subduction              RemoteHeadsObserver
   incremental sync          on_remote_heads()
        |                             |
   LooseCommit → peer      channel → NSH task
   arrives, stores               |
        |                       get_blobs() → reconstruct
   RemoteHeadsObserver             |
   notified                       replace_doc()
        |                             |
   channel → NSH task            bump version
        |                             |
   get_blobs() → reconstruct   auto_rehydrate
   replace_doc()                  all views update
```

### Reconcile (write → sync)

1. Widget edit (e.g. `JsonDocView::set_string`) calls `DocHandle::write()`
2. `write()` opens a transaction, applies the change, commits, bumps the version signal
3. An `effect` watches the version signal → on bump, calls `publish_document()`
4. `publish_document()` ingests the Automerge doc into sedimentree fragments and calls `add_sedimentree()` (or `add_commit` for individual changes)
5. Subduction's incremental sync pushes `LooseCommit` / `Fragment` messages to subscribed peers immediately

The engine deduplicates by content hash — unchanged blobs are not re-transferred.
So re-publishing after each keystroke only sends the delta.

### Hydrate (sync → UI)

1. Remote peer sends `LooseCommit` → receiving `SyncHandler` stores it
2. `RemoteHeadsObserver::on_remote_heads()` fires with the new heads
3. A channel carries the notification from the tokio thread (where the SyncHandler runs) to the NSH engine thread
4. An NSH `spawn_detached` task receives the notification:
   a. Calls `get_blobs(sed_id)` to retrieve the new blobs
   b. Reconstructs the Automerge doc from the blobs
   c. Calls `DocHandle::replace_doc(doc)` → bumps the version signal
5. `DocBinding::auto_rehydrate()` effect fires (version changed) → all views re-hydrate

### Subscriptions

When a document is fetched (initial sync), also subscribe
(`BatchSyncRequest { subscribe: true }`) so future changes are
pushed immediately. The subduction engine handles this via
`get_peer_subscriptions` / `propagate_subscription`.

## Implementation plan

1. **Implement `NshRemoteHeadsObserver`** — a `RemoteHeadsObserver` that
   sends `(SedimentreeId, RemoteHeads)` through a
   `tokio::sync::mpsc` channel. Stored in the `SyncHandler` type
   parameter.

2. **Update `NshSubduction` type alias** — add the custom observer as
   the `R` parameter of `SyncHandler<..., NshRemoteHeadsObserver>`.

3. **Add a receiver task** — an NSH `spawn_detached` task that
   receives heads notifications from the channel and calls
   `replace_doc()` on the matching `DocHandle`.

4. **Replace periodic re-fetch with event-driven hydrate** — remove
   the `set_interval(3s)` polling. Instead, hydrate on
   `RemoteHeadsObserver` notifications.

5. **Auto-republish on write** — the existing `effect` in the JSON
   editor's `when` block already re-publishes on version bumps.
   Keep it, but switch from whole-blob `add_sedimentree` to
   fragment-level `add_commit` (or keep `add_sedimentree` — the
   engine deduplicates, so the effective wire traffic is the same).

6. **Subscribe on fetch** — when `fetch_document()` succeeds, also
   subscribe to the sedimentree so future changes are pushed.

## Verification

- Two peers connected. Peer A edits a field in the JSON editor.
  Peer B sees the change appear within ~1 second (the push path:
  `add_sedimentree` → `LooseCommit` → `RemoteHeadsObserver` →
  channel → `replace_doc` → `auto_rehydrate`).
- Peer B edits a field. Peer A sees it appear (~1 second).
- No periodic polling — all changes are push-driven.

## Records

- This ticket implements the signal-driven sync architecture
  discussed on 2026-11-21. The `RemoteHeadsObserver` is the key
  primitive that bridges subduction's push-based incremental sync
  to NSH's reactive signal system.
