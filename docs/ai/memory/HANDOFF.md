# Handoff — cross-session continuity

> Refreshed each session. Overwrite old content — this is scratch, not record.
> Durable decisions go in `DECISIONS.md`; durable traps in `KNOWN_TRAPS.md`.

## Session: 2026-11-28 — subduction/keyhive arcs 004–007 (all DONE and runtime-verified)

**Working on:** The full subduction/keyhive substrate arc: 003 (handler),
004 (change-level live sync + delta publish + merge-not-replace jitter
fix), 005 (SUK keyhive-event sync), 006 (Edit-gated materializer + editor
guard), 007 (E2EE: seal-at-publish, decrypt-at-render, real content heads).
**007 runtime-verified by Nick's four-peer smoke incl. the true relay hop**
(D fetched/decrypted through Relay B).

**Started from:** AGENTS.md, docs/ai, memory tail, `galvanized-nsh` source,
subduction `9715a47` (v0.23.0-nightly) + keyhive `4fab17b` (keyhive_core
0.12.3) path deps.

**Live tree state:** clean through the 007 window (Nick commits; suggested
lines always provided turn-final).

**In flight:**
- **Ticket 007 → DONE** (runtime proof: Read-Edit decrypt+render, Relay
  syncs-but-no-render, true relay hop D-through-B decrypts, revocation
  window per Q5). Key trap recorded (KNOWN_TRAPS): grants alone don't admit
  to CGKA — the publisher must seal an edit after granting; anchors are
  sealed now too.
- **Ticket 008 (Persistence: survive a restart) DRAFTED** — investigation
  done (subagent survey of subduction/keyhive/galvanized storage crates,
  cited in ticket); awaiting Nick's rulings on Q1–Q5: RedbStorage vs
  FsStorage; copy CLI's FsKeyhiveStorage + archive/compact cadence;
  identity vault (recommend plugin-vault crypto core trimmed of capsec +
  NSH unlock screen + `KeyhiveHandle::restore` via `try_from_archive` —
  SECURITY-shaped); startup doc sweep from `sedimentree_ids()`; namestore +
  connection cards short-term local-only (synced version → Onomancy 002).
  Key findings: keyhive `Archive` persists content keys and binds to the
  signer; connection cards have no upstream plumbing; automerge docs
  re-materialize from the durable blob store.
- Then: Onomancy 002 scope ruling, domain-modeling UX, ARCHITECTURE.md
  refresh, Willow-era OPEN_QUESTIONS consolidation.
- Deferred smalls: guard hook on grant events (instant editable flip);
  upstream ask for a public collecting loader with authors; orphan-blob GC
  note for RedbStorage.

**Verified:**
- EXECUTED: `cargo check --workspace` green; `cargo test -p galvanized-nsh
  -p plugin-subduction` — 24 passed (incl. 007's
  `e2ee_seal_travels_via_events_and_reader_decrypts`).
- RUNTIME (by Nick): 005/006 scenarios; 004 scenarios; 007 four-peer smoke
  with true relay hop.
- Git discipline in force (DECISIONS 2026-11-28 git entry): propose exact
  commit lines; Nick runs them.

**Handing to next session:**
- On Nick's 008 Q1–Q5 rulings: implement P0–P3 (data dir, storage swap,
  FsKeyhiveStorage + ingest, identity vault + restore, startup sweep,
  local namestore/cards, restart tests).
- Alongside: ARCHITECTURE.md refresh; Willow-era consolidation.
