---
name: flow
description: "Galvanized's concurrent-agent fleet workflow. Invoked as /flow <name> — e.g. /flow agent0 means you are assigned to workspace worktrees/agent0. Work inside your assigned jj workspace under worktrees/, run mutating git/jj commands only with CWD there and only on revisions you own; coordinate through Nick, not side channels. Also load when asked how the flow / fleet protocol works."
---

# /flow — Galvanized's concurrent-agent workflow

Galvanized runs multiple cooperating agents, each working in its own
[jj workspace](https://github.com/jj-vcs/jj) under the repo's ignored
`worktrees/` subdirectory. This skill is the operating manual for that fleet:
it defines your territory and the exact command rulebook. It layers on top
of [`AGENTS.md`](../../../AGENTS.md) — everything there still applies except
the specific amendments listed in "Precedence" below.

## Step 0 — Establish your identity

You never name yourself. Identity arrives from Nick's brief, canonically as
the skill invocation: **`/flow <name>`** means *"I am assigned as
`<name>`"* (e.g. `/flow agent0`). The one binding:

- **Workspace:** `worktrees/<name>/` — jj workspace `@<name>` (e.g.
  `agent0` lives at `worktrees/agent0/`).

**Fresh spawn.** A newly spawned agent's workspace may not exist yet. With a
`/flow <name>` brief in hand you may create it yourself (Nick, 2026-12-09):
run `jj workspace add --name <name> worktrees/<name>` from any existing
workspace — typically the checkout you were launched in (often the default
worktree) — then move your session into `worktrees/<name>/` and continue
with the verification below. This is the only `jj workspace add` a fleet
agent may ever run, and only for exactly its own workspace; creating any
other workspace is Nick's call, never the fleet's.

Before acting, verify the assignment: `pwd` resolves inside
`…/galvanized/worktrees/<your-name>/` **and** `jj workspace list` (safe
anywhere) shows that path. If the
session carries no `/flow <name>` assignment (or an equivalent brief that
names you), this skill is **not in force** for you — follow AGENTS.md's
boot steps, stay read-only, and ask. A session must never invent an agent
name or pick an unassigned workspace.

## The territory map

| Path | Workspace | Who | Writes |
|---|---|---|---|
| repo root (`…/galvanized/`) | `default` | Nick's personal workspace | Nobody but Nick. Read-only for the fleet, **always**. |
| `worktrees/<your-name>/` | `@<your-name>` | you | Everything: files, and mutating jj commands with CWD there. |
| `worktrees/<other-name>/` | another agent's workspace | another agent | Read-only. Never write, never move/delete anything, no jj commands that touch it. |

Legacy workspaces living outside `worktrees/`, and retired coordination
workspaces such as `worktrees/index0/` (listed by `jj workspace list`), are
grandfathered but outside this protocol's scope: read-only for the fleet.

## The hard rule — mutating commands and CWD

**It is forbidden to run any mutating git/jj command from the repo root or
anywhere outside your own assigned worktree.** Before the first mutator of a
command sequence, and whenever in doubt about what your shell already `cd`ed
into, confirm your CWD is `…/galvanized/worktrees/<your-name>/`. The single
sanctioned exception: for a freshly spawned agent only, the spawn-time
`jj workspace add` that creates its own workspace (Step 0), the one VCS
command allowed before you have a worktree to `cd` into. It does not loosen
this rule one bit.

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
(`update-stale` only for your own workspace; `add` — only the fresh-spawn
self-add of exactly your own workspace (Nick, 2026-12-09); `remove`/
`forget`/`rename` — agents never run them).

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
  `jj op log -n 5` first. `jj workspace forget`/`remove` can delete another
  agent's entire working tree — agents never run them. Landing on mainline
  and pushing belong to Nick only — **no fleet agent ever pushes**. `jj git
  fetch`/`push` is banned outright, and so is `git fetch`.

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

Coordination artifacts — `docs/ai/memory/`, `docs/ai/tickets/`, `README.md`
— are edited only by Nick. A fleet agent requests changes by asking Nick
directly (see the `/ticket` skill for routing work).

## Precedence (amendments to AGENTS.md, fleet agents only)

- **"Shared tree discipline"** — within your **own** workspace, committing
  via jj is normal flow work, not a Nick-gated action. Everywhere else it
  remains forbidden.
- **"Worktrees → one worktree per session"** — the only sanctioned write
  outside your workspace is a fresh spawn's `jj workspace add` creating its
  own workspace before it has one (Step 0, Nick, 2026-12-09). Nothing else.

Everything else in AGENTS.md (honesty bars, deviation protocol, README
handling, memory discipline, no AI notes in code, turn-final reporting)
applies fully. When this protocol conflicts with reality — a workspace is
missing, another agent appears to have clobbered your work — stop at the
discovery and surface it.

## Boundaries

- Fleet agents never: create/forget/remove/rename workspaces — beyond a
  fresh spawn's self-add of exactly its own workspace (Step 0, Nick,
  2026-12-09); push to any remote ever, run `git fetch`, run op-log
  undo/redo across shared state, edit outside `worktrees/<your-name>/`, or
  edit `README.md` ever.
- This skill files and coordinates work; it does not bless self-assignment —
  identity and work come from Nick's briefs and from tickets routed through
  the `/ticket` skill.
- Unassigned sessions run plain AGENTS.md and stay read-only until told
  otherwise.
