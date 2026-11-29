# Handoff — cross-session continuity

> Refreshed each session. Overwrite old content — this is scratch, not record.
> Durable decisions go in `DECISIONS.md`; durable traps in `KNOWN_TRAPS.md`.

## Session: 2026-11-28 — subduction/keyhive access control (005 → done; 006 → implemented)

**Working on:** End-to-end access control over Subduction/Keyhive in
`galvanized-nsh`. 005 (SUK event-sync port) ruled + implemented +
runtime-verified by Nick's own two-peer smoke. 006 (write-side enforcement,
Option 1) implemented at compile level; runtime smoke pending.

**Started from:** AGENTS.md, docs/ai, memory tail, `galvanized-nsh` source,
subduction `9715a47` + keyhive `4fab17b` (pulled 2026-11-28).

**Live tree state:** uncommitted work — Cargo.toml/lock, `galvanized-nsh`
(sync.rs rewrite: SUK arm + materializer; keyhive.rs ChangeId; ui/mod.rs
guard + fetch retry), plugin-subduction re-pin, tickets 005/006, memory
updates.

**In flight:**
- 005 DONE (`DECISIONS.md` 2026-11-28 Q1–Q5; Nick's smoke ✓).
- 006 IMPLEMENTED (`DECISIONS.md` 2026-11-28 second entry — Option 1).
- PENDING 006 runtime smoke: grant **Read** → Read peer's edit must NOT
  render on other peers (expect `sync: dropping item (author holds < Edit...)`
  warns); grant **Edit** → renders; editor shows read-only below Edit.
  Note `fetch_document` now uses `load_and_watch` (also registers push
  subscriptions — first step of ticket 004's live sync).
- 004 (live sync / change-level commits) is the natural next ticket work;
  materialization granularity + revocation watermarks are ratified as
  prototype-grade until then.

**Verified:**
- EXECUTED: `cargo check --workspace` green; `cargo test -p galvanized-nsh
  -p plugin-subduction` — 15 passed (incl. new `render_filter_gates_by_power`:
  Admin renders / Read drops / unknown drops, with real signed items).
- COMMITTED (window, with Nick; tree clean): `689c5bb` Port SUK sync;
  `39eb477` + `fc42488`; `e4d99fa` materialization + guard; `e002bd2a`
  render-filter tests; `b9cd89de` ticket 004 refresh.
- NOT RUN: 006's UI-level two-peer smoke (Read edit → not rendered on
  others; Edit grant → renders; editor read-only below Edit) — needs the
  app running with two peers.

**Handing to next session:**
- Run the 006 smoke (two peers, Grant Read vs Edit vs revoke cases).
- Then 004 (live-document sync): fragment-level commits, watermark-aware
  materialization; the heads-observer refetch can become a direct
  `load_and_watch` consumer.
- Upstream ask candidate (not filed): expose a public collecting loader
  with authors (`initial_load_complete` is crate-private; our 5s window is
  the workaround documented in ticket 006).
