---
name: flow
description: "Galvanized's concurrent-agent fleet workflow. Invoked as bare /flow (no name expected): you name yourself — up to four lower-case kebab words drawn from the task or ticket you're on — and work in a jj workspace of that name under worktrees/, claimed on demand. Run mutating git/jj commands only with CWD in your own workspace and only on revisions you own; harvest your session's learnings at task end; after your work lands on main, clean up dangling workspaces or rename yours for the next task. Coordinate through Nick, not side channels. Also load when asked how the flow / fleet protocol works."
---

# /flow — Galvanized's concurrent-agent workflow

Galvanized runs multiple cooperating agents, each working in its own
[jj workspace](https://github.com/jj-vcs/jj) under the repo's ignored
`worktrees/` subdirectory. This skill is the operating manual for that fleet:
it defines your identity, your territory, your workspace's lifecycle, and the
exact command rulebook. It layers on top of
[`AGENTS.md`](../../../AGENTS.md) — everything there still applies except
the specific amendments listed in "Precedence" below.

## Step 0 — Name yourself, then claim your workspace

You choose your own name from the work you were handed (Nick, 2026-12-11):
the invocation is bare **`/flow`** — no name travels in the brief.

- **Source of the name:** the task or ticket you're on. For a ticket brief,
  use the ticket's kebab name minus its number prefix, e.g.
  `003-iroh-bandwidth-telemetry.md` → `iroh-bandwidth-telemetry`. For a
  plain brief, its most defining words.
- **Shape:** up to four words, lower-case kebab style (`a-z0-9`, hyphen
  separators, no leading/trailing hyphen). Longer names trim to their most
  meaningful ≤4 words.
- **The name is you:** it is your agent name in conversation with Nick and
  your workspace identity — one and the same string, `<name>`.
- If Nick passes a name anyway (`/flow fix-pager-hang`), that overrules
  your choice; everything below still applies to it.

Then claim and verify your territory:

1. **Claim the workspace on demand (Nick, 2026-12-11).** Run
   `jj --no-pager workspace list` (safe anywhere). If no workspace named
   `<name>` exists and `worktrees/<name>/` is free, create it yourself:
   `jj workspace add --name <name> worktrees/<name>`, run from the checkout
   you were launched in (typically the repository's default workspace) —
   the one jj command allowed before you have a worktree to `cd` into.
   Then move your session into `worktrees/<name>/` and continue with the
   verification below.
2. **Name collision.** If the name is taken (a live workspace in the list,
   or the directory exists on disk), never write into a workspace you
   didn't create this session, and never delete one to free the name.
   Either pick a variant of the name (reword one segment or append `-2`,
   still ≤4 words) — or, when the incumbent qualifies as dangling in the
   end-of-task sense (its task's work has landed on `main`, no live session
   in it), run that cleanup first and then reuse the name.
3. **Verify.** `pwd` resolves inside
   `…/galvanized/worktrees/<your-name>/` **and** `jj --no-pager workspace
   list` shows that path.

Lifecycle invariants:

- **At most one live workspace of yours at any moment.** `jj workspace add`
  only while you own none (fresh spawn, or after you have cleaned up your
  own). Never a second while one is still yours — rebrand yours with rename
  instead. Never adopt, edit, or command a workspace you didn't create this
  session, except through the end-of-task cleanup.
- A `/flow`-briefed session never uses a generic label (`agent0`, `index0`,
  …): the name carries the task. Legacy names like those are grandfathered,
  not spawnable.
- If the session carries no `/flow` brief (nor an equivalent brief naming
  the task), this skill is **not in force** for you — follow AGENTS.md's
  boot steps, stay read-only, and ask.

## The territory map

| Path | Workspace | Who | Writes |
|---|---|---|---|
| repo root (`…/galvanized/`) | `default` | Nick's personal workspace | Nobody but Nick. Read-only for the fleet, **always**. |
| `worktrees/<your-name>/` | `@<your-name>` | you | Everything: files, and mutating jj commands with CWD there. |
| `worktrees/<live-name>/` | another agent's live workspace | another agent | Read-only. Never write, never move/delete anything, no jj commands that touch it. |
| `worktrees/<retired-name>/` | a dangling workspace — its task's work has landed on `main`, no session occupies it | nobody | Only the end-of-task cleanup (`jj workspace remove`, or `forget` + directory deletion). Never a rewrite of its revisions. |

Legacy workspaces living outside `worktrees/`, and retired coordination
workspaces such as `worktrees/index0/` (listed by `jj workspace list`), are
grandfathered but outside this protocol's scope: read-only for the fleet,
cleanup included — Nick disposes of them.

## The hard rule — mutating commands and CWD

**It is forbidden to run any mutating git/jj command from the repo root or
anywhere outside your own assigned worktree.** Before the first mutator of a
command sequence, and whenever in doubt about what your shell already `cd`ed
into, confirm your CWD is `…/galvanized/worktrees/<your-name>/`. The single
sanctioned exception: a fleet agent owning no workspace of its own may run
its one `jj workspace add` (Step 0) — the one VCS command allowed before you
have a worktree to `cd` into. It does not loosen this rule one bit.

A command is **mutating** if it changes commits, refs/bookmarks, metadata,
workspace pointers, config, or files beyond jj's automatic snapshot of the
working copy you are sitting in. Treat anything in the left column as
mutating:

**Mutating jj (allowed only in your own worktree):**
`jj new`, `commit`, `describe`, `squash`, `split`, `absorb`, `rebase`,
`abandon`, `restore`, `edit`, `next`, `prev`, `duplicate`, `metaedit`,
`converge`, `revert`, `diffedit`, `fix`, `sign`, `unsign`, `sparse`,
`resolve`, `parallelize`, `simplify-parents`, `arrange`, `run`, `bisect`,
`undo`, `redo` — plus `jj bookmark`/`jj tag` (anything but `list`),
`jj op undo`/`op restore`/`op abandon`, `jj config set`/`edit`,
`jj git fetch`/`push`/`import`/`export` and remote changes — plus
`jj workspace add`/`remove`/`forget`/**rename**/`update-stale`
(`update-stale` only for your own workspace; `add` — only while you own no
workspace and only exactly your own (Nick, 2026-12-11); `rename` — only your
own current workspace, via the end-of-task reuse flow; `remove`/`forget` —
only the end-of-task cleanup of qualifying dangling workspaces).

**Read-only jj (safe from anywhere, ideally still from your own worktree):**
`jj log`, `st`/`status`, `diff`, `show`, `evolog`, `interdiff`,
`file show`/`list`, `workspace list`/`root`, `bookmark list`,
`config list`, `resolve --list`, `op log`/`op show`, `help`, `version`.
Run every jj (and git) read command with the global `--no-pager` flag
first (e.g. `jj --no-pager log`) so an interactive pager can never block
a session turn waiting for a keypress — an agent shell that hangs has no
human to press q (ratified by Nick, 2026-12-10).

**Mutating git (forbidden for the fleet in every context):** `git add`/
`rm`/`mv`, `commit`, `checkout`/`switch`, `reset`/`restore`/`revert`,
`merge`/`rebase`/`cherry-pick`/`am`/`apply`, `stash`, `push`/`pull`/
`fetch`, `branch`/`tag`/`reflog` mutations, `clean`, `gc`/`prune`,
`worktree`/`submodule` changes. The repo is jj-colocated (`.jj` + `.git`):
raw git mutators desync git refs from jj's op log even when run under your
own worktree. For every fleet agent there is no safe context for raw git
mutators — use jj instead.

**Read-only git (fine anywhere):** `git status`, `log`, `diff`, `show`,
`blame`, `ls-files`, `rev-parse`, `grep`, `branch` (bare listing).

Meta-rules:

- **Never let a pager block a turn.** `jj --no-pager <command>` for every
  jj invocation (and `git --no-pager` per AGENTS.md); agents have no
  keyboard to quit a pager with.

- **If you cannot confidently classify a command, treat it as mutating.**
  Run it from your own worktree or not at all. `--help` / `man` before an
  unfamiliar subcommand is cheap; an undo is not.
- Every jj command auto-snapshots the working copy it finds into your own
  workspace — that is expected and allowed. This rule is about commands that
  *change history, refs, pointers, or other people's trees*, not jj's own
  bookkeeping.
- **Global hazards even from your own worktree:** `jj undo`/`redo` and
  `jj op …` act on the shared op log — the "last operation" may be another
  agent's. Never undo any operation you did not just create yourself; eyeball
  `jj op log -n 5` first. `jj workspace forget`/`remove` can delete a whole
  workspace — legitimate only inside the end-of-task cleanup's gates: work
  landed on `main`, no live session in it. A live agent's workspace is never
  fair game, and any doubt is Nick's call. Landing on mainline and pushing
  belong to Nick only — **no fleet agent ever pushes**. `jj git fetch`/
  `push` is banned outright, and so is `git fetch`.

**Mutation ownership — a second axis beyond CWD.** Agents only ever mutate
**their own work** (Nick, 2026-12-09). Rebasing your own stack onto current
main is normal flow work: from your own workspace, `jj rebase -d main`
(defaults to `-b @`, your line relative to the destination) rewrites the
revisions between main's fork point and `@` — check `jj log` first that
every revision it will sweep is yours, and if another agent has stacked
revisions inside your line, stop and surface it to Nick instead. Equally
fine: any mutation of revisions you authored in your own workspaces —
rebase, squash, split, describe, abandon. What you avoid **at all costs**:
destructive jj operations that edit revisions you don't own — above all
anything **under main**: mainline history is Nick's alone to rewrite.
Prefer revision-targeted forms (`jj rebase -r <your-rev> -d …`), and never
use `--source/-s` or `--branch/-b` with anything but your own line tip.
Backing out your own immediately-preceding operation with `jj undo` remains
allowed (the op-log rule above).

## Fleet agent loop

1. Work inside `worktrees/<your-name>/` only: edit files, run builds
   (`cargo fmt` / `clippy` / `test` for touched crates, run *from* your
   workspace). Verify before claiming.
2. **Keep your work legible to the fleet:** `jj describe -m "…"` then
   `jj commit` progress in your own workspace as units complete. Your
   commits surface in `jj log` for everyone (read it from anywhere). This is
   the amendment to "commit only when Nick asks": *inside your own fleet
   workspace* you are expected to commit; landing work anywhere else still
   requires Nick.
3. Coordination goes through Nick: raise conflicts, cross-stream issues and
   change requests directly with Nick in conversation; `jj log`, readable
   from anywhere, is the shared view of everyone's progress.
4. End the turn with turn-final text (the AGENTS.md answer-visibility rule)
   and a one-line commit message.
5. **Auto-harvest at task end (before landing).** Once the work is in its
   resting state, harvest this session's verified learnings into your
   worktree's `docs/ai/knowledge/` per the [`/harvest`
   skill](../harvest/SKILL.md)'s fleet mode — notes, subject README
   indexes, one log line — so the learnings ride your workstream onto
   `main` with the work that produced them. Nothing verified to record:
   say so in one line.
6. When your task's work has landed on `main` (visible in
   `jj --no-pager log`), retire your territory per the next section: clean
   the workspace up, or rename it for your next brief.

