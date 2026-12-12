# NSH 0.8.0 design guides: the normative visual language (hierarchy, tokens, spacing grammar, alignment, density, elevation)

**Learned:** 2026-12-12 · **Updated:** —
**Applies to:** NSH docs 0.8.0 (docs tool; our local `nsh` tree pins 0.6.0 — treat doc facts as current-NSH norms and verify against the tree before porting exact APIs)
**Confidence:** verified
**Sources:** NSH docs tool, topic `docs/design-guides` § Visual language (and page intro; NSH 0.8.0). Sibling context: [`gallery-rs-theming.md`](gallery-rs-theming.md) (the gallery conforms to these).

NSH's design guides are **normative** ("must" = correctness constraint,
"should" = needs a concrete reason to override) and deliberately
style-agnostic: `nsh/base` owns behavior/focus/accessibility, the app owns
every color, size, radius and spacing. The rules that transfer to
`galvanized-nsh`'s UI layer:

## Hierarchy and emphasis

- Small set of levels: window/page title → section title (`role="header"`,
  screen-reader jumps) → body text → muted text → control labels. Use size,
  weight, spacing, separators **before** color or containers. Avoid cards
  inside cards.
- **Emphasis is a limited budget**: one focal point per local surface; if
  everything is colored/badged/bold, nothing reads as important. Review
  test: hide accent color and decoration — task, selection, summary and
  next action should still be obvious from structure.

## Color: semantic roles only, never raw values

- App UI **must not** contain raw hex/`rgb()`/`hsl()` or palette classes
  (`bg-zinc-100`); read `theme()`/token classes by role (`background`,
  `foreground`, `card`, `popover`, `sidebar`, `muted(-foreground)`,
  `primary`, `secondary`, `accent`, `destructive`, `chart-1..5`, `border`,
  `input`, `ring`). Missing role → add it to the theme file, not the call
  site. This matches the gallery's practice
  ([theming note](gallery-rs-theming.md)) and the docs make it a hard rule.
- Badges are for rapid-scanning state/count/classification and stay mostly
  neutral — "a row of multicolored badges is usually a missing hierarchy
  decision."

## Spacing: a semantic scale and spatial grammar

- Semantic scale ≈ 2 / 4 / 8 / 12 / 16 / 24 / 32 pt (Tailwind step = 4 pt);
  type near 12–20 pt. Relationships, not literals.
- The gap table (relationship → gap): optical correction 2pt; parts of one
  control 4pt; closely related controls 8pt; one content group 12pt;
  separate groups in a section 16pt; separate sections 24pt; major region
  boundary 32pt.
- Rules: a component's padding belongs to the component, inter-component
  gaps to the parent; no double padding on nested cards; horizontal
  repeated rows keep stable columns; use start/end (`ps-*`) not left/right
  so RTL mirrors; one-or-two-point optical corrections are exceptions to
  document.

## Radius and concentric surfaces

- Radius from a finite scale (theme `radius` + named app tokens); inner
  radius ≈ `max(0, outer radius − gap)` so nested surfaces stay
  concentric; a radius governs the **entire silhouette** — children,
  selection fills and scrolled content follow or get clipped
  (`overflow-hidden`); `rounded-full` only for intentional circles/pills.
- Segmented control reads as one silhouette: end segments follow the
  container's inner corners, middles square, one divider per boundary.

## Alignment as an invariant system

- A small set of "alignment spines" per surface (shared leading/trailing
  edges, baselines, center lines, fixed lanes for icon/label/value/action).
- Intended-equal edges/gaps differing by **one rendered pixel is a
  defect**; fix the common owner (same class/token/component inset), not
  per-site offsets; account for 2×/3× or fractional scales.
- Numbers align to the end with `tabular-nums`; prose to the start; icons
  centered in fixed slots so labels don't move.

## Density, size, and the text-size rule

- Density tiers: comfortable (onboarding), standard (default), compact
  (toolbars/tables), extra-compact (rare). Change density for a whole
  context, not one control.
- Touch targets ≥ 44×44pt; pointer-side buttons ~20/24/32pt frames.
- **The user's text size is the app's zoom**: text scales (Dynamic Type /
  font scale), spacing/radii/images don't; minimum heights (`min-h-11`),
  never fixed heights around scaled text; literal point values in product
  layout are review findings — exceptions only for physical boundaries
  (hairlines, `0.5pt`, insets, raster sizes). Anything cached from
  resolved layout must include font scale in its invalidation key.

## Elevation, typography, icons

- Elevation explains **stacking**, not importance: popovers/menus/sheets/
  dialogs/toasts may carry progressive shadows; flat cards don't.
  All popup-family surfaces share one themed treatment (`popover` tokens
  + radius + one shadow).
- Platform UI font for interface; monospace only for code, identifiers,
  shortcuts, aligned numeric data; one icon family; icon-only buttons
  always get an accessibility label.

## Layout patterns (stable shell + title bar + responsive ladder)

- Shell taxonomy: single workspace / navigation stack / sidebar workspace
  / master–detail / document workspace / utility window. One stable shell;
  global navigation stays put; work area gets `flex-1` + `min-w-0`.
- **Desktops: hide the system title bar by default** (it reads as an
  unthemed strip): `titleBar: { style: "hidden", height }`; reserve native
  window-control room via `title_bar()` (left on macOS, right on
  Windows/Linux); put real content in the app bar (brand, page title,
  search, primary actions); mark its background `.window_drag(true)` and
  interactive children `.window_drag(false)`.
- Narrowing ladder: preserve the task → documented region minimums →
  collapse secondary chrome → move low-frequency actions to a menu →
  scroll **only** the region that overflows. Never hide an action without
  another path; never scroll the whole window when one region should
  scroll.
