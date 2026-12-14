# docs/ai/knowledge/ — the knowledge base (charter)

*Ratified by Nick, 2026-12-11 (see `DECISIONS.md`, same day); filed that
day with the [`/harvest`
skill](../../../.agents/skills/harvest/SKILL.md) and two seed subjects —
`jj/` and `iroh/`.*

## What this is

The durable **reference** layer of the AI guidance system: what the tools,
crates, libraries, platforms, and codebases we touch **are** and how they
**actually behave** — as learned while working on Galvanized, with receipts,
so no later session re-derives the same fact. Memory records what Nick
*ruled*; tickets record what a work *needed*; knowledge records how the
world *works* (e.g. what `iroh::endpoint::Connection::stats()` exposes, what
`jj workspace rename` does and does not touch, which rust targets we build
for and why).

It exists because investigations keep re-deriving the same facts — ticket
`002-subduction-keyhive-exploration/010` re-verified iroh's stats APIs from
scratch; the 2026-12-11 `/flow` rework re-verified jj's workspace commands
from source. Both are now seed entries here.

### Scope (the admission test)

**Admission test (ratified by Nick, 2026-12-11):** a fact enters this base
when **a galvanized session needed it, verified it, and a future
galvanized session will plausibly need it again** — whether the fact is
about Galvanized, a dependency, a tool, or a sibling project. By that test:

