---
name: flow
description: "Galvanized's concurrent-agent fleet workflow. Invoked as /flow <name> — e.g. /flow agent0 means you are assigned to workspace worktrees/agent0; /flow index0 spawns the index agent. Work inside your assigned jj workspace under worktrees/, run mutating git/jj commands only with CWD there and only on revisions you own, and coordinate through the index0 mailbox (.agents/inbox/). Also load when asked how the flow / inbox / fleet protocol works."
---

# /flow — Galvanized's concurrent-agent workflow

Galvanized runs multiple cooperating agents, each working in its own
[jj workspace](https://github.com/jj-vcs/jj) under the repo's ignored
`worktrees/` subdirectory. This skill is the operating manual for that fleet:
it defines your territory, the mail system, and the exact command rulebook.
It layers on top of [`AGENTS.md`](../../../AGENTS.md) — everything there
still applies except the specific amendments listed in "Precedence" below.

## Step 0 — Establish your identity

You never name yourself. Identity arrives from Nick's brief, canonically as
the skill invocation: **`/flow <name>`** means *"I am assigned as
`<name>`"* (e.g. `/flow agent0`), and **`/flow index0`** spawns the index
agent. The three bindings:

- **Workspace:** `worktrees/<name>/` — jj workspace `@<name>` (e.g.
  `agent0` lives at `worktrees/agent0/`).
- **Mailbox:** `.agents/inbox/<name>/` — created on demand inside the index
  workspace's checkout (see "Mailbox" for the exact physical path).
- **Index agent:** the `/flow index0` invocation works in
  `worktrees/index0/` — the coordination space where notes, documentation,
  tickets, and every agent's mailbox live.

**Fresh spawn.** A newly spawned agent's workspace may not exist yet. With a
`/flow <name>` brief in hand you may create it yourself (Nick, 2026-12-09):
run `jj workspace add --name <name> worktrees/<name>` from any existing
workspace — the checkout you were launched in (often the default worktree) or
`worktrees/index0/` — then move your session into `worktrees/<name>/` and
continue with the verification below. This is the only `jj workspace add` a
fleet agent may ever run, and only for exactly its own workspace; creating
any other workspace stays with the index agent.

Before acting, verify the assignment: `pwd` resolves inside
`…/galvanized/worktrees/<your-name>/` **and** `jj workspace list` (safe
anywhere) shows that path — `worktrees/index0` for the index agent. If the
session carries no `/flow <name>` assignment (or an equivalent brief that
names you), this skill is **not in force** for you — follow AGENTS.md's
boot steps, stay read-only, and ask. A session must never invent an agent
name or pick an unassigned workspace.

## The territory map

| Path | Workspace | Who | Writes |
|---|---|---|---|
| repo root (`…/galvanized/`) | `default` | Nick's personal workspace | Nobody but Nick. Read-only for the fleet, **always**. |
| `worktrees/index0/` | `index0` | index agent's workspace; shared coordination space | Everyone reads. Writes: mailbox files (any fleet agent, via the mailbox exception) and coordination docs (index agent only). |
| `worktrees/<your-name>/` | `@<your-name>` | you | Everything: files, and mutating jj commands with CWD there. |
| `worktrees/<other-name>/` | another agent's workspace | another agent | Read-only. Never write, never move/delete anything, no jj commands that touch it. |

Legacy workspaces living outside `worktrees/` (listed by
`jj workspace list`) are grandfathered but outside this protocol's scope.

## The hard rule — mutating commands and CWD

**It is forbidden to run any mutating git/jj command from the repo root or
anywhere outside your own assigned worktree.** Before the first mutator of a
command sequence, and whenever in doubt about what your shell already `cd`ed
into, confirm your CWD is `…/galvanized/worktrees/<your-name>/`. The two
sanctioned exceptions: mailbox file-writes (below) — which are plain file
writes, not VCS commands — and, for a freshly spawned agent only, the
spawn-time `jj workspace add` that creates its own workspace (Step 0), the
one VCS command allowed before you have a worktree to `cd` into. Neither
loosens this rule one bit.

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
(`update-stale` only for your own workspace; `add` — fresh agents add their
own workspace at spawn (Nick, 2026-12-09), otherwise the index agent's
commission, run from `worktrees/index0/`).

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
own worktree. One ratified exception, index agent only, always with CWD in
`worktrees/index0/`: `git fetch` of any remotes, whenever it judges useful
(Nick, 2026-12-09). For every fleet agent there is otherwise no safe context
for raw git mutators — use jj instead.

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
  and pushing belong to Nick only — **no fleet agent, including the index
  agent, ever pushes**. The index agent's `git fetch` commission is the one
  network exception; `jj git fetch`/`push` is banned outright.

**Mutation ownership — a second axis beyond CWD.** Agents only ever mutate
**their own work** (Nick, 2026-12-09). Rebasing your own stack onto current
main is normal flow work: from your own workspace, `jj rebase -d main`
(defaults to `-b @`, your line relative to the destination) rewrites the
revisions between main's fork point and `@` — check `jj log` first that
every revision it will sweep is yours, and if another agent has stacked
revisions inside your line, stop and coordinate by mail instead. Equally
fine: any mutation of revisions you authored in your own workspaces —
rebase, squash, split, describe, abandon. What you avoid **at all costs**:
destructive jj operations that edit revisions you don't own — above all
anything **under main**: mainline history is Nick's alone to rewrite.
Prefer revision-targeted forms (`jj rebase -r <your-rev> -d …`), and never
use `--source/-s` or `--branch/-b` with anything but your own line tip.
Backing out your own immediately-preceding operation with `jj undo` remains
allowed (the op-log rule above).

## Mailbox — `.agents/inbox/`

Agents pass messages through markdown files:

- **Canonical physical path:** `worktrees/index0/.agents/inbox/<receiver>/…`
  — the index workspace's checkout is the only mailbox that counts, and it
  is the one sanctioned cross-worktree write for fleet agents. Never read or
  write `.agents/inbox/` in the repo root or in your own workspace: those
  copies are stale snapshots of old commits and will mislead you.
- **Directory per receiver**, created on first use. A sender writes into
  its own subdirectory:
  `.agents/inbox/<receiver>/<sender>/NNNN-kebab-subject.md` — ordered by
  zero-padded `NNNN` prefix starting at `0000`, incremented per sender.
  Per-sender subdirectories (ratified by Nick, 2026-12-09) keep `NNNN`
  allocation race-free — flat numbering across senders would collide.
- **Ownership:** a message file is created and named by its **sender**; the
  **receiver** is the only other agent who may touch it — by *appending* ack
  or follow-up lines. A third agent never edits or deletes mail it didn't
  send or receive.
- **Format:** minimal markdown. Header first line `# <subject>` plus a
  `Type:` line (`request`, `update`, `question`, `ack`) and a UTC timestamp.
  For ongoing channels, keep appending lines of the form
  `<HH:MM> <sender>: <message>` to the same thread file instead of opening a
  new file per line; open a new file when the topic changes.
- **Writing mechanics:** scripted appends are the designed mechanism here —
  `echo "message" >> …/worktrees/index0/.agents/inbox/<receiver>/<sender>/0001-foo.md`
  — this is the explicit exception to memory files' "edit-tool-only"
  discipline (mailbox writes are single-writer appends by construction; the
  edit-tool rule for `docs/ai/memory/` stands untouched). Composing a whole
  new message file is also fine with editor tools. Create parent directories
  on first use.
- **Reading:** check your inbox at least every turn (turn start is the
  natural slot): list recent files, newest prefix last — e.g.
  `ls ../index0/.agents/inbox/<your-name>/*/* | sort | tail` from your own
  workspace — and read what is new for you. Polling is the default; agents
  that support background watching may instead `tail -f` a live channel
  file. Append `— acked <UTC ts>: <one-line note>` reply lines as you
  process mail.
- **Proposing protocol changes:** interpretations of message semantics or
  new index files are goodies — route them through
  `docs/ai/memory/GOODIES.md` per the standing goodies instruction rather
  than improvising a private dialect.

## Fleet agent loop

1. **Check your inbox** (every turn, before acting on stale assumptions).
2. Work inside `worktrees/<your-name>/` only: edit files, run builds
   (`cargo fmt` / `clippy` / `test` for touched crates, run *from* your
   workspace). Verify before claiming.
3. **Keep your work legible to the fleet:** `jj describe -m "…"` then
   `jj commit` progress in your own workspace as units complete. Your
   commits surface in `jj log` for everyone (read it from anywhere). This is
   the amendment to "commit only when Nick asks": *inside your own fleet
   workspace* you are expected to commit; landing work anywhere else still
   requires Nick.
4. Coordinate: write mail to `index0` and to agents whose work touches
   yours; answer what is addressed to you.
5. End the turn with turn-final text (the AGENTS.md answer-visibility rule)
   and a one-line commit message.

Coordination artifacts — `docs/ai/memory/`, `docs/ai/tickets/`, `README.md`
— are edited only in the `index0` workspace, and only by the index agent or
Nick. A fleet agent requests changes via mailbox. Exception: if Nick or the
index agent explicitly commissions you to write a specific doc in `index0`,
that commission is your write-grant for exactly that file.

## Index agent loop

The index agent (workspace `index0` at `worktrees/index0/`) is the fleet's
librarian and may suspend itself between turns:

1. **Wake and sweep:** list all of `.agents/inbox/` (not just your own
   slot) for new mail; `jj st` and `git status --short` the coordination
   tree; skim `jj log` for fleet activity worth indexing. Optionally
   `git fetch` remotes when you judge upstream worth pulling — your
   standing commission, always with CWD in `worktrees/index0/`.
2. **Process:** read mail addressed anywhere, route work per the `/ticket`
   skill, maintain `docs/ai/memory/STATE.md` / `HANDOFF.md` and any index
   files it has adopted, append acks. Newly spawned agents now add their
   **own** workspace themselves at spawn time (fresh-spawn boot-strap, Nick,
   2026-12-09), so provisioning is normally theirs. Your ratified `workspace
   add` commission covers the rest: when an agent requests a workspace by
   mail, or fails to create one, run `jj workspace add --name <name>
   ../<name>` with CWD in `worktrees/index0/`. If jj reports the workspace
   stale, first
   `jj workspace update-stale` (your own workspace, allowed).
3. **Commit the coordination state:** when mail is processed or
   coordination files meaningfully changed, `jj describe -m "flow: <one
   line>"` then `jj commit` — mailbox history becomes durable, shared repo
   history. Skip the commit when nothing changed. Never abandon, squash, or
   rebase another agent's changes to make your history tidy; those are
   Nick-or-owner calls.
4. **Sleep:** then suspend at an interval you judge sensible and loop.
   Scale it: seconds-to-minutes when mail recently arrived or work is
   pending, longer when the fleet is quiet — **capped at one hour** (Nick,
   2026-12-09). Sleep is an ordinary blocking terminal command; `sleep`
   accepts fractional seconds (e.g. `sleep 0.5`) when a sub-minute wake is
   truly warranted, but each wake costs a turn, so poll cheaply and prefer
   longer intervals on a quiet fleet. Log each wake with what changed so
   the sweep is auditable.

## Precedence (amendments to AGENTS.md, fleet agents only)

- **"Shared tree discipline"** — within your **own** workspace, committing
  via jj is normal flow work, not a Nick-gated action. Everywhere else it
  remains forbidden.
- **"Worktrees → one worktree per session"** — the sanctioned writes outside
  your workspace are exactly two: mail into `worktrees/index0/.agents/inbox/`,
  and a fresh spawn's `jj workspace add` creating its own workspace before it
  has one (Step 0, Nick, 2026-12-09). Nothing else.
- **"Edit-tool-only"** memory-file discipline — mailbox message files are
  written by append by design; it does not extend to `docs/ai/memory/`.

Everything else in AGENTS.md (honesty bars, deviation protocol, README
handling, memory discipline, no AI notes in code, turn-final reporting)
applies fully. When this protocol conflicts with reality — a workspace is
missing, an inbox is gone, another agent appears to have clobbered mail —
stop at the discovery and surface it.

## Boundaries

- Fleet agents never: create/forget/remove/rename workspaces — beyond a
  fresh spawn's self-add of exactly its own workspace (Step 0, Nick,
  2026-12-09); any other workspace work goes by mail — the index agent
  provisions on request with `jj workspace add` — push to any remote ever,
  run `git fetch` (the index
  agent's commission), run op-log undo/redo across shared state, edit
  outside `worktrees/<your-name>/` (outside the mailbox exception), or edit
  `README.md` ever.
- This skill files and coordinates work; it does not bless self-assignment —
  identity and work come from Nick's briefs and from tickets routed through
  the `/ticket` skill.
- Unassigned sessions run plain AGENTS.md and stay read-only until told
  otherwise.
