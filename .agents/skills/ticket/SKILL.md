---
name: ticket
description: "Manage Galvanized's local markdown tickets (docs/ai/tickets/): route, place, name, write and INDEX-sync new work, and update ticket statuses / landing notes. Runs explicitly via /ticket, or on its own when described work looks like a good ticket candidate — in the automatic case, assess and ask before writing anything; never file an unbidden ticket. Does not implement the ticket's work."
---

# /ticket — file a ticket in Galvanized's ticket system

Galvanized's work units live in `docs/ai/tickets/`: ordered **arc folders**
(`XXX-brief-description/`), each holding workable ticket files
(`YYY-<ticket-name>.md`, statuses DRAFT–IN_PROGRESS) at its root, closed
tickets (DONE / SUPERSEDED / DECLINED) under `_closed/`, and an `INDEX.md`
with the dependency graph and status table. A ticket's ID is its
arc-qualified short number (`002/008`), not its path — paths are pure
location. The full convention is documented in
`docs/ai/tickets/000-initial-design/INDEX.md` ("Folder convention").

This skill files new work and keeps tickets current. It does **not** start
implementing a newly filed ticket — filed work enters `DRAFT` and awaits
Nick before it is picked up.

## The two ways this skill runs

- **Explicit** — Nick invoked `/ticket`. Run the full flow (Steps 0–4),
  including writing the ticket and syncing the arc INDEX without a
  separate ask. New arcs are still propose-and-wait (Step 1).
- **Auto-detected** — you loaded this skill on your own because described
  work looks ticket-worthy. Do **not** write anything yet. Assess
  candidacy honestly (not every idea should become a ticket — Step 0
  still applies; if it routes elsewhere, say so and ask before writing
  there too), then present a filing proposal (arc + ticket name + a
  one-line shape) and wait for Nick's explicit go-ahead. Only on his yes
  do you execute Steps 1–4. A no, or a shrug, ends it — don't press.

## Step 0 — Route the work (a ticket is not always the answer)

Decide where the described work belongs. Route in this order:

1. **Design-open question** (a choice needing Nick's ruling, no work
   describable yet) → `docs/ai/memory/OPEN_QUESTIONS.md`, not a ticket.
   Tell Nick what you did and why.
2. **Dev-ergonomics tool idea** (a script removing a repetitive/heavy/
   error-prone task) → a Goodie proposal in
   `docs/ai/memory/GOODIES.md`, not a ticket.
3. **Small in-flight chore** not worth its own file → the "Likely next"
   list in `docs/ai/memory/STATE.md` (mention it to Nick).
4. **Real work unit** → a ticket (continue below).

## Step 1 — Decide the place (which arc)

- Skim every arc folder's `INDEX.md` under `docs/ai/tickets/`. Place the
  ticket in the arc whose **purpose statement** covers the work — don't
  match on topic keywords alone. An arc whose work is superseded or
  complete is the wrong home even if topics rhyme; check how the arc
  presents its current status first.
- When two arcs could take it, prefer the arc holding the tickets this
  new work depends on or extends.
