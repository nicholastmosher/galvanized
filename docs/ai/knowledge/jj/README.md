# jj — Jujutsu VCS

**What:** the VCS galvanized runs on; the repo is jj-colocated (`.jj` +
`.git`), parallel work happens in jj workspaces checked out under the
ignored `worktrees/` directory.
**Version in use:** `jj` 0.47.1 (installed toolchain as of 2026-12-11).
**Canonical docs:** <https://jj-vcs.dev/docs/> · source
<https://github.com/jj-vcs/jj> (tag `v0.47.1` when quoting behavior).
**Notes:**

- [workspace-lifecycle.md](workspace-lifecycle.md) — `workspace add` /
  `forget` / `remove` / `rename` semantics verified from the 0.47.1 source,
  including the directory-pointer layout and the rename stale-path trap;
  the fleet protocol that binds them is
  [`.agents/skills/flow/SKILL.md`](../../../.agents/skills/flow/SKILL.md).
