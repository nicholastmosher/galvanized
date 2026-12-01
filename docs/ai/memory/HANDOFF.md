# Handoff — cross-session continuity

> Refreshed each session. Overwrite old content — this is scratch, not record.
> Durable decisions go in `DECISIONS.md`; durable traps in `KNOWN_TRAPS.md`.

## Session: 2026-11-28 — subduction/keyhive access control (005 + 006 both DONE)

**Working on:** End-to-end access control over Subduction/Keyhive in
`galvanized-nsh`. 005 (SUK event-sync port) and 006 (Edit-gated materializer
+ editor guard, Option 1) both implemented and runtime-verified by Nick's
smokes. Next arc: 004 live-document sync (ticket refreshed, ready to
implement on Nick's go).

**Started from:** AGENTS.md, docs/ai, memory tail, `galvanized-nsh` source,
subduction `9715a47` + keyhive `4fab17b` (pulled 2026-11-28).

**Live tree state:** clean through `457fc000` (Nick hardened the git rule).

**In flight:**
- **Arc closed: 004 + 005 + 006 all DONE** (Nick's smokes: pairing/sharing,
  read-only + live sync, escalation, delta typing, smooth typing). 23
  crate tests green (round-trip, ordering, stall, delta, anchor, echo
  no-op, power filter, automerge-cache pin).
- Proposed next arc (awaiting Nick): **ticket 007 — E2EE content**
  (investigation + decision list, same shape as 005), then persistence
  seams, Onomancy 002 scope ruling, domain-modeling UX.
- Deferred smalls: guard hook on grant events (instant editable flip);
  ARCHITECTURE.md docs pass; upstream ask for a public collecting loader
  with authors.

**Verified:**
- EXECUTED: `cargo check --workspace` green; `cargo test -p galvanized-nsh
  -p plugin-subduction` — 15 passed (incl. new `render_filter_gates_by_power`:
  Admin renders / Read drops / unknown drops, with real signed items).
**Verified:**
- EXECUTED: `cargo check --workspace` green; `cargo test -p galvanized-nsh
  -p plugin-subduction` — 23 passed (incl. 004's suite: round trip,
  ordering, stall, delta, anchor, echo no-op, keystroke survival,
  automerge-cache pin, power filter).
- RUNTIME (by Nick): 005 + 006 + 004 scenarios (final smoke: delta typing
  smooth). Committed by Nick through the 004 window.
- Git discipline in force (DECISIONS 2026-11-28 git entry): propose exact
  commit lines; Nick runs them.

**Handing to next session:**
- On Nick's go: draft ticket 007 (E2EE content) — decision list mirrors
  005's shape: what gets encrypted, ciphertext-store placement,
  materializer/filter interplay.
- Close-out candidates regardless of arc: ARCHITECTURE.md refresh,
  Willow-era OPEN_QUESTIONS consolidation (needs one ruling).
- Start 004 on Nick's go: change-level commit publishing first (mirror
  `subduction/automerge_subduction_ingest/src/main.rs`), then the direct
  stream consumer, then published-heads tracking.
