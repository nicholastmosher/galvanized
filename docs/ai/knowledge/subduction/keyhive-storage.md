# `KeyhiveProtocol` storage wiring: ingest, batch archive threshold, compact

**Learned:** 2026-12-11 (source-read) · **Updated:** 2026-12-12 (wired into
the app + exercised by the suite's boot path)
**Applies to:** `subduction_keyhive` at rev `9715a472` (`KeyhiveProtocol`
over any `KeyhiveStorage`, galvanized uses `FsKeyhiveStorage`
from `galvanized-store`)
**Confidence:** verified for the API shape and storage semantics (read
against the pinned rev's sources); the wiring is exercised live by the nsh
suite's boot path (`ingest_from_storage` at every boot, `compact` on a 60 s
cadence — errors would surface as warns); the threshold branch (>N events
in one batch) has not been driven by a test.
**Sources:** `subduction_keyhive/src/protocol.rs` (`with_archive_threshold`
at line 185, `save_archive` 1131, `compact` 1207, `ingest_from_storage`
1217) and `src/storage_ops.rs` (`replace_keyhive_archive` 110,
`compact` 316) at the pinned rev · the app wiring in
`crates/galvanized-nsh/src/sync.rs` (`SyncHandle::create`).

## What exists and how it fits together

- **`ingest_from_storage()`** — the boot step: loads and ingests every
  stored archive and event from the `KeyhiveStorage`. Undecodable entries
  are logged-and-skipped upstream.
- **`with_archive.threshold`** — constructor chain method taking
  `(threshold: usize, storage_id: StorageHash)`. When a *remote event
  batch* exceeds `threshold` events, the protocol exports the whole
  keyhive as ONE archive stored under `storage_id` instead of writing one
  file per event (`save_archive` → `replace_keyhive_archive`; an existing
  archive under the hash that is not the current format is set aside
  first, so nothing is silently overwritten).
- **`compact(storage_id)`** — the consolidation step, documented as
  "should be called periodically by the owner of the protocol handler":
  exports the live keyhive as one archive under `storage_id` and deletes
  the individual processed events (and older archives). It holds the
  keyhive lock for the whole export+save, so the cadence should respect
  the app's other hive-locked work (galvanized wires 60 s).
- **Same `StorageHash` everywhere** — the batch archive and every
  compaction write the same stable hash, which is what makes the next
  boot's `ingest_from_storage` read back the compacted state. Galvanized
  derives it from an ASCII name (`b"galvanized/keyhive-archive/v0\0\0\0"`)
  as a `const`.
- **The CLI does not wire either knob** — the contract leaves
  threshold + compaction to the protocol's owner; galvanized's 2026-12-12
  wiring (threshold 24 events, 60 s compact cadence) is the first
  configuration in this repo.