Coordination artifacts — `docs/ai/memory/`, `docs/ai/tickets/`, `README.md`
— are edited only by Nick; a fleet agent requests changes by asking Nick
directly (see the `/ticket` skill for routing work). The one exception:
its own end-of-task auto-harvest writes under `docs/ai/knowledge/` in its
own worktree (loop step 5), riding its workstream to `main`.

## End of task — clean up or rename

Work lands on `main` through Nick only (no fleet pushes, ever). Once your
task's work has landed, its workspace is a leftover — *dangling* — and two
dispositions are sanctioned (Nick, 2026-12-11): clean it up, or rename it
for the next task.

**Confirm the landing first.** In `jj --no-pager log`, every change you
authored for the task must now sit inside `main`'s ancestry — check each
with `jj --no-pager log -r '<change-id>::main'`; an empty verdict means it
has not landed yet: stop, wait, tell Nick. Anything authored-but-unmerged
whose commit belongs to this workspace blocks cleanup.

### Cleanup

Scope: your own retired workspace, and any dangling fleet workspace whose
task is done. The command removes the workspace from the repo **and** its
directory from disk:

```sh
jj workspace remove <name>
```

Run it from your own worktree. What it actually does (jj 0.47.1, verified
against its source) makes it safer than it sounds:

- Before deleting, it snapshots the workspace's tracked uncommitted changes
  into a `SNAPSHOT OF REMOVED WORKSPACE <name>` commit surfaced in the log —
  tracked work is never silently destroyed. Its already-committed revisions
  are separate from the workspace record and outlive the cleanup either way.
