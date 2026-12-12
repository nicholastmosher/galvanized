# 010 — UI design-system overhaul on NSH 0.8.x: theme tokens, a shared `ui/` layer, motion, and a stable shell

**Status:** REFINED — Nick ruled all five design questions 2026-12-12
(answers recorded in the section below) and signed off ("Refined") the
same day; ready to pick up
**Depends on:** 003 (D3 three-tab split, LANDED 2026-12-10 — the structure this redesigns)
**Blocks:** —

## Why

The NSH prototype's UI works, but it is a prototype UI: one 3,200-line
file, hand-rolled controls, no design tokens of our own, and zero motion.
Meanwhile the NSH project has published its **normative design guides**
(design/coding guides served at 0.8.0 via the nsh docs tool) and three new
minor versions of the platform crates since our pin. This ticket brings
`galvanized-nsh` up to NSH 0.8.x and, on top of that, reworks its UI to
follow NSH's design guidelines, measured against the reference knowledge
already harvested into `docs/ai/knowledge/nsh/` (the gallery-rs pattern
notes and the 0.8.0 docs notes).

The knowledge base holds the full best-practice picture:

- `nsh/design-guides-visual-language.md` — semantic-only color tokens,
  spacing grammar, text tiers, density, elevation, stable shells.
- `nsh/design-guides-motion.md` — the required motion inventory, tool
  taxonomy, tokens, named recipes.
- `nsh/styling-tailwind-theme-tokens.md` — one style set, natively applied
  state styles, `nsh.json` theme tokens.
- `nsh/reactivity-and-component-model.md` — unit choice, three-layer
  architecture, presentation rules.
- `nsh/gallery-rs-*.md` — the worked example of an app's `ui/` layer
  (theme/controls/parts/page/shell split, builder + motion-control
  patterns, responsive shell).

## Current state (anchors — re-derive before leaning on)

All anchors re-derived 2026-12-12 against the active worktree,
`crates/galvanized-nsh/` — **verified equal to jj rev `nuu`** (the
working copy sits directly on it; all merged fleet work is beneath,
incl. `src/shares.rs`, `src/inbox.rs`, the share views and telemetry
rows in `ui/mod.rs`):

- **One-file UI, no design-system layer.** `src/ui/mod.rs` (~3,200 lines,
  51 items) holds every view plus the shared controls. The only reusable
  pieces are `action_button` (L29–46), `input_field` (L48–57),
  `section` (L95–104), `hex_text` (L111–154). There is no Card/Row/Badge/
  button-variant vocabulary, no `ui/` module tree, no theme module.
- **No app theme.** `nsh.json` (L1–6) carries no `"theme"` key — the app
  reads NSH's *default* tokens (`theme().border` L53, `.muted_foreground`
  L141, `.foreground` L101). Token usage is semantically correct — the gap
  is identity (no app palette, no light/dark tuning, no app-added roles).
- **Anti-pattern tab selection.** `tab_strip` (L533–578) switches each
  tab's background (`is_selected()` if/else at L553–559) — exactly the
  pattern NSH's design guides forbid: "draw one selection background and
  slide it to the chosen item … rather than one background per item
  switching on and off" (`nsh/design-guides-motion.md`). No sliding
  indicator, no motion.
- **Zero motion.** No `animated_value`, spring, `transition_*`, or
  `bind_*` anywhere in `mod.rs` (verified by read + outline). Tab changes,
  the error banner (L618–632), and state swaps are instant. The 0.8.0
  design guides make a written **motion inventory** a completion
  requirement for every screen.
- **Tab switching via `dynamic` closure.** `dashboard_view` L634 uses
  `dynamic(move || match active_tab.get() { .. })`. The reactivity docs
  warn a closure choice rebuilds its branch on every change and prefer
  `when`/`<If>` for multi-element branches (INFERRED consequence: input
  focus/typing state is lost on tab switches because the branch is
  rebuilt; verify at pickup under 0.8.x).
