# Handoff — cross-session continuity

> Refreshed each session. Overwrite old content — this is scratch, not record.
> Durable decisions go in `DECISIONS.md`; durable traps in `KNOWN_TRAPS.md`.

## Session: 2026-11-28 — KeyhivePolicy access-control failure diagnosis

**Working on:** Root-cause analysis of "grant Admin to a peer, peer fetches the
document anchor, gets 'document not found on any connected peer'". Read-only
investigation (no code changed). Full analysis delivered in chat.

**Started from:** AGENTS.md, docs/ai/README + ARCHITECTURE, memory tail
(STATE, DECISIONS, KNOWN_TRAPS), then `galvanized-nsh` source (sync.rs,
keyhive.rs, ui/mod.rs, lib.rs, onomancy.rs) and a thorough read of the
`subduction` + `keyhive` repos (subagent reports, spot-verified).

**Live tree state:**
- `git log --oneline -5`: `a22483a` Add KeyhivePolicy for access control;
  `d0d676b` Factor input_field, add DebugExt; `a858742` Move views to ui mod;
  `4320939` Add access controls to documents; `e9aeba7` Fix nsh patching issue
- `git status --short`: clean

**In flight:**
- Ticket 004 (live-document sync) blocked on the finding below
  `[blocked: Nick]` — decision needed on porting the `subduction_keyhive`
  (SUK) protocol into `galvanized-nsh`.

**The finding (see KNOWN_TRAPS + ticket analysis):**
Grant lands correctly in A's local Keyhive (keyline delegation, B=Admin), but
the fetch dies inside **peer B's own outgoing policy gate**
(`subduction-core subduction.rs:2301-2307`, comment: "A sync request discloses
the document ID... gate every outgoing round") before a single byte goes on the
wire. B's hive has never learned the doc exists or that A has access — A's
`add_member` return value (`AddMemberUpdate`: delegation + cgka ops) is
discarded, and no keyhive-event sync channel exists in `galvanized-nsh`. The
upstream reference runs a *third* message arm (`subduction_keyhive` handler +
`KeyhiveProtocol` event gossip: archives/contact cards/CGKA ops) —
`subduction_cli/src/handler.rs`, `subduction_keyhive/src/protocol.rs`. All
refusals collapse to `fetch_blobs` = `Ok(None)` (privacy by design), so the UI
message is misleading. Nick's flow is correct; not misuse.

**Files touched this session:**
- `docs/ai/memory/HANDOFF.md` — this file
- `docs/ai/memory/KNOWN_TRAPS.md` — added the fetch-refusal-collapse + SUK trap
- `docs/ai/tickets/002-subduction-keyhive-exploration/004-*.md` — (maybe, if
  ticket 004 file gets the write-up appended; check before relying)

**Handing to next session:**
- Decision for Nick: port `subduction_keyhive` (KeyhiveProtocol + handler +
  MemoryKeyhiveStorage + iroh KeyhiveConnection adapter) into `galvanized-nsh`,
  record `AddMemberUpdate`s as keyhive events, and keep the policy keyed on the
  (now-synced) local hive. Ticket 004 candidate.
- Diagnostic to confirm live: run the fetching peer with `RUST_LOG=debug` and
  look for `policy rejected outgoing sync` (B side) vs `policy rejected fetch
  request` / `peer reports we are unauthorized` (A side). RELAYED from source
  reading; not yet EXECUTED.

**Verified:**
- EXECUTED: `git log` in galvanized; greps + reads of
  `subduction_core/src/subduction.rs` (outgoing gate), `handler/sync.rs`
  (serving gate), `subduction_keyhive/src/policy.rs` + `protocol.rs`,
  `subduction_cli` wiring.
- RELAYED (subagent-verified, spot-checked): Keyhive `access_for_doc` =
  pure local keyline-graph query (returns `Some(grant)` immediately after a
  successful local `add_member`, no content/CGKA dependency);
  `generate_doc` IDs are fresh random keys (dummy-heads collision ruled out);
  contact-card issuer bytes == `hive.id()` bytes.