- It refuses, changing nothing, when the directory is unreachable, contains
  the shared repository (which is what protects the `default` workspace),
  belongs to another repository, or holds content it cannot snapshot
  (typically non-empty ignored files, e.g. a built `target/`). Treat any
  refusal as a stop signal, never as something to bypass.

If `remove` refuses, fall back:

```sh
jj workspace forget <name>
```

`forget` stops tracking the workspace repo-side and deliberately leaves the
directory on disk (jj also intentionally keeps its recorded path entry
behind — harmless, and healed when the name is later reused). Deleting the
directory afterward is safe — a workspace directory's `.jj/repo` is only a
pointer into the main repo, so it carries no shared repository state — but
do it only for a workspace you retired yourself; for someone else's,
surface the leftover directory to Nick instead.

Order matters when cleaning up several: run other workspaces' cleanups
while still inside your own worktree, your own removal **last**, then `cd`
away immediately — the directory under your shell is gone after it.

Fleet agents never clean up: the `default` workspace, the grandfathered
legacy/coordination workspaces, or a workspace whose task's work has not
landed.

### Reuse — rename for the next task

The alternative to cleanup when you already live in a workspace and pick up
a new brief under a new name:

1. Reach a resting state on the landed work (`jj describe` + `jj commit`,
   per the fleet loop).