- **Literal geometry, opacity-fade states.** Inline radii `px(8.0)` /
  `px(6.0)` / `px(4.0)` (L39, L547, L119), text sizes `px(14.0/16.0/18.0)`
  (L100, L713, L716); hover/active are opacity fades of the same color
  (L41–42, L120–128) instead of semantic hover tokens; input focus is just
  a lightened border (L54) with no focus-visible treatment. The 0.8.0
  coding guides make literal product points and palette-derived state
  colors review findings.
- **State plumbing.** `dashboard_view` takes **31 signal parameters**
  (L580–612); `contacts_tab` (L689–704) threads 14 of them down to
  `address_book_view`/`connections_view`; `App` (`src/lib.rs` L652–947)
  owns the signal forest inline.
- **No shell adaptation.** Single column (`gap_4` L613, L705) inside one
  full scroll (`lib.rs` L928–947, `px_6().py_4()`): no sidebar workspace at
  window widths, no region-scoped scrolling, no safe-area application —
  the design guides' "stable shell + responsive ladder" unapplied.
- **Version gap (verified on crates.io 2026-12-12):** `nsh-base` /
  `nsh-core` / platform crates pinned at **0.5.1** (`Cargo.toml` L10–11,
  L59–65). Published: 0.8.0 (2026-12-02), **0.8.1 (2026-12-04, the ruled
  target)**, 0.9.0 (2026-12-09, newest); the nsh docs tool serves 0.8.0
  as `latest`. 0.8.1 verified for `nsh-base` and `nsh-platform-macos`;
  verify `-linux`/`-windows` at pickup. The sibling local `nsh` tree
  (knowledge-base source) sits at 0.6.0.
- Accessibility groundwork to keep: roles/states on tabs and buttons
  (L45, L153, L548–552) are correct — the overhaul must not regress them.
- `DebugExt` red-border debug helper (L19–26) is a dev artifact living in
  the UI module.

## Audit → Proposal (the overhaul, ordered)

1. **Bump the platform first** (independent, unblocks everything):
   `nsh-base`/`nsh-core` → **0.8.1** and the three platform crates
   likewise (ruled Q1; base revision jj `nuu`). Migrate changed APIs,
   then re-run the crate's checks and the two-peer dial test before
   touching any styling.
2. **Own a theme.** Add `"theme"` to `nsh.json` (ruled Q2): a galvanized
   palette — **dark-first with an orange accent** — over the shadcn
   roles (background/foreground/card/popover/primary/secondary/
   muted(-foreground)/accent/destructive/border/input/ring) plus app
   roles the UI needs (e.g. `up`/`down`-style pair for connected/
   unreachable states — the contacts and telemetry rows both want it).
   Light-appearance counterpart: undecided (open sub-point in the
   answer above); if shipped, chosen before merge rather than reusing
   NSH's default light tokens.
3. **Split `ui/mod.rs` into a `ui/` tree** following the gallery-rs shape:
   `theme.rs` (motion constants; token helpers; the three text tiers),
   `controls.rs` (Button with variants/sizes/disabled built on states,
   sliding-indicator Segmented for the phone tab strip, switch row),
   `parts.rs` (Card/Section/Row/Badge/Meter builders with `styled_root!`/
   `content!` macros, header roles), `page.rs` (scroll region + responsive
   column rules), `shell.rs` (the stable shell per step 7, incl. the
   landed share/inbox/telemetry views). Retire `DebugExt` in the move.
4. **Re-home shared state.** Replace the 29-signal parameter chains with
   one UI-state context (provide once at `App`, read with `use_context`,
   or narrow per-tab sub-structs) — reactivity notes' context pattern.
   No behavior change intended.
5. **Motion pass per screen** (design guides' required inventory, written
   into this ticket or a `DESIGN.md` before coding each screen): sliding
   tab selection (animated value, `SETTLE`-style spring per gallery
   constants), hover washes/press scale as state styles, staged content
   entrances (appear 40 ms stagger, capped), error/notice entrance motion,
   reduced-motion honored throughout (`motion-reduce` equivalents).
6. **Semantic details sweep:** text tiers with `tabular_nums()` on
   hex/IDs/counts; radii from one scale; hover/active from new hover
   tokens; `role="header"` on section titles; focus-visible rings on
   inputs; cursor left at platform defaults.
