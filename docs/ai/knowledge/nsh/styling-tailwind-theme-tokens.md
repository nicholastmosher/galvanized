# NSH 0.8.0 styling and Tailwind: one native style set, three frontends; theme tokens with light/dark; natively applied state styles

**Learned:** 2026-12-12 · **Updated:** —
**Applies to:** NSH docs 0.8.0 (topics `docs/styling`, `docs/tailwind`, `docs/layout`)
**Confidence:** verified
**Sources:** NSH docs tool, topics `docs/styling`, `docs/tailwind`, `docs/layout` (NSH 0.8.0). Gallery confirmation: [`gallery-rs-theming.md`](gallery-rs-theming.md).

## One style set, three frontends

Rust typed methods (`.p_4()`, `.bg(color)`), TSX `style` prop, and
Tailwind classes lower into the **same** native styles; only changed
properties are sent. Names and values are CSS/Tailwind-4's, in native
forms:

- Lengths are **points** (density-independent); percentages relative to
  parent; durations ms; Tailwind spacing step = 4 pt; `rem` = 16 pt.
  Half-point (`px(0.5)`) is a one-px hairline on 2× and still draws one on 1×.
- Defaults: children in a **column**; `flexShrink: 0` (web is 1); min
  sizes 0; text black 14pt weight 400; border color = `currentColor`;
  `display: "flex"` alone means a row; new views carry no style.
- Combining: later methods win in Rust; TSX `style` wins over `class`;
  within one style the specific property beats its shorthand;
  TSX style arrays merge left-to-right skipping falsy entries.
- Reactivity: any style value given as a closure/signal re-applies only
  that property when the signal changes. In Rust `.bg(move || ..)`,
  `.when(cond, |v| ..)` (decided at build), `.style_when(signal, |s| ..)`
  (switches at run time).

## Dark mode and colors

- Rust colors take `AdaptiveColor` — a light/dark pair the platform
  switches **natively without a render**; `.dark(|s| ..)` styles; `dark()`
  reads the appearance; theme tokens are adaptive by default. This is the
  mechanism behind the gallery's `tone()` pattern.
- TSX: CSS colors incl. `oklch`; Tailwind `dark:` variant; `colorScheme()`.
- Default text is black in both appearances — set colors explicitly.

## State styles are applied natively (no round trip)

`active:` / `hover:` / `focus:` / `focus-visible:` / `focus-within:` /
`disabled:` / `selected:` / `checked:` / `indeterminate:` /
`aria-expanded:` / `aria-pressed:` / `group-*:` / `data-*:` variants
(in Rust: `.active(..)`, `.hover(..)`, `.selected_style(..)`, …) are
re-applied by the core when tracked state changes; press/focus state is
tracked natively. Semantics: `focus-visible` shows only when the keyboard
moved focus (a tap does not; text inputs always show it); `active:` vs
`aria-pressed:` (press-in-progress vs toggle-on); a `disabled` element
skips its own hover/active/focus classes but keeps value classes
(`checked:`).

Three traps documented as differences from web CSS:

1. **State backgrounds replace gradients** in NSH (`active:bg-*` on a
   `bg-linear-*` surface shows the state color — CSS would never show it);
2. **Focus rings are never clipped away**: when an ancestor clips
   (`overflow-hidden`, scroll, list), a shown focus state draws the
   outward ring **inside** the border instead (ring→inset-ring,
   outline-offset negated);
3. `line-clamp-*`/`truncate`/`select-*`/`caret-*`/`placeholder:`/`selection:`
   are style keys, so they work under state variants.

Class resolution is **native and cached** (parsed once per distinct string,
no CSS/JS); variants re-applied on state change; `class` string is dynamic
(splice in a signal); `classList` maps class→condition; later classes win
(append caller classes freely, no tailwind-merge); unknown classes warn at
build (`nsh build`) and once at run time.

## Theme tokens (nsh.json `"theme"`)

- shadcn-shaped tokens (`background`, `foreground`, `card`, `popover`,
  `primary`, `secondary`, `muted(-foreground)`, `accent`, `destructive`,
  `border`, `input`, `ring`, `chart-1..5`, `sidebar`, `radius`,
  `font-sans`, `font-mono`) + any app token (`"up": "#16a34a"` →
  `bg-up`, `text-up/30`, `theme().color("up")`, `token("up")`).
- Token classes (`bg-(--name)`, `rounded-(--radius)`) and Rust `theme()`
  methods; **a token has light and dark values, so it follows the
  appearance with no `dark:` class**. Your Tailwind-side colors win over
  tokens when the name collides.
- The theme can change **while running** (`setTheme(theme)`; embedding
  hosts push brand overrides): classes naming tokens and Rust bindings
  reading `theme()` re-resolve natively, no JS. Runtime density/zoom =
  number tokens (`"control-h": "36px"`) named in classes
  (`h-(--control-h)`) and changed via `setTheme`.
- `token(name)` (TSX) is reactive and typed from the theme via generated
  `.nsh/types/nsh/tokens.d.ts` — use it where classes can't reach (canvas
  drawing, charts).

## Surface effects worth porting

- `borderCurve: "continuous"` (`.border_curve(BorderCurve::Continuous)`,
  class `corner-squircle`) — iOS-style superellipse corners.
- CSS gradients incl. `repeating-*` for **hatching/ruled grids**
  (`repeating-linear-gradient(45deg, #line 0 1px, transparent 1px 8px)`);
  stop positions can be lengths (bands stay fixed while resizing).
- Filters/backdrop: `backdropFilter: blur()` frosted glass with per-platform
  system materials (iOS `backdropMaterial`, macOS `NSVisualEffectView`
  material via `macos={{ backdrop: ... }}`, Windows 11 blur backdrop);
  Apple Liquid Glass via `glassEffect` + `glassTintColor` (iOS/macOS 26+).
- **Progressive blur** recipe (header-over-content fade): five stacked
  masked `backdropFilter` layers, radius doubling per layer, `maskImage`
  linear-gradient bands; Rust `.mask_linear(..)`. GPUI draws no
  `maskImage`/`backdropFilter` — give those targets a fading
  `backgroundImage` instead.
- Transitions: name property groups (`transition-transform` etc.);
  `spring(stiffness, damping)` as a timing function; keyframe presets
  `spin`/`ping`/`pulse`/`bounce` run natively; sizes/positions are layout
  and do **not** transition — use `LayoutAnimation`.
- Shadows follow the rounded shape; layers as numbers for animated values;
  Android shadows need a (non-transparent) background.

## Layout specifics

- Taffy flexbox/grid; `flex: 1` = grow 1/shrink 1/basis 0; `min-w-auto`
  restores content-minimum shrink stop; text in `flex-1` rows shrinks and
  wraps rather than pushing siblings.
- `onLayout` reports frames in points; `window()`/`windowSize()` reactive
  (read in styles to follow rotation/resize); Tailwind breakpoints compare
  against the **window**, not the device.
- RTL: physical `left`/`right` keep sides; logical `start`/`end` follow
  direction — write leading/trailing as start/end (`ps-*`, `.ms(..)`).
