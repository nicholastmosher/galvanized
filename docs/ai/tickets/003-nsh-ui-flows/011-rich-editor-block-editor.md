# 011 — RichEditor-backed block editor over the synced documents

**Status:** IN_PROGRESS — step 1 (session + mount) landed 2026-12-13
**Depends on:** 003/010 (design-system overhaul: the `ui/` vocabulary, theme, persistence hop this builds on)
**Blocks:** —

## Why

The document editor needs a block editor the way `longbridge/nsh`'s
`examples/gallery/demos/BlockEditorDemo.tsx` shows it: one text surface where
paragraphs, headings (h1–h6), bullet lists, ordered lists, to-dos
(checkboxes), quotes, code and tables are blocks, a `/`-menu to turn a block
into another kind, a handle in the margin that grabs and reorders a block,
and a floating toolbar on a selection. Typed text must not jitter the way the
value-pumped inputs did.

The current in-tree editor is a hand-rolled per-block list
(`ui/mod.rs::block_editor_view`) over the `block_editor: [...]` automerge
field (one child object per block: `kind`/`text`/`checked`/`rows`). It has
two problems: typing re-runs the whole row list (the input jitter — the
`dynamic` re-reads the blocks on every keystroke because the per-row value
bindings read the same `Signal<DocData>`), and kinds beyond the seeded ones
have no conversion affordance (`/` menu). A platform bump to nsh 0.9.0 was
proposed for this (chat, 2026-12-13) and is **not needed** — the capabilities
are already public on nsh 0.8.1 one level deeper than first read: the app can
construct and own the editor's session itself.

## Current state (anchors — re-derive before leaning on)

Anchors re-derived against `worktrees/design2` (this ticket's workstream;
landed state as of commit `a0337d02` — block editor) and verified against
the published `nsh-base-0.8.1` sources in `~/.cargo/registry/src/…/nsh-base-0.8.1/`:

- `crates/galvanized-nsh/src/lib.rs` — `Block` (`kind`/`text`/`checked`/`rows`,
  `Hydrate`+`Reconcile`) and `DocData.blocks: Option<Vec<Block>>`
  (the `block_editor: [...]` automerge field).
- `crates/galvanized-nsh/src/ui/mod.rs` — `block_editor_view`,
  `block_row`, `block_field`, `table_cell`, `todo_check`, `add_block_row`
  (the hand-rolled list this ticket replaces), and `typed_editor_view`
  (its mount point).
- `crates/galvanized-nsh/src/lib.rs` — `persist_special_doc` /
  `spawn_persist_special_doc` (the persistence hop; the editor's writes
  must ride it — landing `6a9acc0f`), and `spawn_vault_snapshot` /
  `vault_snapshot` (the inline-awaitable split).
