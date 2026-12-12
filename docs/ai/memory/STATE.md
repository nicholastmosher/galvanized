# State — the current arc

> **Maintained in place**, not appended. A later session should read this and
> know what's in flight right now. Update it when the arc shifts; don't grow it
> as a log (the README is the log).

## Fleet waves — implementation plan in flight

The live implementation plan for the agent fleet working the open tickets in
arcs `002-subduction-keyhive-exploration` + `003-nsh-ui-flows` is maintained in
[`../FLEET_WAVES.md`](../FLEET_WAVES.md) (group briefs, waves, gates,
verification/landing protocol, resume protocol). **Read it before picking up
any ticket below.** Current position, refreshed on every landing or gate
answer: **Wave 1 fully unblocked, not started** — `vault-ceremony`,
`iroh-bandwidth-telemetry`, `share-flow`. Wave 2 awaits G2 (`doc-naming`:
name required at creation?) and G3 (`redial-cadence`: cadence/placement/
copy). **Resolved 2026-12-11:** G1 (the share frame carries the anchor
only) and G4 (cargo check verified to run from jj worktree workspaces —
the 2026-12-10 finding is obsolete). 003/004 gossip discovery is **tabled**
(Nick, 2026-12-11).

## Last known position (from README 2026-07-29)

Galvanized is **moving off Zed**. As of the latest dev-log entry:

- Galvanized is now its own independent application, built on
  **gpui-component** (no longer a plugin running inside the Zed editor).
- A **minimal reproduction of Zed's Workspace** was created in-repo as
  `galvanized-core`: resizable left panel + main view.
- Current goal: **recreate Zed's Panes** — the tabbed, splittable views that
  host arbitrary items. In-tree: `galvanized-core` has `Workspace`, `Pane`,
  `PaneGroup`, `Item`, `ItemHandle` (drag/drop split, tab bar). This is the
  active arc.
- Porting Zed-UI components to gpui-component equivalents. Known remaining:
  **ContextMenus and PopoverMenus**, maybe more. The key gotcha: Zed's
  `ActiveTheme` panics on the missing global; use gpui-component's
  `ActiveTheme` + `cx.theme()`.

## What compiles / runs today

- `cargo run` launches `gzed` (`crates/app-galvanized`). Entry:
  `application().add_plugin(gzed::init).run()`.
- Plugin stack order is set in `crates/app-galvanized/src/lib.rs`.
- Vault (sqlx/sqlite, capsec) and Willow (MemoryStore) init; the vault
  create/unlock/list flow works end-to-end (`plugin-galvanized::Galvanized`).
- Chat (`plugin-chat`) builds and renders as a `galvanized_core::item::Item`;
  samod/automerge live sync works once peers rendezvous (mind the doc-id race).
- p2p (`plugin-p2p`) is constructed per-Profile; `plugin_p2p::init` is a no-op.

## What does NOT work / is not wired

- Willow is **in-memory only** (`MemoryStore`); the on-disk path is built but
  unused.
- Observability export (OTLP/Loki) is **commented out**; only `fmt` logging.
- `plugin-connections` and `plugin-theme-palette` are **not in `gzed::init`**.
- The `Willowize`/`EntryHandle` unified handle is a commented-out seam.
- The vault's timed/revocable capability wrapper is a TODO.

## Likely next (read as "if you're picking up the thread, look here first")

1. Finish `galvanized-core` Panes to parity with what Zed's Panes did for this
   app (splitting, item moves, activation — much is already there in
   `pane.rs`/`pane_group.rs`; verify against the use-cases the app plugins
   need).
2. Port the remaining Zed-UI components (ContextMenu, PopoverMenu) to
   gpui-component, removing any remaining Zed-`ActiveTheme` usages.
3. Pick up an open question from [`OPEN_QUESTIONS.md`](OPEN_QUESTIONS.md) only
   after the Pane/porting arc is stable — and only with Nick's go-ahead on the
   design.

## Pending decision: Subduction + Keyhive + Onomancy adoption

**Adoption is DECIDED** (Nick, 2026-11-10 — see `DECISIONS.md`): Galvanized
will use Automerge / Autosurgeon / Subduction / Keyhive / Onomancy. This
supersedes arc `001`'s from-scratch `galvanized-sync` ruling. Arc
[`002-subduction-keyhive-exploration`](../tickets/002-subduction-keyhive-exploration/)
now holds the implementation investigation:

