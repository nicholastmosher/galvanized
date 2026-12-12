# Gallery motion and visual candy: shared springs, one animated value driving many bound visuals, and canvas effects

**Learned:** 2026-12-12 · **Updated:** —
**Applies to:** NSH 0.6.0 (`examples/gallery-rs`)
**Confidence:** verified
**Sources:** `nsh/examples/gallery-rs/native/src/ui/theme.rs` (motion consts L168–189), `.../ui/animated.rs`, `.../ui/controls.rs`, `.../ui/sheet.rs`, `.../ui/page.rs`, `.../shell.rs`, `.../demos/stocks/mod.rs` + `.../stocks/tape.rs`

The gallery's rule (animated.rs doc L1–3): motion runs **natively** — only
press in/out events reach Rust. Rust code issues springs; the engine
interpolates, and `bind_*` wiring means *no re-render and no Rust work per
frame*. Every candy trick below is a variation of that one idea.

## 1. Shared spring vocabulary

`theme::motion` (theme.rs L168–189) — three values every control shares:

- `PRESS` spring (stiffness 520, damping 34) — "sinking under the finger
  and back";
- `SETTLE` spring (320/30) — "knobs and indicators settling at their
  place";
- `ENTER` timing (420 ms, cubic-out) — "content coming in".

Sheet adds its own `settle(velocity)` (sheet.rs L34–41, 280/30) which
**hands the drag velocity to the spring** so release physics feel
continuous.

## 2. One value → many bound visuals

The core idiom: a single `animated_value` in a 0..1 (or index) space, and
every visual derived from it by binding, never by setting:

- **Toggle** (controls.rs L76–124): `on.spring(knob(next), SETTLE)`;
  track = `.bind_background(&on.interpolate_colors(&[0,1],
  &[TRACK, ACCENT_FILL]))`, knob = `.bind_translate_x(&on.interpolate(&[0,1],
  &[0,20]))`. One spring flips color and position together.
- **Sheet** (sheet.rs L79–134): `offset` is distance-below-rest; the panel
  binds `translate_y`; the **backdrop's opacity is `offset.interpolate(&[0,
  height], &[1, 0])`** — the backdrop fades in proportion as the sheet
  rises. Opening springs from below the window height; closing runs a
  220 ms ease-in *timing*, awaits it, then emits `Close`.
- **Appear** (animated.rs L129–143): drives `opacity` and
  `translate_y(14 → 0)` from one value with the ENTER timing,
  **staggered 40 ms per sibling index (capped at 8)** — used by DemoPage
  (per card), the index (per group), pushed screens.
- **Press** (animated.rs L100–106): `scale.spring(0.97-or-set, PRESS)` on
  down/up. `RoundButton` uses 0.92 for rounder things.

Only-spring-on-change: keep a `stored()` mirror of the owner's prop and
spring in an `effect` when it differs (controls.rs L49–55) — a re-set of
the same value never restarts the animation. First-place-then-spring:
`placed.replace(true)` gates the segmented indicator so initial placement
jumps and only subsequent moves animate (controls.rs L192–204).

## 3. Press-and-hover chrome candy

- Sidebar rows (shell.rs L185–271): 36pt row, `rounded(CONTROL)`, **hover
  fill + active fill** via `.hover()`/`.active()` style variants; selection
  adds a 3×18pt **accent bar** flush-left at 0→1 opacity, icon tint swaps
  MUTED→ACCENT, label SEMIBOLD when active.
- Disabled pressables dim to 0.4 opacity (Press), switches get 8pt
  `hit_slop` (controls.rs L75) — small targets become touchable.
- The switch knob gets **"a drop of glass"**: a specular top — a white
  30%→0 vertical gradient fading out by 60% height — over the knob color
  plus its adaptive Knob shadows (controls.rs L104–122). Same trick in
  `Finish::Pill`/`Glass` looks (theme.rs L397–448).

## 4. Canvas candy (Painter)

`demos/stocks/mod.rs` `sparkline` (L601–686) is the worked example — and
the shape Galvanized's telemetry sparkline (60-sample ring, fleet waves)
wants:

- smooth line = **quadratic curve through segment midpoints** (L614–626);
- area fill = CanvasGradient from the line's top to bottom, tone.opacity
  0.22 → 0.0, then a **fade-in erase**: a second horizontal black→
  transparent gradient painted with `Composite::DestinationOut`, so the
  first 20% of the width fades rather than overdraws (L628–648);
- reference line = dotted at `MUTED.opacity(0.4)` via `line_dash(&[1,3])`;
- the newest point **rings natively**: `Ring { radius, halo, stroke }` of
  `AnimatedNode`s animate radius and alpha (`global_alpha(&ring.halo)`),
  re-triggered on each quote change, with the canvas padding (`RING`)
  leaving room for the halo.

The live tape (`stocks/tape.rs` L94–104) recomputes visible trades per
quarter-second into one `computed` and feeds a spring-driven offset for
the slide — data cadence and animation cadence live in separate signals.

## 5. Layout candy

- Cards **deal into columns** left-to-right (`i % n`) that fade in one
  after another; column count is a `computed` off pane width, so wide/drag
  resizing re-deals without remounting state (`ui/page.rs` L125–208).
- Panes cap at `max_w(n*560 + 48)` and `self_center` (page.rs L170–171) —
  ultra-wide windows grow columns, not line length.
- The sidebar footer shows the **live window size** in monospace and the
  layout threshold as a hint (shell.rs L335–356) — a self-documenting
  layout demo.
- `whole_rows()` (parts.rs L358–364) snaps all vertical spacing to whole
  terminal cells when in the terminal idiom.

## Applying to Galvanized

Adopt the three-value motion constants as Galvanized's entire vocabulary
(and refuse ad-hoc springs elsewhere); use the one-animated-value +
`bind_*` idiom for every control (the contacts status rows and the
telemetry sparkline are direct matches); copy the sparkline recipe with its
pulse ring for the bandwidth readout.