- **No arc fits → propose a new arc, don't create it.** Starting a new
  arc fragments the project's phase structure; that's Nick's call, and
  this skill never creates arc folders on its own — propose (next `XXX`
  number, one-line purpose, why existing arcs don't fit) and wait, even
  on an explicit `/ticket` run.

## Step 2 — Decide the name and sequence

- Resolve the sequence: take the highest existing `YYY` prefix across the
  arc root and its `_closed/` combined, add 1, zero-pad to 3 digits;
  closed ticket numbers are never reused. Restarting at `001` is per-arc
  only — the `YYY` prefix is independent of the arc's `XXX`.
- Filename: `YYY-kebab-case-descriptive-name.md`. Name it after the work
  (what will exist / change when done), not its process ("port of...",
  "investigate..." are allowed but weaker). A ticket's ID is its
  arc-qualified short number (`002/008`), never its path — reference
  tickets in prose by that ID, optionally glossed with a name
  (`002/008 (E2EE content)`); paths are pure location. Each `YYY` is
  unique within the arc (root and `_closed/` combined); if a collision
  ever exists (arc `002` had two `004`s), the next free number wins —
  renumber the stray and update its references in the same edit.
- If the ticket continues landed work described in an existing ticket
  (an arc's item A/B/C pattern), prefer **filing into that existing
  ticket** (`IN_PROGRESS` + scoped continuation in its Status/Proposal)
  over spawning a sibling ticket about the same work.

## Step 3 — Write the ticket

Use this skeleton (it matches the corpus; fill every section you honestly
can, and say "unresolved" where you can't):

```markdown
# YYY — <Descriptive title>

**Status:** DRAFT
**Depends on:** <canonical IDs (arc/NNN), optionally name-glossed; —>
**Blocks:** <ticket paths; omit when nothing depends on this ticket —
blocks-info lives in the dependents' Depends on>

## Why

<What needs doing and why. Ground it in the current tree — cite files
and describe observed behavior, not only intent.>

## Current state (anchors — re-derive before leaning on)

<file:line anchors for the code this touches, re-derived at write time
against the active worktree. If there are none, write so explicitly.>

## <Design/plan section — named for what it is>

<`Proposal`, `Design`, `Mechanism`, `Implementation plan`, `Records`,
whatever the work honestly is — including the parts still open. Mark
inferred claims INFERRED.>

## Design questions for Nick

<Numbered questions for anything shape- or security-shaped. If none,
write "None — proceed as proposed once Nick reviews.">

## Verification

<What must be checked: cargo fmt / clippy / test for the touched
crates; runtime smoke if the change is behavioral. At filing this is
the plan; after landing, record what was actually run and seen pass.>
```

Rules for the body:

- New tickets are **DRAFT**. Never self-assign `DECIDED`/`REFINED` —
  only Nick's explicit sign-off upgrades a status. `SUPERSEDED` is set
  only by executing an already-recorded ruling or landing — cite it.
- The status vocabulary is defined canonically in the folder convention
  (`000-initial-design/INDEX.md`, "Status legend"): `DRAFT`, `REFINED`,
  `DECIDED`, `IN_PROGRESS`, `DONE`, `SUPERSEDED`, `DECLINED`. `BLOCKED`
  is retired — write the real status plus a qualifier ("DRAFT — blocked
  on Nick").
- The five required sections are `## Why`, `## Current state (anchors —
  re-derive before leaning on)`, one design/plan section named for what
  it is, `## Design questions for Nick`, and `## Verification`. The
  verification section is canonically `## Verification` (26 of 28
  corpus tickets; at filing it holds the plan, after landing the
  executed results); `## Verification plan` is a tolerated one-off
  variant (002/005). Existing tickets keep historical body-section
  names as their record — `## Problem` and summary-first structures
  are grandfathered Why- and design-slot equivalents, not violations;
  new tickets use the canonical names. Richer archival sections
  (`TL;DR`, ruled `Decisions for Nick`, `Out of scope`, landing
  narratives) are allowed additions — inline `**Status:**` headers are
  the norm, not `## Status` sections.
- Anything security- or privacy-adjacent is said so prominently in "Why"
  and blocks implementation pending Nick.
- No invented defaults: state what you inferred, and don't write
  assumptions as settled fact.

## Step 4 — Sync the arc INDEX.md

In the same edit as writing the ticket:

- Every ticket file in the arc appears in the INDEX table, at the arc
  root and under `_closed/` alike — no unlisted strays (a brainstorm
  that isn't tracked work does not carry a `YYY` name).
- The INDEX opens with a one-line standing declaration under the title:
  `**Standing:** Active`, or `**Standing:** SUPERSEDED by <pointer>`.
- Append a row to the arc's status table (ID = the `YYY` prefix, title,
  status `DRAFT`, dependencies). Workable rows stay untagged; a closed
  row's ID cell carries a `_closed` tag (`| 003 _closed |`).
- If the ticket depends on other tickets in the arc, extend the mermaid
  dependency graph using short IDs. Skip the graph edit when there are
  no real dependencies. A closed node still referenced by open work may
  gain `(closed)` in its label (arc `003`'s `S008 --> T3` precedent).
- Keep the INDEX's status table a **view**: it must match the ticket
  file's status header. The ticket file is the authority.

## Updating an existing ticket (when Nick asks)

- Edit the ticket's `**Status:**` header **and** its INDEX row in the
  same edit; mismatched pairs are the drift to avoid.
- Location follows status: a terminal status (`DONE`, `SUPERSEDED`,
  `DECLINED`) — or a `DECIDED` whose deliverable was the ruling itself
  (implementation delegated to follow-on tickets, corpus example
  `002/001`) — moves the file into the arc's `_closed/` **in the same
  edit** as the status header and INDEX row. Every other status change
  moves nothing.
- Landed work gets a dated note in the Status section body
  ("… LANDED 2026-12-09 …"), matching the corpus's style.
- `DONE` requires checks you actually ran and saw pass (AGENTS.md
  honesty bar) — state what was run; never claim green you didn't see.
- Work considered and rejected gets a `DECLINED` status: kept on disk,
  struck through in the INDEX row, one line on why (same pattern as the
  Goodies registry's declined entries).
- Work replaced by later work or a ruling gets `SUPERSEDED`: kept on
  disk, struck through in the INDEX row, one-line pointer to what
  replaced it (ticket path or ruling date) — like `DECLINED`, but the
  record carries forward: read it for context, not for work.

## Boundaries

- Filing a ticket is the end of this skill. Starting its implementation
  is a separate, explicitly-requested step (and a `DRAFT` ticket isn't
  even implementable yet — it needs Nick's review first).
- In auto-detected runs nothing is written until Nick approves the
  filing proposal. An explicit `/ticket` is the only run that files
  without asking first (Nick, 2026-12-09).
- Never write ticket numbers, AI-session references, or agent notes into
  code, doc comments, or `README.md` (AGENTS.md hard rule). Tickets are
  process records; the source is the code's own rationale.
- Use the editor's read/write tools for ticket and memory files — never
  scripted appends (`cat >>`, `sed`, Python writes).
- Edit only the active worktree (default
  `~/git/github.com/nicholastmosher/galvanized`); re-derive anchors
  against it before leaning on them.
- Report where you filed what at the end of the run (turn-final text),
  including anything you routed elsewhere and why.
