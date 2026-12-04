# Handoff — cross-session continuity

> Refreshed each session. Overwrite old content — this is scratch, not record.
> Durable decisions go in `DECISIONS.md`; durable traps in `KNOWN_TRAPS.md`.

## Session: 2026-12-03 addendum 3 — Q5-a follow-up: combined-ticket / address-book scoping (no code)

**Nick's ask:** port the `yto`-workspace arc (combined Contact+Connection
ticket with mutual consent; single copy/paste; contacts/0 protocol;
address-book UI) onto the current tree, plus a first-class Contacts UI
where an Iroh endpoint is just a contact field (rotatable + notify).
Investigate + scope only; decisions return to Nick.

**Investigated:** rev `ytolosvy` (workspace branch, forked at `zyvw`
pre-005): `ywur` combined cards → `unyw` single copy/paste → `xvrl`
mutual consent (session stays up; InviteRequest oneshot; decline closes)
→ `pkol` status bridge + two-peer dial test → `suwl` `galvanized/contacts/0`
card-exchange protocol. Contacts UI: tabs + address-book rows + per-
contact page (alert_dialog is available in nsh-base 0.5.1). iroh 1.5.0
(Nick's fork): `Endpoint::builder().secret_key()` exists — unchecked
secret ⇒ **the endpoint ID rotates every launch today**; directory-doc
connection cards are stale right now; warm re-dial cannot survive a
restart until the secret persists.

**Written:** `docs/ai/tickets/003-nsh-ui-flows/` — INDEX + verbatim 001
+ 002 (from `yto`, rulings intact) + NEW `003-one-ticket-contacts-
endpoint-identity.md` (DRAFT): the ported design A–F and decisions
D1 carrier (directory-doc fields ★ vs per-contact docs vs both),
D2 ticket shape (`{keyhive_id, endpoints}` + contacts/0 ★ vs bytes-
embedded), D3 tabs ★ vs dashboard graft, D4 endpoint secret home (vault
payload ★ vs data-dir file), D5 rotation/notify scope (persist + rotate
+ dial-notify ★ vs gossip now vs later), D6 port mechanics (fresh
reconciled ★ vs cherry-pick).

## Session: 2026-12-03 — ticket 008: restart root cause fixed; masking + per-peer dirs

> Same-day addendum: Nick reported docs appearing 5–10s late after
> restart. Fixed immediate: the startup sweep now uses
> `SyncHandle::materialize_local` (stops at the `StorageChecked` scan
> marker — every on-disk item precedes it by upstream contract — instead
> of the 5s peer-window) and `SyncHandle::create` no longer awaits relay
> `online()` on the boot path. Restart tests re-exercise the boot
> primitive.
>
> Same-day addendum 2: Q5-a LANDED — the namestore + directory are real
> sealed app docs. `ensure_special_documents` (lib.rs) mints on first
> boot / adopts on restart; identification via the vault payload's
> `namestore_doc`/`directory_doc` anchors (agent decision: fails closed
> — a pointer that fails to materialize degrades with a warning, never
> re-mints; alternatives: content-marker scan, directory self-reference).
> Boot routes the two ids to NameStoreBinding/DirectoryBinding; petnames,
> contact records (incl. connection cards, upsert-keeps-unknown-fields),
> warm re-dial after boot, petname-decorated doc list; heads pushes merge
> into the bindings. Headless restart test
> `namestore_and_directory_persist_across_restart` green. Verified
> EXECUTED: vault 8 / store 5 / nsh 34 tests, fmt clean, workspace check
> green. Surface to Nick next session: the vault-pointer decision
> (rationale in ticket 008 item 6).

**Working on:** ticket 008 (Persistence), after Nick's runtime smoke: vault
create persists + unlocks on next session ✓, but **created documents do not
persist**; password fields unmasked; two peers conflict on one data dir.

**Started from:** AGENTS.md boot (STATE/DECISIONS/KNOWN_TRAPS/HANDOFF),
`galvanized-nsh` + `galvanized-store` + `galvanized-vault` sources, ticket 008.

**Root cause (docs not persisting) — found and fixed:**
- Headless restart tests (new, `crates/galvanized-nsh/src/sync.rs` mod
  `restart_tests`) prove the whole create→doc→snapshot→reopen→sweep path
  passes when the vault archive is refreshed after doc creation.
- Third test `doc_commits_without_a_vault_snapshot_do_not_materialize`
  locks the mechanism: commits land in redb immediately; **content keys
  only ride the vault archive snapshot**; with a stale snapshot the
  restarted node lists the sedimentree id yet `fetch_document` → None
  (ciphertexts park, nothing renders). Doc creation/publish had NO
  snapshot hook — only the 20s fallback.
- Fix: `spawn_vault_snapshot` after `create_document` Ok and after each
  successful auto-republish (`ui/mod.rs`). Trap recorded in KNOWN_TRAPS.

**Also this session:**
- **Live-sync heads loop restored** (`spawn_session_boot`, lib.rs): the
  RemoteHeads receiver loop (coalesce → per-doc refetch → CRDT
  `merge_remote`, ticket 004 / KNOWN_TRAPS) was dropped by commit
  `420ab17f`'s boot restructure; restored from `123fcf8b`, adapted.
- **Password masking:** `.masked(true)` + `auto_fill(NewPassword/Password)`
  on the vault screen inputs (`nsh-core 0.5.1` already supports both;
  macOS maps to NSSecureTextField). Removed the stale "not available"
  comments.
- **Per-peer dev data dirs** (Nick's request): `galvanized_store::data_dir`
  resolves CLI `--data-dir <path>` / `--peer <label>` (bin/main.rs sets
  the override before app boot) → `GALVANIZED_DATA_DIR` env →
  `GALVANIZED_PEER` env → `<data_dir>/galvanized-nsh`. Resolves the
  multi-peer conflict: redb holds an exclusive file lock per data dir
  (redb 4 `DatabaseAlreadyOpen`), so peers need separate dirs
  (`--peer 2`, `--peer 3`, …). Unit test `data_dir_resolution_priority`.
- **Dead code removed:** unused `on_create`/`on_unlock` handlers in
  `App()` (duplicated the live inline vault-screen flow) and the unused
  `spawn_vault_snapshot_ui` wrapper.

**Verified (EXECUTED):**
- `cargo test -p galvanized-store -p galvanized-vault` — 12 passed
  (5 fs+paths, 7 vault).
- `cargo test -p galvanized-nsh` — 27 passed incl. the 3 restart tests
  (need Iroh relay network, like the app).
- `cargo fmt --check` — clean. (Clippy NOT run — standing 2026-07-30
  ruling.)

**Handing to next session:**
- Runtime smoke on Nick's machine: restart the app, create docs, quit,
  relaunch → docs reappear (expect fixed). Two peers with `--peer 2`
  etc. running side by side.
- Ticket 008 remainder: namestore + directory as real sealed docs (Q5),
  UI wiring for them, snapshot cadence polish.
- Deferred smalls: guard hook on grant events (instant can_edit flip);
  upstream asks (public collecting loader; FsKeyhiveStorage promotion).
