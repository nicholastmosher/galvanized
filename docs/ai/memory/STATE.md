# State — the current arc

> **Maintained in place**, not appended. A later session should read this and
> know what's in flight right now. Update it when the arc shifts; don't grow it
> as a log (the README is the log).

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
- Next arc: **ticket 007 — E2EE content — IMPLEMENTED** (2026-11-28; all
  five decisions ruled — Q1 per-change blocks, Q2 CommitId stays the
  automerge change hash, Q3 two-phase real-content-heads seeding
  (anchor-commit at creation + `set_content_heads` per publish), Q4
  cards-before-grants + loud skips, Q5 upstream posture accepted). P0–P2
  landed: seal-at-publish (`try_encrypt_content`; blob = ciphertext KHE;
  commit head/parents = automerge domain), decrypt-at-render with
  parked-ciphertext retry over SUK, decrypt-specific error surfacing.
  Headless test `e2ee_seal_travels_via_events_and_reader_decrypts`
  (reader decrypts pre- and post-churn eras; Relay cannot; revocation
  window) — 24 crate tests green. **Pending: runtime two-peer smoke**
  (Read grant → decrypts live; Relay → ciphertext-syncs-but-no-render;
  revoke → future content undecryptable).
  Then: persistence seams (the restart/arrival-buffer item moves there),
  Onomancy 002 scope ruling, domain-modeling UX.

## Don't (without checking with Nick)

- Don't start the Willow persistence switch, the chat-onto-profiles rework, or
  the capability-caching wrapper without a design conversation — these are
  shape-shaped decisions.