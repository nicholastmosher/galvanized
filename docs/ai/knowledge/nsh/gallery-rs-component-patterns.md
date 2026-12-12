# Gallery component patterns: builders with a styled root, and owner-driven motion controls

**Learned:** 2026-12-12 · **Updated:** —
**Applies to:** NSH 0.6.0 (`examples/gallery-rs`)
**Confidence:** verified
**Sources:** `nsh/examples/gallery-rs/native/src/ui/parts.rs`, `.../ui/controls.rs`, `.../ui/animated.rs`, `.../ui/mod.rs` (module doc)

The gallery's reusable components split into two families, declared in
`ui/mod.rs`'s doc comment (L6–12): **stateful, native-motion components**
("made as primitives are": `toggle().value(on).on_change(..)`) and
**stateless builders** (`Card::new().title(..).child(..)`, styled at their
root). Every demo is assembled from these — no demo writes layout styling
for the shared vocabulary.

## 1. Builder family (stateless, GPUI-fluent)

Structs with private fields + a stored `root: View`; constructor with
new-content (no mandatory args), fluent `.title(..)`/`.icon(..)` setters
returning `Self`; content via `.child(..)/.children(..)`; render in
`IntoElement::into_element` (parts.rs L23–33, L294–464).

Two macros remove the boilerplate per type (parts.rs L23–56):

- `styled_root!(Card, Section, Row, ..)` — impls `Styled` by delegating to
  `self.root` and `FluentBuilder`. The *caller* styles placement: a card in
  a row takes `.flex_1()`, widths, margins at its call site — the builder
  owns only its internals. `Card::new().title("x")` still lays out like any
  other element because of this.
- `content!(..)` — `.child()` (pushes `AnyElement`) and `.children()`
  (extends iterables) for every builder.

Details worth copying:

- **`Label` = `Reactive<SharedString>`** (parts.rs L13): every text setter
  takes `impl IntoReactive<..>` — a `&'static str`, a signal, or a closure,
  statically wrapped. Static props render with zero bindings; reactive ones
  (`Reactive::Bound`) drive the element. This extends to variants: `Button`
  stores `variant: Reactive<ButtonVariant>` and derives a single memoized
  `ButtonLook` in `into_element`, splitting `Reactive::Static` (set styles
  once) from `Reactive::Bound` (bind via `.style_when(look.map(|l| l.finish
  == Some(f)), |v| v.finish(f))`) so a variant that changes never rebuilds
  (L984–1014).
- **`ButtonLook`**: a small match from `(variant, color)` to
  `(bg, fg, Option<Finish>, rim: bool)` — the whole button's chrome as
  data, so a custom `color` fill cleanly disables the gradient finish.
- **`apply_root`** (L1142–1146): when the builder's root must be a
  *component* (Button wraps `press()`), `std::mem::take` the root's
  `Styled`
  refinement onto the component — the caller's `.flex_1()` styles survive
  the wrap.
- **`PageHeader`** (L98–230) and **`IconTile`** (L233–290) follow the same
  shape. IconTile renders an *empty* view in the terminal idiom —
  decorative chrome degrades silently.
- Function-builders for the tiny ones: `caption(label, note)`,
  `legend(color, label, value)`, `code(...)`, `header(screen)`.

## 2. The shared vocabulary these build (parts.rs)

- `Card` — `Finish::Card` surface (rounded 16, `BorderCurve::Continuous`,
  1px BORDER rim), optional header row (IconTile + 17pt semibold title +
  MUTED 13pt subtitle + `right` slot), content wrapped in an `Inset` well
  unless `.flush()`.
- `Section` — titled card of controls; `Inset` — the sunk well inside
  (`Finish::Inset`, shadow recipe as token).
- `Row` — min-h 48 flex row; every row but the first gets a hairline
  (`border_t_1` + `colors::LINE`); optional `on_press` adds
  `.active(|s| s.bg(colors::RAISED))` feedback (L844–878).
- `Button` — 44pt tall, `radius::CONTROL`, variants `Primary`
  (light-inverted main action) / `Secondary` (raised w/ rim) / `Accent`
  (citrus) / `Ghost` (rim only), each mapping to a Finish; `disabled` dims
  via the Press component's 0.4 opacity; icon filtered out in terminal.
- `RoundButton` — 44pt circle, icon at 0.42×size, label = accessibility
  label; `.scale(0.92)` press candy.
- `Badge` / `Stat` / `Figure` / `Meter` / `IconTile` — see
  [`gallery-rs-theming.md`](gallery-rs-theming.md) for the tone/tint story.
- Text helpers: `caption` (baseline-aligned MUTED 14pt + FAINT 13pt
  tabular note), `legend` (9pt rounded swatch + label), uppercase group
  headers (11pt SEMIBOLD FAINT, letter-spacing 0.6).

## 3. Component family (stateful, native motion)

Built exactly like NSH primitives — `#[derive(Props)]` struct with
`#[prop(default)]` fields, `#[component]` fn taking `(props,
cx: Scope<Event>)`, an `Event` enum emitted via `cx.emit`:

- **`Press`** (animated.rs L74–111): the pressable wrapper — scale 0.97
  default on press-down, spring back on release, 0.4 opacity when
  disabled, `role`/`label`/`checked`/`hit_slop` accessibility props,
  optional `long_press`. Its content is plain children.
- **`Toggle`** (controls.rs L36–126): owner sets `value`, component emits
  `Change(bool)` ("the owner sets value" in the event doc). Knob position
  is one `animated_value` 0..1; track color bound via
  `interpolate_colors`; translate bound via `interpolate`; springs only
  fire when the value actually changed (a `stored()` set + effect).
- **`Segmented`** (controls.rs L184–276): options `Prop<Vec<Segment>>`
  (`Segment { label, count }`), selected index in → `Change(u32)` out;
  measured width via `.on_layout(|b| width.set(b.size.width.0))`; the
  indicator is an absolutely-positioned `Finish::Pill` whose
  `bind_translate_x` springs to `index * segment_width`; first placement
  jumps (no animation), later moves spring.
- **`Sheet`** (`ui/sheet.rs`), **`Icon`** (canvas glyphs, `ui/icons.rs`) —
  same contract.

The contract everywhere: **props in = truth, events out = intent**; the
component never stores state across frames beyond its animated values; the
owner owns the value. This is the reusable-component pattern to copy for
Galvanized's controls.

## 4. Registry of screens (app level)

`demos/mod.rs` L44–93: a `static GROUPS: &[Group]` of `Demo { name,
detail, icon, content: fn() -> AnyElement }` — a static, address-
comparable registry (`ptr::eq`) that the shell, sidebar and index all
consume; per-platform filtering via `shown(demo)`. Sidebar selection is a
`global::<Selected>()` holding `&'static Demo`; restoring "the demo open
when it last ran" is a `Storage::get_item("lastDemo")` on boot (see
[`gallery-rs-responsive-shell.md`](gallery-rs-responsive-shell.md)).

## Applying to Galvanized

- `galvanized-nsh`'s ui builders should adopt the `styled_root!` +
  `content!` macro pair before the count of builders grows — retrofitting
  `IntoElement` builders is pure boilerplate churn otherwise.
- Make every string/color/variant prop `impl IntoReactive<..>` from day
  one; the Reactive::Static vs Bound split in `button_surface` is the
  template for keeping "value changes" cheap.
- Copy the owner-driven prop/event contract (`value:` Prop + `Change(T)`
  event + springs only on actual change) for our switches, segmeneters and
  the status pills.
