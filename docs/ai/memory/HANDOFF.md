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
  crate tests green.
- **Ticket 007 (E2EE) DRAFTED** — investigation done (subagent-mapped
  keyhive content layer: `try_encrypt_content`/`try_decrypt_content`,
  `EncryptedContent`/`Envelope`, `CiphertextStore` = arrival buffer with
  deleting `mark_decrypted`, content ref = plaintext identity so
  `CommitId` stays the automerge change hash, CGKA ops already flow via
  SUK, Relay members hold no content keys, Read members CAN encrypt —
  Edit stays a transport/materializer enforcement). Awaiting Nick on
  Q1–Q5, then implement P0–P2.
- Deferred smalls: guard hook on grant events (instant editable flip);
  ARCHITECTURE.md docs pass; upstream ask for a public collecting loader
  with authors.

**Verified:**
- EXECUTED: `cargo check --workspace` green; `cargo test -p galvanized-nsh
  -p plugin-subduction` — 15 passed (incl. new `render_filter_gates_by_power`:
  Admin renders / Read drops / unknown drops, with real signed items).
**Verified:**
- EXECUTED: `cargo check --workspace` green; `cargo test -p galvanized-nsh
  -p plugin-subduction` — 23 passed.
- RELAYED: keyhive content-layer investigation (subagent report, cited in
  ticket 007) — keyhive types/APIs (`try_encrypt_content`,
  `EncryptedContent`, `CiphertextStore` semantics) and upstream e2e
  evidence (`readers_get_cgka_state_through_a_relay`,
  `late_reader_decrypts_after_membership_churn`).
- Git discipline in force (DECISIONS 2026-11-28 git entry): propose exact
  commit lines; Nick runs them.

**Handing to next session:**
- Nick rules 007 Q1–Q5 → implement P0–P2 (seal-at-publish, decrypt-at-
  render, arrival-buffer semantics, real content heads, error surfacing).
- Close-out candidates alongside: ARCHITECTURE.md refresh, Willow-era
  OPEN_QUESTIONS consolidation (needs one ruling).
- Start 004 on Nick's go: change-level commit publishing first (mirror
  `subduction/automerge_subduction_ingest/src/main.rs`), then the direct
  stream consumer, then published-heads tracking.