2. From inside your workspace: `jj workspace rename <new-name>`. It renames
   the **current** workspace only — you cannot rename anyone else's from
   inside your own.
3. Move your directory to match: `mv worktrees/<old-name>
   worktrees/<new-name>` — filesystem work on your own workspace, run with
   explicit paths — then `cd worktrees/<new-name>/`.
4. Verify: `jj --no-pager workspace list` lists the new name, and `jj st`
   from the new path works.

Caveat (jj 0.47.1, verified against its source): `workspace rename` updates
the workspace name in the repo view and workspace store, but leaves the
recorded disk path pointing at `worktrees/<old-name>/`. That is harmless
for daily work from the moved directory; it only matters at retirement —
a later `jj workspace remove` of that workspace will refuse ("Cannot access
workspace directory") because jj still records the old path. At that point
use the `forget` fallback plus directory deletion. Never move the repository
root or anyone else's directory, ever.

## Precedence (amendments to AGENTS.md, fleet agents only)

- **"Shared tree discipline"** — within your **own** workspace, committing
  via jj is normal flow work, not a Nick-gated action. Everywhere else it
  remains forbidden.
- **"Worktrees → one worktree per session"** — the sanctioned writes beyond
  your own workspace: your single `jj workspace add` while you own none
  (Step 0), the end-of-task cleanup commands (`remove`/`forget` plus
  directory deletion of your own retired workspace) on qualifying dangling
  workspaces, and the rename flow's move of your own directory. Nothing
  else (Nick, 2026-12-11, superseding the 2026-12-09 fresh-spawn-only
  carve-out).

Everything else in AGENTS.md (honesty bars, deviation protocol, README
handling, memory discipline, no AI notes in code, turn-final reporting)
applies fully. When this protocol conflicts with reality — a workspace is
missing, another agent appears to have clobbered your work — stop at the
discovery and surface it.

## Boundaries

- Fleet agents never: add/remove/forget/rename workspaces outside the
  Step 0 + end-of-task lifecycle above (Nick, 2026-12-11); push to any
  remote ever, run `git fetch`, run op-log undo/redo across shared state,
  edit outside `worktrees/<your-name>/`, or edit `README.md` ever.
- This skill files and coordinates work; identity comes from the task: a
  `/flow`-briefed session names itself per Step 0, and work is routed
  through Nick's briefs and the `/ticket` skill.
- Unassigned sessions run plain AGENTS.md and stay read-only until told
  otherwise.
