# Handoff — cross-session continuity

> Refreshed each session. Overwrite old content — this is scratch, not record.
> Durable decisions go in `DECISIONS.md`; durable traps in `KNOWN_TRAPS.md`.

## Session: 2026-11-28 — subduction/keyhive arcs 004–007 DONE; 008 persistence in flight

**Working on:** 003–007 all DONE and runtime-verified (the 007 four-peer
smoke included the **true relay hop**: D fetched/decrypted through Relay-only
B). **Ticket 008 (Persistence) IN_PROGRESS** — all decisions ruled
(Q1 RedbStorage; Q2 copy CLI's FsKeyhiveStorage; Q3 vault refined design
confirmed; Q4 sedimentree sweep; Q5 sealed namestore + directory docs).
**Framework-separation rule (Nick): pure core crates + thin NSH wrappers.**

**Started from:** AGENTS.md, docs/ai, memory tail, `galvanized-nsh` source,
subduction `9715a47` (v0.23.0-nightly) + keyhive `4fab17b` (keyhive_core
0.12.3) path deps.

**Live tree state:** clean through the 008 window (Nick commits; suggested
lines always provided turn-final).

**In flight:**
- **LANDED:** `crates/galvanized-vault` (pure; Argon2id + AES-256-GCM-SIV
  crypto w/ session reseal, sqlite `vaults` registry, payload = signing key
  + keyhive archive snapshot; 7 tests) + `crates/galvanized-store` (pure;
  `FsKeyhiveStorage` copied from the CLI per Q2, `paths::StoreBundle` over
  RedbStorage + data dir; 4 tests). Vault critical exercise + refined
  design + app-on-Onomancy details live in ticket 008 §Q3/§Q5.
- **REMAINS (nsh wrapper, thin):** unlock/create screens over the vault;
  `SyncHandle`/`KeyhiveProtocol` over `StoreBundle` (Redb + FsKeyhive);
  `ingest_from_storage()` before engine build; `KeyhiveHandle::restore`
  via `try_from_archive` (archive↔signer binding); startup sweep +
  namestore/directory docs (sealed app-doc path) + doc list from
  namestore; snapshot cadence (membership changes, card generation,
  lock/exit); headless restart + `try_from_archive` tests; two-peer
  restart/kill-smoke.
- Then: Onomancy 002 scope ruling, domain-modeling UX, ARCHITECTURE.md
  refresh, Willow-era OPEN_QUESTIONS consolidation.
- Deferred smalls: guard hook on grant events; upstream asks (public
  collecting loader; FsKeyhiveStorage promotion into subduction_keyhive).

**Verified:**
- EXECUTED: `cargo check --workspace` green; `cargo test -p
  galvanized-vault -p galvanized-store` — 11 passed (4 fs + 7 vault incl.
  snapshot-survives-reopen); `cargo test -p galvanized-nsh
  -p plugin-subduction` — 24 passed.
- RUNTIME (by Nick): 005/006/004 scenarios; 007 four-peer smoke w/ relay
  hop.
- Git discipline in force (DECISIONS 2026-11-28 git entry): propose exact
  commit lines; Nick runs them.

**Handing to next session:**
- nsh wrapper implementation (REMAINS list above) — pure crates are the
  reference; remember FsKeyhiveStorage files hold events ONLY (archive
  secrets belong to the vault, Q3).
- Alongside: ARCHITECTURE.md refresh; Willow-era consolidation.
