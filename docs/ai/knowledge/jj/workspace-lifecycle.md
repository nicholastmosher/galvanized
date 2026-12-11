# Workspace lifecycle: add, forget, remove, rename (jj 0.47.1)

**Learned:** 2026-12-11 · **Updated:** —
**Applies to:** jj 0.47.1 (installed toolchain)
**Confidence:** verified (read from jj's tagged source + this repo's on-disk
layout, 2026-12-11)
**Sources:** jj `v0.47.1`
`cli/src/commands/workspace/{rename,remove,forget}.rs` and
`lib/src/simple_workspace_store.rs`; this repo's `worktrees/agent0/.jj/`
layout; [`AGENTS.md`](../../../AGENTS.md) (Worktrees) and the
[`/flow` protocol](../../../.agents/skills/flow/SKILL.md) (2026-12-11).

## Model

A workspace is a working copy plus a working-copy commit tracked by name in
the repo view. A separate **workspace store** (`.jj/repo/workspace_store/`,
protobuf file `index`) maps each name to its on-disk directory, relative to
the repo root (e.g. `worktrees/agent0`) — that mapping is what
`jj --no-pager workspace list` displays. Shared repo state lives only under
the main (default) workspace's `.jj/repo`; every other workspace's
`.jj/repo` is a ~17-byte pointer file into it, so deleting a workspace
directory carries no shared repository state.

## The commands, operationally

- **`jj workspace add [--name <name>] <dest>`** (also `-r` for explicit
  parents, `-m` for the wc description): default name = directory basename;
  the new workspace inherits the current workspace's sparse patterns. In
  this repo's fleet protocol this is the only sanctioned creation, and only
  for a session's own workspace.
- **`jj workspace remove <name>…`** — removes the workspace from the repo
  **and** deletes its directory at the *recorded* path. Before deleting, it
  snapshots the workspace's tracked uncommitted changes into a commit
  (`SNAPSHOT OF REMOVED WORKSPACE <name>`, hidden, added as a head) —
  tracked work is never silently destroyed. It refuses as a clean no-op
  (hint: use `forget`) when the recorded path is unreachable, when the
  directory contains the repository (this is what structurally protects the
  `default` workspace), when the directory belongs to another repository,
  or when there is unsnapshotted content — typically non-empty ignored
  files (e.g. a built `target/`). There is no `--force` in 0.47.1.
- **`jj workspace forget [name]…`** — repo-side stop-tracking only; touches
  no files, and **intentionally leaves the recorded path entry in the
  store** (jj's own comment: harmless, ignored for untracked workspaces,
  healed when the name is reused). With no args it targets the *current*
  workspace. Unlike `remove`, it does not snapshot a dirty working copy
  first — the final wc commit is dropped from the view.
- **`jj workspace rename <new-name>`** — renames the **current** workspace
  only, and only its **name** (repo view + workspace store). It does not
  move the directory, and the recorded disk path keeps pointing at
  `worktrees/<old-name>/`. Consequences:

  - Daily work from the moved directory is unaffected (the workspace's own
    `.jj` travels with the directory; discovery is by CWD).
  - `workspace list` will show the new name with the old path.
  - A later `jj workspace remove` of that workspace refuses ("Cannot access
    workspace directory") because the recorded path no longer exists —
    at that point use `forget` + manual directory deletion.
  - So the rename-for-reuse recipe is: rename → `mv` the directory →
    verify (`jj --no-pager workspace list`, `jj st` from the new path).

## Re-verification recipe

These facts were established by reading jj's `v0.47.1` source. To re-check
a claim cheaply: `jj --no-pager workspace list` (shows the store's
name→path mapping); on 0.47 the `jj help workspace::<subcommand>` spelling
is not valid — use `jj --no-pager <subcommand> --help`.