- **In:** facts about sibling-project internals verified while doing
galvanized work on them (e.g. `subduction_iroh` accept behavior learned
wiring `galvanized-nsh`'s contacts flow — receipts live in galvanized
tickets), alongside dependency/tool facts our work verified (iroh, jj —
the current seeds).
- **Out:** facts gathered about a repo with no galvanized need (idle
exploration, other projects' planning), and facts learned in sessions
working another project's own context (e.g. gpui-kit story work) — those
belong to that repo's own records.

The taxonomy the test feeds:

- **Galvanized itself** — toolchain, build/run, crate-inventory, and
  mechanism facts not owned by [`ARCHITECTURE.md`](../ARCHITECTURE.md)
  (that file stays the canonical, Nick-owned code map; knowledge/ links,
  never duplicates).
- **Dependencies and libraries we build on** (iroh, noq, gpui /
  gpui-component, ropey, …), as this workspace's work encounters them.
- **Tools and infrastructure** (jj, cargo, rust targets, the observability
  stack, platform notes) — practical, verified behavior, including
  tool-behavior facts that look like traps.
- **Cross-project facts** surfaced by galvanized work while touching
  sibling projects in this workspace (subduction, keyhive, …) — recorded
  from the galvanized session that hit them.

### Division of labor (what does *not* live here)

| It is | It goes to | How this base relates |
|---|---|---|
| Nick's ruling / settled decision | [`memory/DECISIONS.md`](../memory/DECISIONS.md) | cites it; never restates it |
| A gotcha with evidence + fix | [`memory/KNOWN_TRAPS.md`](../memory/KNOWN_TRAPS.md) | may cross-link the underlying mechanism |
| A process rule, boot step, convention | `AGENTS.md`, [`CONVENTIONS.md`](../CONVENTIONS.md) | process stays with process |
| How galvanized's code is shaped | [`ARCHITECTURE.md`](../ARCHITECTURE.md) | links to it |
| Domain vocabulary | [`memory/GLOSSARY.md`](../memory/GLOSSARY.md) | terms stay there |
| A work unit's design/plan/verification | [`tickets/`](../tickets/) | harvests the *learning* after it is verified; cites the ticket |
| Speculation, unverified claims | nowhere in this tree | honesty bars apply |

## Layout and naming

- **One directory per subject** — the thing you would grep for: a tool,
  crate, library, platform, or project. Flat under `knowledge/`, kebab
  lower-case names (`jj/`, `iroh/`, `gpui/`, `cargo/`).
- **Each subject directory carries a `README.md`** — small and stable:
  what the subject is, the version(s) we pin, canonical doc links, and an
  index of its notes (one line each). The subject README is opened when the
  first note lands and updates when versions or links move.
- **Notes are topic files** in the subject directory, kebab names,
  fact-shaped titles. A note states facts in operational terms — what a
  session needs to *use* or *avoid* — not a narrative of how we found out.

Example of the grain (initial seeds): `jj/workspace-lifecycle.md`,
`iroh/telemetry-observability.md`.

## Note format

Every note opens with this block (a fact-shaped `<h1>` over it):

```markdown
**Learned:** YYYY-MM-DD · **Updated:** —
**Applies to:** <version / config pin>
**Confidence:** verified · observed · relayed
**Sources:** <the receipts: file paths, doc links, ticket paths, DECISIONS entries>
```

- **Confidence bar.** `verified` = checked against a primary source this
  session (source read, command run, doc matched to our pinned version).
  `observed` = seen in practice here without reading the underlying source.
  `relayed` = adopted from a trusted record (cited); acceptable for
  load-bearing facts, flagged honestly.
- **No invented defaults.** Inferences are marked `INFERRED` inline or are
  not written. Versions are pinned so facts decay visibly.
- **Living documents.** Notes update in place; add an `Updated:` entry
  summarizing the change; superseded claims get struck through, not
  deleted, until the next note or update replaces them.
- **English.** Same as the rest of `docs/ai/`.

## Editing discipline

- Use the editor's read/write tools for these files, never `cat >>` /
  `sed` / scripted writes (same rule as memory).
- Edits happen in the **active worktree**; fleet agents read like memory
  but do not write (see `/harvest` boundaries).
- Knowledge is **never** edited mid-claim: a note contradicted by fresh
  evidence gets fixed in place with the `Updated:` line and the new
  receipt — no trailing corrections elsewhere instead.

## Harvest runs — two modes

Work rolls up into this base through the
[`/harvest` skill](../../../.agents/skills/harvest/SKILL.md), which runs in
two modes (Nick, 2026-12-11: auto-harvest is enabled for fleet work):

- **Explicit** — Nick invokes `/harvest` (optional scope hint) from the
  default workspace: the full window → inventory → route → write → log
  ceremony, over ticket/decision/trap records and the current session.
- **Auto at end of task (fleet/flow sessions only)** — before closing out
  (so the notes ride the agent's own workstream onto `main` with the work
  that produced them), a fleet agent harvests **its own session's**
  verified learnings into its worktree's `docs/ai/knowledge/`: same
  format, receipts, confidence bar, and routing rules, with the window it
  already knows — this session. Writes are confined to new/updated notes,
  the touched subjects' README indexes, and **one** appended dated line in
  the log below. A session with nothing verified or observed to record
  skips harvest and says so in one line — never inventing material.

Every run — explicit or auto — appends a dated line to the log below
(window covered, subjects touched, sources): the log is both the audit
trail and the "already harvested" marker backing the next run's window.
Concurrent workstreams appending log lines / index rows may produce small
text conflicts; resolve at landing and state what was resolved.

### Harvest log

- **2026-12-11 (initial seed)** — opened `jj/` (workspace-lifecycle facts
  verified against jj 0.47.1 source during the `/flow` protocol rework,
  this day) and `iroh/` (telemetry API facts from ticket
  `002-subduction-keyhive-exploration/010`, docs-verified 2026-12-10
  against our pinned versions; recorded in `DECISIONS.md` 2026-12-10).
- **2026-12-12 (fleet auto-harvest, `iroh-bandwidth-telemetry`)** — window:
  this session's work (ticket 002/010 implementation + 002/008 Q2 wiring).
  Updated `iroh/telemetry-observability.md` in place (live-verified while
  wiring the tracker: the two `closed()` shapes, the drop-blocked
  auto-close a polling registry hits, the path-stats direct/relay split,
  the end-to-end per-(peer, ALPN) shape, and the observed relay
  onboarding timing); opened `subduction/` with
  `keyhive-storage.md` (the `KeyhiveProtocol` ingest / batch-archive /
  `compact` wiring facts, source-read at the pinned rev). Sources: the
  pinned iroh 1.5.0 / subduction 9715a472 sources, ticket 010, the
  `ConnTracker` implementation + its relay-gated smoke.
- **2026-12-12 (explicit /harvest, Nick-directed)** — opened `nsh/`
  (subject README + four notes: gallery-rs theming/finishes, component
  patterns, motion + visual candy, responsive shell). Window: this
  session's survey of `nsh/examples/gallery-rs` at NSH 0.6.0, all facts
  read from the primary sources (`native/src/ui/*`, `shell.rs`,
  `demos/`, `theme.json`); scoped for porting the patterns into
  `galvanized-nsh`'s UI (cf. `docs/ai/FLEET_WAVES.md`).
- **2026-12-12 (second run, explicit /harvest, Nick-directed)** — expanded `nsh/`
  with four notes from NSH **0.8.0 documentation** (nsh docs tool):
  normative visual language, motion system, styling/Tailwind/theme
  tokens, reactivity + component model. Window: this session's docs
  exploration; all facts verified against the served doc pages
  (`docs/design-guides`, `docs/coding-guides`, `docs/styling`,
  docs/tailwind`, `docs/layout`, `docs/reactivity`,
  `docs/jsx-and-components`, `docs/animation`). Docs cover NSH 0.8.0
  while the local tree pins 0.6.0 — version-skew caveat recorded in the
  subject README and each note's Applies-to.
- **2026-12-12 (fleet auto-harvest, `design-overhaul`)** — expanded `nsh/`
  with `0-8-1-migration.md` (window model v2 — the host never shows, apps
  declare windows with `window()`; clipboard `Answer`; the per-runtime
  reactive graph + test recipe; the macOS backend's unimplemented
  `Tokens` command at 0.8.1). Window: this session's ticket `003/010`
  work — the 0.5.1 → 0.8.1 bump, the shares framing fix, the theme, and
  the no-window boot regression root-caused and verified fixed in the
  running app. Sources: nsh-core/nsh-platform-macos 0.8.1 sources,
  nsh docs tool, galvanized-nsh's `src/lib.rs` boot fix + tests.
- **2026-12-13 (fleet auto-harvest, `address-book`)** — expanded `nsh/`
  with `native-alert-dialog-inputs.md` (at most one native-alert text
  field, absent on Windows/Linux/terminal/GPUI hosts — typed-input app
  dialogs need an app-UI surface; galvanized-nsh's quick-add panel is
  the worked example), and updated `reactivity-and-component-model.md`
  in place (nsh-core 0.8.1 closure-capture facts: `Signal<T>` is `Copy`,
  `when`'s builders are `Fn` so nested builders need per-call clones of
  non-`Copy` values). Window: this session's address-book reimagining
  (roster + contact page + quick-add). Sources: nsh-base/nsh-core 0.8.1
  registry sources read directly; the compiler errors reproduced and
  fixed in `crates/galvanized-nsh/src/ui/`.

## Design questions

- ~~Harvest trigger~~ — **resolved 2026-12-11:** auto-harvest at end of
  task is enabled for fleet/flow sessions; explicit `/harvest` remains the
  Nick-side ceremony (see "Harvest runs — two modes").
- ~~Other-repo scope~~ — **resolved 2026-12-11:** Nick ratified the
  admission test ("Yes that works" — see `DECISIONS.md`); it now lives as
  normative text under "Scope (the admission test)". No design questions
  are open; this section stays as the strike-through record.
- 2026-12-12 design2: phase 5 of 010 (sidebar shell + motion pass) landed in worktrees/design2, one harvest note on the 0.8.1 motion/shell APIs.
- 2026-12-13 design2: the RichEditor own-session finding (0.8.1 exposes run/node_rect/tables; no bump needed) — see 003/011 and knowledge/nsh/rich-editor-own-session.md; phases 1–5 + block editor, ticket copies + persistence fixes landed in worktrees/design2.
- **2026-12-13 (fleet auto-harvest, `research-hexarch`)** — opened `hexarch/`
  (subject README + `rust-hexagonal-pattern.md`: the ports/adapters pattern
  distilled from the How To Code It guide, page v1.1.7, Parts I–IV read
  this session; Part V unpublished) and `libp2p/` (README +
  `swarm-integration-shape.md` from a read-only survey of the *local*
  rust-libp2p checkout pinned at `b8c3b282`, 2022-09-05 — staleness
  flagged at note and subject level), and expanded `subduction/` with
  `host-seams.md` (subduction `Config` effects bundle, keyhive's 8-param
  `Keyhive` construction, onomancy `Namestore`; observed where
  galvanized's own tree pins the seams, relayed elsewhere). Window: this
  session's ticket 002/014 research (hexagonal architecture for the p2p
  core); the full mapping, anchors and recommendation live in the ticket.
- **2026-12-13 (fleet auto-harvest, `hexarch`, second run)** — window:
  the runtime smoke regression (contacts lost across restart, ticket
  002/008 + 002/014) and its triage. Expanded `nsh/` with
  `reactive-effects-in-test-runtimes.md` (bare runtime + detached-owner
  spawn = ambient-executor panic in nsh-core 0.8.1 — effects cannot be
  exercised end-to-end headlessly). Landed
  `restart_tests::contacts_persist_across_restart_after_a_delta_publish_and_reseal`
  (the store/adopt path verified green through the effect body's exact
  steps). Sources: `lib.rs::spawn_special_republish_effect` + the
  restart tests + the reproduced panic.
