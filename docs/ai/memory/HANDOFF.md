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
- 005 DONE, 006 **DONE** (Nick's smoke: read-only peer still received live
  sync ✓; Read → Admin escalation propagated within a minute; re-fetch →
  editable ✓ — the guard recompute on doc-list change, as documented).
- Next: 004, refreshed and ready — (1) change-level commit publishing
  (mirror `subduction/automerge_subduction_ingest/src/main.rs`
  decomposition), (2) persistent `load_and_watch` consumer per open doc
  (replaces the heads-observer refetch loop; retires the 5s materialization
  window), (3) published-heads tracking on `DocHandle` for delta-only
  publishes.
- Deferred small items: guard hooking grant events for an instant flip
  without re-fetch; docs pass on ARCHITECTURE.md after 004; upstream ask
  for a public collecting loader with authors (retires the 5s window
  sooner).

**Verified:**
- EXECUTED: `cargo check --workspace` green; `cargo test -p galvanized-nsh
  -p plugin-subduction` — 15 passed (incl. new `render_filter_gates_by_power`:
  Admin renders / Read drops / unknown drops, with real signed items).
**Verified:**
- EXECUTED: `cargo check --workspace` green; `cargo test -p galvanized-nsh
  -p plugin-subduction` — 15 passed (incl. `render_filter_gates_by_power`:
  Admin renders / Read drops / unknown drops, with real signed items).
- RUNTIME (by Nick): 005 flows (fetch iff granted) and 006 scenarios
  (read-only peer + live sync; Read → Admin escalation → editable after
  re-fetch). Committed by Nick through `457fc000`.
- Git discipline in force (DECISIONS 2026-11-28 git entry): propose exact
  commit lines; Nick runs them.

**Handing to next session:**
- Start 004 on Nick's go: change-level commit publishing first (mirror
  `subduction/automerge_subduction_ingest/src/main.rs`), then the direct
  stream consumer, then published-heads tracking.
