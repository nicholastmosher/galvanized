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
- **Ruled + implemented (compile level)**: ticket 005 Q1–Q5 ruled 2026-11-28
  (verbatim in `DECISIONS.md`); P0+P1 code items landed the same day:
  `galvanized/Cargo.toml` (path deps + `[patch.crates-io]` six keyhive
  crates), `galvanized-nsh/src/{sync,keyhive}.rs` rewrite (wire enum,
  composite handler, upstream policy, ChangeId, periodic SUK sync, fetch
  retry), `plugin-subduction/src/protocol.rs` re-pin. PENDING: two-peer
  runtime smoke (ticket item 7) + grant-event completeness (item 8).

**Verified (2026-11-28, implementation):**
- EXECUTED: `cargo check --workspace` — green. `cargo test -p
  galvanized-nsh -p plugin-subduction` — 13 passed, 0 failed. `cargo fmt`
  on both crates.
- NOT RUN: the app itself; the two-peer grant→fetch smoke. No claim about
  runtime behavior yet — static port only.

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
- UPSTREAM MOVED under us (pulled 2026-11-28 15:35): subduction c5bde74→9715a47
  (~25 commits). `subduction_keyhive` is now (1) Keyline-ported (`a89482f`);
  (2) generic over the `KeyhiveAccess` trait (`access.rs:51-138`) with a ready
  `Keyhive` impl in `native.rs` (`19cddd1`) — plugging in our `Hive` is near-
  mechanical, and `add_member` grants automatically become gossiped events
  (the no more discarded-`AddMemberUpdate` problem is moot in this design);
  (3) policy changed: fetch ≥ Relay `policy.rs:72`, put checks the **REQUESTOR**
  ≥ Relay, not author ≥ Edit (`389da7f`, `policy.rs:74-78`) — galvanized's
  `KeyhivePolicy::authorize_put` requires Edit|Admin per-requestor and would
  wrongly refuse relayed commits + CGKA ops; must adopt upstream semantics;
  (4) `DocumentNotFound` variant deleted — pure power query now;
  (5) NEW e2e tests `subduction_keyhive/tests/e2e.rs` + `test_utils/node.rs`
  + `subduction_cli/tests/keyhive_e2e.rs` codify the exact two-peer
  grant→fetch reference flow. Keyhive side: `add_member_to_each` (batched
  grants, `ad48bc7`), `has_agent`/`has_key_for` (`4da8186`, `85e3b28`).
- Version deltas: galvanized pins crates.io subduction_core 0.21 / iroh 0.13 /
  sedimentree_core 0.17; pulled repo is 0.22 / 0.14 / 0.18 + subduction_keyhive
  0.14 (targets keyhive_core 0.12.3 = same code as galvanized's path deps).
  Tagged `v0.23.0-nightly.2026-11-28` (nightlies, not releases) — use path deps
  like keyhive already is, if crates.io lags.
- Diagnostic to confirm live: run the fetching peer with `RUST_LOG=debug` and
  look for `policy rejected outgoing sync` (B side) vs `policy rejected fetch
  request` / `peer reports we are unauthorized` (A side). RELAYED from source
  reading; not yet EXECUTED.

**Verified:**
- EXECUTED: reflog/git-log diffs for the pulls (subduction c5bde74→9715a47,
  keyhive 2f0f618→4fab17b); reads of post-pull `subduction_keyhive/src/policy.rs`
  (FETCH/PUT_POWER, requestor put, no DocumentNotFound), `access.rs`, `native.rs`,
  `tests/e2e.rs`, version tables; confirmed the `subduction_core` outgoing gate
  still exists (`subduction.rs:2380`).
- RELAYED (subagent-verified, spot-checked): Keyhive `access_for_doc` =
  pure local keyline-graph query (returns `Some(grant)` immediately after a
  successful local `add_member`, no content/CGKA dependency);
  `generate_doc` IDs are fresh random keys (dummy-heads collision ruled out);
  contact-card issuer bytes == `hive.id()` bytes.