7. **Shell and responsiveness (ruled Q4):** at desktop widths the app
   becomes a **sidebar workspace** — persistent navigation (Contacts /
   Documents / Settings) beside the work area, following the gallery-rs
   shell recipe (fixed inset sidebar, hairline divider, hover/selected
   row states, accent selection bar; threshold from
   `window().width`, cf. `nsh/gallery-rs-responsive-shell.md`); phones
   keep the single column with the sliding tab strip. Scroll only the
   region that overflows (`page.rs` scroll wrappers instead of one
   whole-screen scroll); apply safe-area insets; test at multiple
   window widths and text sizes per the coding guides.
8. **Replace the per-tab `dynamic` with `when`/`otherwise` branches** so
   dormant tabs keep their state (ruled Q5): the global error banner
   (L618–632) moves to the **error norms** — a dismissible toast/notice
   surface (semantic tinted fill + colored text, entrance motion, edge
   slide per the motion recipes), replacing the stuck banner slot; the
   per-action inline errors stay where they are.

Suggested phasing: (1) platform bump → (2)(6) theme + semantic sweep →
(3)(8) structure → (4)(5)(7) state/motion/shell — each phase lands on
rev `nuu`'s merged tree (shares, inbox, notifications, telemetry views
included), so wave work is already in the codebase being re-homed rather
than in flight; nothing further needs coordinating.

## Design questions for Nick

**All five ruled by Nick, 2026-12-12** (chat; answers recorded here):

1. **Target nsh version — 0.8.1 or 0.9.0?** — **ANSWERED: 0.8.1** ("to
   match the docs"). Verified published: `nsh-base` 0.8.1 (2026-12-04)
   and `nsh-platform-macos` 0.8.1; verify `-linux`/`-windows` platform
   crates at pickup.
2. **Own theme or NSH default?** — **ANSWERED: our own theme** — **dark
   with an orange accent**. Open sub-point (noted, not re-asked): the
   light-appearance counterpart is undecided; default is shipping the
   dark palette as the identity and choosing light values before merge
   rather than reusing NSH's default light tokens.
3. **Sequencing vs the active fleet waves** — **ANSWERED: moot.** All
   outstanding fleet work Nick needed for now is merged; the work builds
   from jj rev **`nuu`** (`nuumnyqmwqzl`, "Draft NSH UI update ticket" —
   the commit that filed this ticket). Working copy verified sitting on
   `nuu` 2026-12-12; this ticket's anchors were re-derived on that tree.
4. **Stable shell for wide windows** — **ANSWERED: sidebar workspace** —
   persistent navigation beside the work area at desktop widths; phones
   keep the single column (see proposal step 7).
5. **Error/feedback treatment** — **ANSWERED: move to the error norms** —
   the persistent banner becomes the feedback-norm surface (semantic
   tint + colored text, entrance motion, dismissible); the `error_msg`
   plumbing follows.

## Verification

Plan (to be executed at pickup):

- `cargo fmt` / `cargo clippy -p galvanized-nsh --all-targets` /
  `cargo test -p galvanized-nsh` after the platform bump and after each
  phase.
- Bump verification: headless two-peer smoke (`dial_flow_two_peer_gate_admits`
  shape) still green on nsh 0.8.x before styling work starts.
- Per-phase runtime smoke: create vault → unlock → Contacts/Documents/
  Settings tabs, contact page, share flow surfaces; confirm tab switching
  keeps input state (Q8's `when` change), confirm light **and** dark
  render, confirm motion reduced-under the OS setting.
- Light/dark screenshots of every tab before/after each phase, per the
  arc's runtime-verification rules; the motion inventory lines checked in
  the running app, as the design guides require.
- `cargo xtask compat`-style API checks do not apply here (consumer, not
  the platform); instead any 0.8.x API renames are resolved at the call
  sites and noted in the landing notes.

Anything touching `vault_screen_view` styling must not change boot/unlock
behavior — the vault is the security boundary (ticket 002/011–012 arc);
styling-only diffs there, verified by the existing vault tests.
