# NSH 0.8.0 reactivity and component model: run-once components + native bindings; the app's three-layer architecture and unit choice

**Learned:** 2026-12-12 · **Updated:** 2026-12-13 (closure capture facts from the galvanized-nsh address-book work, below)
**Applies to:** NSH docs 0.8.0 (topics `docs/reactivity`, `docs/jsx-and-components`; coding guides § Theme and styling, § Choose the right unit, § Layout patterns); capture facts verified against nsh-core **0.8.1** sources
**Confidence:** verified
**Sources:** NSH docs tool, topics `docs/reactivity`, `docs/jsx-and-components`, `docs/coding-guides` § "Theme and styling" and § "Choose the right unit" (NSH 0.8.0); nsh-core 0.8.1 `src/element/reactive.rs`

## The run model (what to internalize before writing UI)

- **A component runs exactly once** when created; there is no re-render.
  What changes afterwards are **bindings** — closures/getters that read
  signals, of which only the changed prop/child/style-property updates.
  The reactive graph itself is native (Solid's model, implemented in
  Rust), so scheduling, tracking and cleanup never touch JS.
- Runs-again table: bindings (signal read changes) · `computed` (same) ·
  `effect` (same; runs after the current pass's elements exist) ·
  `when`/`<If>` (condition flips) · `each`/`<Each>` rows never re-run their
  function after creation — item/index are **signals** per kept row.
- TSX tracking heuristics: an expression that **calls a function or reads
  a property** is a binding; a plain variable/`{label}` is set once; event
  handlers are static. Reading props into a local (`const { t } = props`)
  reads once — the compiler warns and offers `split(props, ["label"])`
  for take-own/pass-rest.
- Traps (docs' "Common mistakes"): read-once in the body; TSX in-place
  mutation (`list().push()` notifies nobody — write new arrays, or use
  Rust `update` which mutates in place and notifies); deriving state with
  an `effect` (use `computed` — no stale window, no second pass); effects
  created outside a component **leak forever** (no owner); async reads
  tracked only synchronously (read signals before the `await`).
- `resource(source, fetcher)` = the async pattern: states
  unresolved/pending/**ready/refreshing (value kept)**/errored, `refetch()`
  for retry/pull-to-refresh, `mutate()` for optimistic updates, auto-abort
  on source change and on owner death; `undefined` source loads nothing.
- `batch()` groups writes (event handlers are NOT auto-batched);
  `untracked`/`get_untracked()` to read without subscribing; context via
  provided **signals** (provide the value once, read it in bindings);
  `ErrorBoundary` / `catch_error` scopes a failure to a subtree with
  fallback + reset.

## Unit choice (coding guides)

- **Default: a plain function** for value-like UI (`fn EmptyState(props) ->
  impl IntoElement`); a **`#[component]`** only when the piece owns
  persistent state or a lifecycle (signals, effects, timers, key bindings),
  created in the body once. TSX mirror: component that creates signals vs
  plain function.
- "Do not turn every visual fragment into a component — boundaries have
  lifecycle and coordination costs."
- Four kinds not to force into one template: semantic elements (`Button`,
  `Switch`); compound behavior roots (`Dialog`, `Popover`, `Menu`,
  `ContextMenu`, `Sheet`, `NavStack` — each owns different
  focus/selection/keyboard/dismissal contracts and is not interchangeable);
  stateful systems (`Input`, `List`, `TextView`); infrastructure
  (overlays/placement, virtualization, scrolling, safe areas, keyboard,
  animation). Choose the seam from behavior, not output size.
- Architecture: **three layers — primitives + styles, `nsh/base`
  (unstyled behavior), the app's own components (all the presentation)**;
  reusable behavior without product styling sinks to `nsh/base` or a
  shared crate. This is exactly the gallery's `ui/` + demos split
  ([components note](gallery-rs-component-patterns.md)).
- Control-flow preference: `when`/`<If>` over ternaries-in-closures (a
  closure choice rebuilds its branch every read); `each`/`<Each>` keyed
  rows (keys default to item identity; `key="index"` for streamed text
  that changes in place); `List`/`virtual_list` for long/infinite data.
- Text only renders inside a `Text`/`text()` element; TSX tags must be
  PascalCase or the build errors.

## Presentation rules worth adopting verbatim (coding guides)

- No hard-coded product colors/radii/spacing/geometry in app code — theme
  roles and scales; arbitrary point values and raw colors are review
  findings (physical-boundary exceptions only).
- Leave `cursor` unset on controls (platforms supply arrow/I-beam/hand);
  `cursor-pointer` only on link-behavior content; make text selectable
  only where people copy it, never screen-wide (I-beam over labels reads
  as editable).
- Keep variants few and meaningful (variant-per-callsite is drift); badge
  and alert colors stay semantic and scarce; popup ownership lives in
  explicit `open`/`onOpenChange` state so triggers can render their open
  appearance.
- Precedence: element style → state styles (later wins) → disabled over
  all; state layers replace only the fields they set.

## Closure-capture facts (nsh-core 0.8.1, verified in source)

- [`Signal<T>` is `Copy`](nsh-core-0.8.1 `src/element/reactive.rs:499-509`):
  `Clone` is `*self`, so every closure may capture the same handle without
  a shadow-clone; the `let x = x;` idiom seen across app code is stylistic
  (clippy flags it as a redundant redefinition on Copy types).
- `when(cond, builder)`'s two closures are both **`Fn`** (re-runs allowed,
  exactly once-callable builders are not): a `when` builder built *inside*
  another `Fn` region may not move a non-`Copy` captured value (`String`,
  data structs) out of the enclosing closure — E0507. The fix that keeps
  re-runs sound: clone the value per outer call (`let val_call =
  val.clone();` immediately before the inner `when`) so each invocation
  moves its own copy.
- Receipts: nsh-core 0.8.1 `src/element/reactive.rs` (`impl<T> Copy for
  Signal<T>`); the E0507 pair reproduced and fixed in galvanized-nsh's
  contact-page work (`crates/galvanized-nsh/src/ui/mod.rs`, 2026-12-13).
