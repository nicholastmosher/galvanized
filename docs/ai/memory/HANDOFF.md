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
- 005 DONE, 006 DONE (Nick's smokes). **004 item 1 landed 2026-11-28**:
  `decompose.rs` (upstream-compatible change-level decomposition) + causal
  `render` (dropped authors stall their causal future) + fetch loop now
  builds `RenderItem`s from verified level-0 items; publish path
  decomposes per auto-republish (unchanged chunks dedup via fingerprint
  diffing; O(history) per keystroke until published-heads tracking).
  18 crate tests green incl. byte-identical round trip.
- 004 remainder: published-heads tracking (delta-only publish); optional
  persistent `load_and_watch` consumer; optional level-1 fragment
  rendering. Deferred smalls: guard hook on grant events; ARCHITECTURE.md
  docs pass after 004; upstream ask for a public collecting loader with
  authors.

**Verified:**
- EXECUTED: `cargo check --workspace` green; `cargo test -p galvanized-nsh
  -p plugin-subduction` — 15 passed (incl. new `render_filter_gates_by_power`:
  Admin renders / Read drops / unknown drops, with real signed items).
**Verified:**
- EXECUTED: `cargo check --workspace` green; `cargo test -p galvanized-nsh
  -p plugin-subduction` — 18 passed (three new: byte-identical
  decompose/render round trip, out-of-order determinism, parent-stall).
- RUNTIME (by Nick): 005 flows (fetch iff granted) and 006 scenarios
  (read-only peer + live sync; Read → Admin escalation → editable after
  re-fetch). Committed by Nick through `457fc000` + `4a9bd837`.
- NOT RUN: the 004 change-level flow between two live peers (publish +
  cross-peer fetch now carries per-change chunks) — next smoke.
- Git discipline in force (DECISIONS 2026-11-28 git entry): propose exact
  commit lines; Nick runs them.

**Handing to next session:**
- Two-peer smoke for change-level sync (edit one peer → other receives;
  then grant-Read edit-not-rendered under per-change filtering).
- 004 remainder: published-heads tracking (delta-only publish).
- Start 004 on Nick's go: change-level commit publishing first (mirror
  `subduction/automerge_subduction_ingest/src/main.rs`), then the direct
  stream consumer, then published-heads tracking.
