# The RichEditor own-session port (galvanized-nsh, design2, 2026-12-13)

**Learned:** the nsh-base 0.8.1 rich editor CAN be driven by the app with
its OWN `EditorSession` — the first feasibility read (2026-12-13) claimed
three blockers (commands, geometry, tables) and was wrong: the capabilities
live one lever deeper, on the session the app constructs itself.

- `EditorSession::new(state, NodeViews::new())` is pub: build
  `ExtensionManager::with_core(vec![kit::starter_kit(), kit::table_kit()])`
  → `.schema()` → `EditorState::create(EditorStateConfig::new(schema)
  .plugins(starter::plugins(&schema)).doc(node))` and pass
  `RichEditorProps.editor = Some(session)`. Tables ride `table_kit()`; the
  starter alone lacks them (the TSX demo used TableKit).
- `session.run(&BoxCommand)` runs the block-type + conversion commands
  (`commands::{command, set_node, wrap_in, chain, …}`); `node_rect(pos)` /
  `coords_at_pos(pos)` answer for the `content_layer` margin-handle overlay
  (its documented use). 0.9.0 is not required for any of this.
- Caveat: the component API (`RichEditorApi`) exposes only
  focus/blur/doc_json/state_json/selection/set_doc_json/insert_text/
  set_selection — hold the session yourself for `run`/`node_rect`.
- Filing: this became ticket `003/011`
  (`docs/ai/tickets/003-nsh-ui-flows/011-rich-editor-block-editor.md`).
