# Gallery theming: a role palette over raw colors, adaptive pairs, and Finish surfaces

**Learned:** 2026-12-12 · **Updated:** —
**Applies to:** NSH 0.6.0 (`examples/gallery-rs`, shared with `examples/gallery`'s TSX `ui.tsx`)
**Confidence:** verified
**Sources:** `nsh/examples/gallery-rs/native/src/ui/theme.rs` (all line anchors below are that file unless noted), `nsh/examples/gallery-rs/theme.json`

How the gallery (both the Rust and TSX ones) paints itself: three layers —
a **semantic role palette** of appearance-adaptive colors, a **Tone** vocabulary
pairing each meaning with its tint, and a **Finish** system that turns
"surface" into gradient + shadows + rim + blur. Applying this to
`galvanized-nsh` means porting the layers, not the hex values.

## 1. Role palette, not raw colors

`colors` (theme.rs L35–83) defines ~22 `AdaptiveColor` roles, each a
light/dark pair built by `tone(light, dark)` (L27–32): `BACKGROUND`,
`SURFACE` (card), `INSET` (surface sunk into a card), `RAISED` (control on
card), `BORDER`, `LINE` (hairline inside insets), `TEXT`, `MUTED`,
`FAINT` (counts, notes, chevrons — a third text tier), `ACCENT`
(as foreground: text/icons/lines) vs `ACCENT_FILL` (as fill) vs
`ON_ACCENT`, `LIGHT`/`ON_LIGHT` (the main action's button is *inverted*
fill — dark on the light page, light on the dark one), `TRACK`/`KNOB`
(switch parts), `CODE`, `INFO`/`WARN`/`DANGER`, and `UP`/`DOWN`
(rising/falling figures — distinct hues, green vs the danger red).

Key mechanics:

- `AdaptiveColor` is native: the platform switches colors with the
  appearance **without a re-render** (theme.rs doc L6–8). Only consumers
  that need *one* concrete color (canvas painting, gradient interpolation,
  a header) resolve it at render time (`cx.color(..)` per the doc; the
  stocks demo resolves via its `color()` helper before painting).
- Shadows are adaptive the same way: `Finished::adaptive_shadow(light,
  dark)` applies `shadow(light)` + `.dark(|s| s.shadow(dark))`
  (L550–558). Every Finish carries separate light/dark shadow sets.
- You can synthesize one-off adaptive pairs from the roles' halves:
  `AdaptiveColor::new(other.light, other.dark)` (`shell.rs` L219–220 uses
  it for sidebar hover/selected fills), and `rgb_a(hex32, alpha)` builds
  translucent colors (L22–24).
- Dark-mode rule of thumb read off the values: light shadows are a warm
  black (`INK #14140a`), dark shadows are plain black at higher opacity,
  white highlights drop to 4–9% opacity but never disappear.

Text never appears without its tier: `TEXT` / `MUTED` / `FAINT`. Figures,
counts and chart numbers use `.tabular_nums()` everywhere (parts.rs
`caption`, `Figure`, `Stat`, `legend`; controls.rs segment counts). Only
code uses `MONO` ("monospace"); UI numerals use the system font (L153–155).

## 2. Tone: meaning + its tint

`tints` (L86–101) gives each semantic color a translucent wash (~10–16%
alpha of its own hue) for fills *behind* text — badges, chips, status
pills. `Tone` (L105–151) is a `PropEnum` pairing `color()` (foreground —
Neutral→MUTED) and `tint()` (background — Neutral→RAISED). Every colored
mark (Badge, Figure's note, Stat, Meter) takes `impl IntoReactive<Tone>`
instead of three color params, so tone can be a signal. Badge renders
`bg(tone.tint())` + `finish_shadow(Finish::Chip)` + a 10%-opacity rim of
its own foreground; `.outline()` swaps fill for a rim in the color
(parts.rs L713–750).

## 3. Radii, motion, theme.json

- Radii as three named constants (L158–165): card **16**, inset **12**,
  control **10**. Pills/circles derive from height (`h/2`).
- Shared motion constants (L168–189): `PRESS` spring 520/34 (finger sink),
  `SETTLE` spring 320/30 (knobs, indicators), `ENTER` timing 420 ms
  cubic-out (content in). Every control shares these — see
  [`gallery-rs-motion.md`](gallery-rs-motion.md).
- Size system (doc L3): sized for phones — 16 pt page gutters, 44 pt touch
  targets (Button/Row/RoundButton heights), 15 pt body/buttons, 17 pt card
  titles semibold, 13 pt subtitles, 12 pt labels/counts, 32 pt hero
  figures with −0.5 letter-spacing.
- `theme.json` carries the shadcn-shaped cssVars (`background`,
  `foreground`, `card`, `popover`, `primary`, `secondary`, `muted`,
  `accent`, `destructive`, `border`, `input`, `ring` + `theme.radius`
  12px) for light and dark — the base-layer tokens NSH primitives see.
  The app's Rust palette is a richer layer on top, not a duplicate. Note
  the dark `ring` is the citrus accent (`#c8f26d`) — focus rings adopt the
  brand color.

## 4. Finish: depth as a reusable token

`Finish` (L238–262) is the gallery's signature layer: eleven named
surfaces — `Card`, `Inset`, `Raised`, `Light`, `Accent`, `Track`, `Knob`,
`Pill`, `Chip`, `Glass`, `Menu`. Each maps to a static `Look` (L265–279):

- optional `fill` color under a **top-to-bottom gradient** of 2–3 stops
  with fractions of the height (e.g. Card: `#ffffff → #fdfdfc` light,
  `#1b1c20 → #191a1d` dark; Accent: citrus `#d6f78a → #c1ea5c`);
- separate light/dark **BoxShadow arrays** — the recipes worth copying:
  - *lift`: an outer shadow with **negative spread** (e.g. `lift(14, 32,
    -18)`) "lifts the surface without hazing around its edge" (L203–214) —
    tight edge, soft falloff;
  - a 1px **inner white highlight** as the top rim of light so surfaces
    read as physical (even dark mode keeps a 4–7% one);
  - `inner()` with spread>0 for inset wells (Inset, Track), `inner(-1)`
    for a bottom lip (Chip, Menu);
- optional `border` (rim color — caller sets width): translucent ink/white
  for Pill/Glass/Menu;
- optional `backdrop_blur` (20–24 pt) for Glass/Menu: translucent fills
  (`GLASS` fill 66% opaque) + a top-to-bottom white sheen gradient whose
  alpha dies by 60% of the height; `Menu` is "glass, denser for reading"
  (84% fill, stronger drop shadow).

Applied through the blanket trait `Finished` (L502–561, impl'd for every
`Styled` element): `.finish(Finish::Card)` in one call sets fill+gradient,
shadows, rim and blur; `.finish_fill()` / `.finish_shadow()` split it;
`.adaptive_shadow(lights, darks)` for one-off shadow sets. `inset_shadow()`
(L564–566) is the escaped helper for adding a custom inset layer.

## 5. The design language in one line

A graphite page (dark) or paper one (light), white cards with inset wells
inside, one citrus accent (`ACCENT_FILL #c8f26d` as fill; the text
foreground form flips green `#4a840a` in light / lime in dark), tabular
system-font numerals, monospace only for code. Everything is a role, a
tone, or a finish — demos never write hex.

## Applying to Galvanized

- Port the three layers into `galvanized-nsh`'s ui module as a `theme`
  module: `tone()` pairs + role consts (replace our ad-hoc colors), `Tone`
  with `color()`/`tint()`, and a `Finish` + `Finished` trait — copies of
  the recipes above, including the negative-spread lift.
- Adopt the text tiers (TEXT/MUTED/FAINT) and `tabular_nums()` on every
  figure — the telemetry readout rows and contacts rows both want it.
- Keep `AdaptiveColor` end-to-end so light/dark needs no re-render; resolve
  to concrete colors only in canvas painting contexts.
