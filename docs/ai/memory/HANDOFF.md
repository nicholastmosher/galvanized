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
- 005 DONE, 006 DONE (Nick's smokes). **004 items 1+2 landed 2026-11-28**:
  `decompose.rs` (change-level decomposition + causal render) and
  **delta-only publishing** (`DocHandle.published_heads`,
  `publish_document(doc, sed, since)`, empty-snapshot anchor for never-
  edited docs preserving fetch-before-first-edit). 20 crate tests green.
  004 remainder is optional polish: persistent `load_and_watch` consumer;
  level-1 fragment rendering.
- Deferred smalls: guard hook on grant events; ARCHITECTURE.md docs pass;
  upstream ask for a public collecting loader with authors.

**Verified:**
- EXECUTED: `cargo check --workspace` green; `cargo test -p galvanized-nsh
  -p plugin-subduction` — 15 passed (incl. new `render_filter_gates_by_power`:
  Admin renders / Read drops / unknown drops, with real signed items).
**Verified:**
- EXECUTED: `cargo check --workspace` green; `cargo test -p galvanized-nsh
  -p plugin-subduction` — 20 passed (new: delta-decompose, empty-anchor
  render; existing: round trip, ordering, stall, power filter).
- RUNTIME (by Nick): 005 + 006 scenarios. The 004 delta path (two peers:
  edit → delta-only wire; shared fresh doc → fetchable) is the next
  smoke.
- Git discipline in force (DECISIONS 2026-11-28 git entry): propose exact
  commit lines; Nick runs them.

**Handing to next session:**
- Two-peer smoke for the delta path, then the post-004 arc: E2EE content
  (try_encrypt_content), persistence seams, Onomancy (002), domain-
  modeling UX.
- Start 004 on Nick's go: change-level commit publishing first (mirror
  `subduction/automerge_subduction_ingest/src/main.rs`), then the direct
  stream consumer, then published-heads tracking.
