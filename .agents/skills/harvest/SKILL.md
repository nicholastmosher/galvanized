---
name: harvest
description: "Roll up learnings from recent tickets, decisions, traps and session work into Galvanized's knowledge base (docs/ai/knowledge/). Runs explicitly via /harvest for the default-workspace ceremony, and automatically at end-of-task inside fleet/flow sessions; never on its own otherwise — a session with notable unharvested learnings may suggest it in one line. Writes only under docs/ai/knowledge/. Does not file tickets or edit memory/."
---

# /harvest — roll learnings into the knowledge base

The knowledge base (`docs/ai/knowledge/`, chartered in
[`docs/ai/knowledge/README.md`](../../../docs/ai/knowledge/README.md))
holds durable reference knowledge — how the tools, crates, libraries and
platforms we touch actually work, with receipts. This skill is its only
maintenance path: it identifies **verified or observed learnings** from
recent work and files (or updates) subject notes, under the charter's
format, boundaries, and division-of-labor. It files *facts*, not process:
rulings stay in `DECISIONS.md`, traps in `KNOWN_TRAPS.md`, plans in
tickets.

Drafted and fully ratified 2026-12-11 (see `DECISIONS.md`, same day); it
runs in the charter's two modes — explicit `/harvest`, and the fleet
end-of-task auto-harvest. The charter's admission test governs what a
harvest may claim as in-scope.

## The three ways this skill runs

- **Explicit** — Nick invoked `/harvest` (possibly with a scope hint, e.g.
  "`/harvest` the iroh ticket"). Run Steps 0–4 without a separate ask;
  the window is the harvest-log marker plus the current session.
- **Fleet auto-harvest (end of task)** — in a `/flow` session, before
  closing out the task (your notes have to ride your own workstream onto
  `main`), you already know the window — *this session's work and its
  receipts*. Run Steps 1–3 against it and append the one dated log line
  (Step 4's logging part). Writes are confined to your worktree's
  `docs/ai/knowledge/`: new/updated notes, the touched subjects' README
  indexes, and a single harvest-log line. Nothing verified or observed to
  record: report "nothing to harvest" in one line and skip the writes.
- **Suggested (never self-run)** — when a session holds notable verified
  learnings outside its sanctioned moments to write (e.g. a read-only
  session), it may close with **one line**: what is learn-worthy and that
  `/harvest` would place it. It does not run the skill on its own.

## Step 0 — Set the window

The harvest log (charter README, bottom) is the marker: everything logged
there is already in the base. The window is:

- entries in the log since the last run *and*
- the **current session's** learnings (the most common material: what this
  conversation verified, and its receipts),
- plus ticket/decision/trap records dated within the window that Step 1
  surfaces.

Read the window's sources — no whole-corpus sweep: knowledge/ and tickets/
are searched (`grep`) for specific duplicates, not re-read wholesale.

## Step 1 — Inventory candidate learnings

Scan the window for **fact-shaped** statements worth keeping:

- tool/library/API behavior and limits, with version pins;
- build/run/toolchain/infrastructure recipes and their practical behavior;
- verified performance or correctness facts (with the measurement/method);
- cross-project facts this workspace's work surfaced.

For each candidate hold: the claim, its receipts, and the subject it
belongs to. A window with no candidates ends the run with "nothing to
harvest, no writes" — never invent material to justify a harvest.

## Step 2 — Route (the charter's division of labor)

Per candidate, in order — skip, don't copy:

1. **Nick's ruling** → `DECISIONS.md` owns it; the note may cite it, the
   fact rides along only insofar as it is mechanism knowledge.
2. **A gotcha + fix** → `KNOWN_TRAPS.md` owns it; knowledge gets at most a
   cross-link (the mechanism, not the trap log entry).
3. **Galvanized code shape** → `ARCHITECTURE.md` owns it.
4. **Process/convention** → `AGENTS.md` / `CONVENTIONS.md`.
5. **Still a learning** → a knowledge note (Step 3).

When routing is genuinely ambiguous — surface to Nick instead of guessing;
a wrong filing here drifts two systems apart.

## Step 3 — Write the notes

- **Subject.** If the subject directory exists, add to it; if not, create
  it with its `README.md` (what it is, pinned versions, canonical links,
  notes index). Creating well-scoped subjects is mechanics — proceed and
  report; only scope-level questions (a new *kind* of knowledge) go to
  Nick.
- **Note vs update.** `grep` the subject first: an existing note on the
  topic gets **updated in place** (with an `Updated:` line and the fresh
  receipts), not duplicated; a genuinely new topic gets a new note with
  the charter's required header block (Learned / Applies to / Confidence /
  Sources).
- **Honesty.** Real receipts only: paths, doc links, ticket paths, decision
  entries — re-derive file:line anchors before leaning on them. Mark
  confidence honestly (`verified` / `observed` / `relayed`); relayed facts
  without a receipt are dropped or marked `INFERRED`-pending. Facts are
  stated operationally with version pins.
- Update the subject README's notes index and the base's subject listing
  in the same edit as the note itself.

## Step 4 — Log and report

- Append the dated harvest-log line to the charter README (same edit as
  the writes): window covered, subjects touched, sources drawn from.
- Turn-final report (answer-visibility rule): the window, each candidate
  and where it went (written / updated / skipped and under which rule),
  and any items surfaced to Nick. End with the one-line commit message.

## Boundaries

- **Two sanctioned moments, nothing else.** Nick's explicit `/harvest`, or
  a `/flow` session's end-of-task auto-harvest of its own learnings.
  Anything else — including notable findings in a session that cannot
  write — is a one-line suggestion, never an unprompted run.
- **Write scope:** under `docs/ai/knowledge/` only — never `tickets/`,
  `memory/`, `README.md`, code, or configs; requests for changes there go
  to Nick. A fleet auto-harvest tightens this further: only its notes, the
  touched subjects' README indexes, and one appended harvest-log line.
- Use the editor's read/write tools for all writes — no scripted appends.
- Edits land in the **active worktree** (default
  `~/git/github.com/nicholastmosher/galvanized` unless Nick directs else;
  fleet sessions harvest inside their own workspace under `worktrees/`).
- A harvest never edits code or claims verification it did not see —
  learnings are recorded with the receipts that exist, at the confidence
  they deserve. Ambiguous routing is surfaced to Nick, never guessed.