- nsh-base-0.8.1 (verified in the registry sources):
  - `rich_editor::view::{RichEditorProps, RichEditorEvent}` —
    `#[component(methods = RichEditorApi)]`; props include `editor` (a
    session the APP may own), `content`, `plugins: Vec<SharedString>`,
    placeholder/focus classes, and **`content_layer`** ("a block's handle
    in the margin" is the documented use); events
    `Change(RichEditorChange{revision})`, `SelectionChange`,
    `ContentSizeChange`, `PasteFiles`, focus/blur.
  - `view::session::{EditorSession, NodeViews}` —
    `EditorSession::new(state: EditorState, node_views: NodeViews)` **pub**;
    `run(&BoxCommand)` **pub** (the block-type commands);
    `node_rect(pos)` / `coords_at_pos(pos)` **pub** (the geometry the
    handle layer needs).
  - `rich_editor::extensions::{ExtensionManager, kit}` —
    `ExtensionManager::with_core(vec![kit::starter_kit(), kit::table_kit()])`
    → `.schema()`; the starter covers paragraph, `heading` (level),
    `blockquote`, `bulletList`/`orderedList`/`listItem`,
    `taskList`/`taskItem` (carries `checked`), `codeBlock`, image, the
    common marks, `typography`, history, trailingNode; markdown shortcuts
    come via `extensions::markdown`; tables via `table_kit()`.
  - `rich_editor::state::{EditorState, EditorStateConfig}` —
    `EditorStateConfig::new(schema).plugins(plugins).doc(node)`.
  - `rich_editor::formats` — PM-JSON in/out (`doc().to_json()`,
    `schema.node_from_json`), plus markdown/text/html.
  - `rich_editor::commands` — `command("setParagraph")`, `set_node`,
    `wrap_in`, `chain`, the registry (`BoxCommand`).
  - The reference demo: `longbridge/nsh/examples/gallery/demos/BlockEditorDemo.tsx`
    (1276 lines; TSX over the same API surface — its `Block` list, handle
    layer and `/` menu are the shape to port).

**The first read of this feasibility (2026-12-13) was wrong about three
"blockers"** — `EditorSession::new`, `run`, `node_rect` are all public on
0.8.1; a platform bump is not required. (Ruled by Nick 2026-12-13: build
the own-session port on 0.8.1.)

## Mechanism

Build the demo's editor in Rust on the app's own session, backed by the
automerge documents:

1. **Own the session.** When the document editor opens:
   `ExtensionManager::with_core(vec![kit::starter_kit(), kit::table_kit()])`
   → `.schema()`; `EditorState::create(EditorStateConfig::new(schema)
   .plugins(starter::plugins(&schema)).doc(node))` with `node` = the
   current blocks serialized to a ProseMirror document (codec below);
   `EditorSession::new(state, NodeViews::new())`. Hold the session in a
   `Stored` for the editor's lifetime; rebuild it only when the opened
   document changes identity (same-doc reorders/conversions go through a
   `set_doc_json` hop, listed as undoable changes).
2. **Codec: blocks ⇄ ProseMirror JSON.** The canonical store remains the
   automerge `block_editor: [...]` list (Nick's requirement: the blocks
   live in the automerge document, child objects per block — ruled
   2026-12-13).
   - blocks → PM: `text` → `paragraph`; `h{n}` → `heading{level:n}`;
     `quote` → `blockquote`; `bullet`/`ordered` → one list node per run of
     consecutive same-kind blocks, one `listItem`/paragraph per item;
     `todo` → `taskList`/`taskItem` (carry `checked` in the item's attrs);
     `table` → `table > tableRow > (tableHeader|tableCell)` with cell
     paragraphs.
   - PM → blocks: the inverse walk of the top-level nodes; lists merge into
     one block per list node (item lines carried in the block's text),
     `taskList` items keep `checked`, tables keep `rows`.
   - Roundtrip identity is the acceptance bar: blocks → PM → blocks is the
     identity function for every block the editor itself produces.
3. **Mount + write-back.** `RichEditor` with `props.editor = Some(session)`,
   `content_layer` = the app's handle layer, placeholders on. On
   `RichEditorEvent::Change` (revision-stamped): `doc_json()` → PM → blocks
   → diff against the current list → write through `DocView::update` and
   hop through `persist_special_doc` (existing) — only when actually
   different (a `set_doc_json` round emits a Change too; the diff guard
   breaks the echo loop).
4. **The handle layer.** `content_layer` places the app's children in the
   content box's points, where `node_rect(pos)`/`coords_at_pos(pos)` answer.
   Grip per top-level block at its block's left margin (hover-revealed, as
   the demo; press-and-move is the demo's grab). Verify against 0.8.1's
   `render.rs` which internal `EventKind`s reach the component
   (`MouseMove`/`PressDown` are wired internally); fallback: grab → ↑/↓
   movers (the shipped phase-5 interaction) with the grip positioned
   per-node via `node_rect` instead of per-list.
5. **The `/` menu + conversion + selection toolbar** (demo parity, ordered
   by value): the block-type conversion menu on `/` (Tiptap's `suggestion`
   is in `extensions`; the menu itself is app UI fed the candidates),
   applying via `session.run(&command)`, then the selection floating
   toolbar (bold/italic/strike/code, `commands::base`). Deferred to a
   follow-up if the editor lands first without them — mark in the landing
   notes.
6. **Jitter**: structurally gone — typing happens natively in the
   RichEditor and only a revision-stamped change reaches Rust; the
   automerge write is post-keystroke. The hand-rolled per-block views
   (`block_row`/`block_field`/`table_cell`) come OUT with this landing.

## Design questions for Nick

None — proceed as proposed once Nick reviews. (The one prior open question —
platform bump vs 0.8.1 — was resolved 2026-12-13: no bump.)

## Verification

- `cargo fmt` / `cargo clippy -p galvanized-nsh --all-targets` /
  `cargo test -p galvanized-nsh` after each numbered step.
- **Codec unit tests**: blocks → PM → blocks identity for every kind
  (including a taskList with mixed checks and a 2×3 table), and legacy-body
  seeding.
- **Editor behavior**: runtime smoke — open a document, type (no cursor
  jitter over sustained typing), `/`-menu conversion, grip reorder, table
  edit; restart the app and confirm blocks + the petname header persist
  (`persist_special_doc` already covered by
  `contacts_persist_through_persist_special_doc`).
- **Echo guard**: a `set_doc_json` round must not grow the automerge doc
  (assert the change-count is unchanged headlessly where feasible; else
  assert via tracing that no second write follows).
