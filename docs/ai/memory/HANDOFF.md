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
- **Arc: 004–006 DONE. 007 (E2EE) IMPLEMENTED** — all five decisions
  ruled; seal-at-publish (incl. the now-SEALED anchor), decrypt-at-render
  with parked-ciphertext retry + SUK poke at fetch + 5×1s retries, real
  content heads (Q3 two-phase seeding), Relay grant button added.
  Headless `e2ee_seal_travels_via_events_and_reader_decrypts` test; 24
  crate tests green. **Pending: Nick's three-peer E2EE smoke** (script in
  ticket 007 Verification): Read/Edit grant → C decrypts + edits; Relay →
  parks ciphertext, no render (by design); revoke → future
  undecryptable. Key trap recorded: grants alone don't admit to CGKA —
  publisher must seal an edit after granting.
- Deferred smalls: guard hook on grant events (instant editable flip);
  ARCHITECTURE.md docs pass; upstream ask for a public collecting loader
  with authors; ciphertext durability moves to the persistence arc.

**Verified:**
- EXECUTED: `cargo check --workspace` green; `cargo test -p galvanized-nsh
  -p plugin-subduction` — 15 passed (incl. new `render_filter_gates_by_power`:
  Admin renders / Read drops / unknown drops, with real signed items).
**Verified:**
- EXECUTED: `cargo check --workspace` green; `cargo test -p galvanized-nsh
  -p plugin-subduction` — 24 passed (incl.
  `e2ee_seal_travels_via_events_and_reader_decrypts`: reader decrypts
  pre-/post-churn eras, Relay excluded, revocation window).
- RUNTIME (by Nick): 005 + 006 + 004 scenarios. 007's E2EE smoke is next.
- Git discipline in force (DECISIONS 2026-11-28 git entry): propose exact
  commit lines; Nick runs them.

**Handing to next session:**
- Nick's 007 E2EE smoke, then the persistence arc (which brings
  ciphertext durability + the restart/arrival-buffer refill).
- Close-out candidates alongside: ARCHITECTURE.md refresh, Willow-era
  OPEN_QUESTIONS consolidation (needs one ruling).
- Start 004 on Nick's go: change-level commit publishing first (mirror
  `subduction/automerge_subduction_ingest/src/main.rs`), then the direct
  stream consumer, then published-heads tracking.