- **001** (Subduction + Keyhive exploration) — DECIDED.
- **002** (Onomancy name system) — still DRAFT; the naming-layer adoption
  shape is not yet ruled in detail (petnames first? `@dns` in scope?).
- **003** (Iroh `ProtocolHandler` for Subduction) — IN_PROGRESS;
  probes DONE, implementation LANDED (2026-11-10). `galvanized-sync`
  now ships `SubductionHandler` (the iroh `ProtocolHandler`) +
  `SubductionSync`/`cx.sync()` GPUI entity seed + `dial`, with
  `GalvanizedPolicy` (permissive connect, deny-all fetch/put),
  `MemorySigner` placeholder, `GalvanizedSpawn`/`GalvanizedTimeout`
  over the tokio runtime. Full `cargo build --workspace` green.
- **004** (live-document sync) — IN_PROGRESS; blocked until 005 opens
  the fetch/put gates.
- **005** (`suk-keyhive-event-sync`) — **DONE**: implemented (path deps +
  patch, wire enum, composite handler, upstream `HivePolicy`, `ChangeId`,
  periodic SUK sync, fetch retry) and **runtime-verified by Nick's
  two-peer smoke (2026-11-28)**: connect ✓, contacts ✓, create + grant ✓,
  fetch works iff granted ✓, fetch refused iff not ✓. The smoke then found
  the write-side gap → ticket 006.
- **006** (`write-side-enforcement`) — **DONE**: implemented (render
  filter over `load_and_watch` streams dropping authors < Edit; editor
  read-only below Edit; enforcement core unit-tested) and **runtime-
  verified by Nick's smoke**: read-only peer still received live sync
  (push subscriptions work), Read → Admin escalation propagated within a
  minute, re-fetch flipped the peer to editable (guard recompute on
  doc-list change, as documented). Transport put gate unchanged (Q2-A).
  Remaining nuance (no ticket): guard re-trigger could hook grant events
  for an instant flip without re-fetch. Whole-doc snapshot granularity +
  simplified revocation retention were 004's remainder — now addressed by
  the 004 item-1 landing below.
- **004** (`live-document-sync`) — **DONE** (2026-11-28): items 1 (change-
  level commits, `decompose.rs`) + 2 (delta-only publish,
  `DocHandle.published_heads` + empty-snapshot anchor) landed and
  runtime-verified (Nick's smokes incl. delta typing + reading live on
  read-only peers); typing-jitter fix (CRDT-merge never replace;
  coalesced heads batches; per-doc refetch — see KNOWN_TRAPS). Optional
  items declined with findings (level-1 rendering: automerge cache is
  call-order dependent — pinned by
  `decompose_large_document_stays_change_level`; persistent consumer:
  stream-push semantics unverifiable headlessly). 23 crate tests green.
  **The exploration arc's sync/auth substrate is complete.**
- Next arc: **ticket 007 — E2EE content — DONE**: runtime-verified by
  Nick's **four-peer smoke** (A/B/C/D): A→C Edit decrypts + renders ✓;
  A→B Relay syncs-but-no-render ✓ (by design); **true relay hop — D
  granted Edit, fetched through B ONLY, and DECRYPTED** (B relayed
  ciphertext it cannot read; SUK convergence reaches relay-borne peers).
  Implementation summary: per-change block sealing (Q1), CommitId in the
  automerge domain (Q2), two-phase real-content-heads seeding (Q3),
  cards-before-grants + loud skipped-reader warnings (Q4), upstream
  enforcement posture (Q5 — crypto gives confidentiality/forward secrecy
  at revocation, NOT write permission). Headless test
  `e2ee_seal_travels_via_events_and_reader_decrypts` (reader decrypts pre-
  and post-churn eras; Relay excluded; revocation window) — 24 green.
- Next arc: **ticket 008 — Persistence — IN_PROGRESS**: Q1 RedbStorage /
  Q2 FsKeyhiveStorage copy / Q3 vault refinement CONFIRMED (Argon2id +
  AES-256-GCM-SIV payload wrapping signing key + keyhive archive
  snapshot; sqlite registry; events stay unencrypted-on-disk — they're
  already safe at rest), Q4 sedimentree-sweep, Q5 A (namestore +
  directory as real sealed docs; app-on-Onomancy details in ticket).
  **Framework separation (ruled)**: components built as pure Rust crates
  with thin NSH wrappers. **LANDED: crates/galvanized-vault** (Argon2id +
  AES-256-GCM-SIV crypto, sqlite registry, archive snapshots; 7 tests)
  **+ crates/galvanized-store** (FsKeyhiveStorage copy per Q2, paths +
  StoreBundle over RedbStorage; 5 tests) **+ the nsh wrapper** (vault
  create/unlock screens with masked passwords, SyncHandle over
  StoreBundle, ingest_from_storage, restore via try_from_archive,
  startup sweep, live-sync heads loop, snapshot hooks; 27 nsh tests —
  3 are headless cross-restart persistence tests). **Root cause found +
  fixed (2026-12-03)**: Nick's smoke showed vault persists/unlocks but
  created docs vanish on restart — commits persist to redb, but content
  keys only ride the vault archive snapshot, and doc creation/publish had
  no snapshot hook (the 20s fallback loses them on quick exit). Fixed:
  spawn_vault_snapshot after create_document + after successful
  auto-republish (trap recorded in KNOWN_TRAPS). Also restored: the
  live-sync heads loop (CRDT-merge on remote push) dropped in commit
  420ab17f's boot restructure; and per-peer dev data dirs — `--peer
  <label>` / `--data-dir <path>` CLI flags + GALVANIZED_PEER /
  GALVANIZED_DATA_DIR env (`galvanized_store::data_dir`) so multiple
  peers don't file-lock the same redb. **Boot made immediate
  (2026-12-03)**: docs had appeared 5–10s late (relay `online().await`
  + the 5s peer-round window per swept doc); the sweep now uses
  `materialize_local` (stop at the `StorageChecked` scan marker;
  upstream contract: on-disk items precede it) and boot no longer
  awaits relay. **Namestore + directory docs LANDED (Q5-a, agent
  decision surfaced to Nick)**: both are real sealed app docs (same
  publish/materialize path; delta republish on local writes); minted on
  first boot, adopted on restart; boot identification via the vault
  payload's `namestore_doc`/`directory_doc` anchors (chosen over
  content-marker scan / directory self-reference — fails closed,
  no split-brain re-mint); petnames + contact records (incl. connection
  cards for warm re-dial) live in them; doc list shows pinned petnames;
  headless restart test green. Existing vault rows (no pointers) mint
  the pair on their first boot after this upgrade. **REMAINS: runtime
  multi-peer restart smoke** w/ per-peer dirs, Q2 compact cadence
  (`compact` + archive threshold never wired), namestore-driven remote
  fetch triggers, bookmarks/display-name/record deletion (by scope).
  **NEW arc: `tickets/003-nsh-ui-flows` (active).** Nick ruled item A
  (combined ticket + consent + contacts/0 protocol) on 2026-12-03 and it
  LANDED incl. the ported two-peer dial test; **item C (endpoint
  identity) LANDED 2026-12-05** — the Iroh endpoint secret persists in
  the vault payload (`endpoint_secret` + queued `endpoint_next`; boot
  mints/promotes/binds), rotation is an explicit "Get a New Address"
  button that queues and applies at next launch (Nick: an Endpoint ID
  is like a phone number — rotating means freshly making connections
  again), the contacts/0 exchange is now SYMMETRIC (endpoint lines
  travel both ways, so the answering side of any introduction holds a
  redialable ticket) and boot redials teach a post-rotation number to
  every contact; unreachable contacts surface on the dashboard.
  Answering-side records hold identity + a exchanged ticket now.
  **Item B's first slice LANDED 2026-12-05** (D1-a + petname-as-record-field
  + D3-three-tabs ruled "Go ahead"): directory schema v4 with petname/
  phone/email/notes on the record; per-contact status bridged from the
  existing connect/disconnect channels; the address book renders
  pressable rows (status dot + petname → display name → short key +
  state) and the FULL per-contact page (ticket 002 port): their-ticket
  [Copy] + [Redial] (unified `spawn_dial_and_bookkeep` for paste/boot/\
redial), petname set/remove, private phone/email/notes editor (write-
through), shared-documents probe (`access_for_doc` per doc, read-only),
Remove Contact (`revoke_member_everywhere` + idempotent record removal;
failures surfaced, removal continues); namestore reads fixed to tracked
(signal-copy-out-of-Stored). B remainder: the three-tab split + hover
popups. Then: Onomancy 002 scope ruling, domain-modeling UX,
  ARCHITECTURE refresh, Willow-era open-questions consolidation.

## Don't (without checking with Nick)

- Don't start the Willow persistence switch, the chat-onto-profiles rework, or
  the capability-caching wrapper without a design conversation — these are
  shape-shaped decisions.