# Motion and shell on nsh 0.8.1 (Rust consumer): APIs, caveats, working recipe

**Learned:** 2026-12-12 · **Applies to:** nsh 0.8.1 (galvanized-nsh consumer)
**Confidence:** verified against the published 0.8.1 sources and a green
`cargo check/clippy` of the app
**Sources:** `~/.cargo/registry/src/*/nsh-core-0.8.1/src/element/{animated,ambient,builder,reactive}.rs`,
`docs/ai/knowledge/nsh/gallery-rs-motion.md`, `gallery-rs-responsive-shell.md`

The gallery-rs examples track NSH main; a consumer pinned to 0.8.1 has the
same recipes but re-derived paths. What this session verified on 0.8.1:

- All the motion primitives live in **`nsh_core::prelude::*`** — `Spring`,
  `Easing`, `animated_value`, `motion`, `reduce_motion`, `is_desktop`,
  `signal`, `computed`, `stored`, `effect`. Do not import from
  `nsh_core::animation` (there is no re-exports module there) or
  `nsh_core::` bare (those resolves fail).
- The sliding-selection recipe ports verbatim: `signal(0.0)` width +
  `.on_layout` to measure the track, `computed` segment, `animated_value`
  + `stored(false)` + `effect` (first place `set`s, later moves
  `spring`), an `absolute` indicator with `.bind_translate_x(&x)` and
  `PointerEvents::None`. No new APIs are needed between main and 0.8.1.
- Entrances without `Motion`: `animated_value(0.0)` +
  `.bind_opacity(&value)` (+ `.bind_translate_y` for a rise), then
  `timing(1.0, 220.0, Easing::EaseOut)` — or `set(1.0)` when
  `reduce_motion()`. Press scale as a state style
  (`.active(|s| s.scale(0.97))`) is enough for buttons; press-down/up
  springs only serve drags.
- Caveats: `when(...).otherwise(...)` is an `If`, **not** a `View` —
  return `view().child(...)` or `.into_element()` it. A shared `View`
  captured by two closures must be cloned per closure (`View` is not
  `Copy`). Scroll panes: give the scroll child `min_w(0)` / `min_h(0)`
  so a fixed sidebar's sibling can shrink.
- Shell threshold from the gallery is `window().width >= px(700)` on
  desktop OSes, `px(900)` otherwise, via `is_desktop()`; reading
  `window()` subscribes so the shell re-makes on crossing.

- Two runtime traps found when this shipped (both verified in the running app's absence of tab content): a shell wrapper view with no flex grew to content height, collapsing the flex-1 scroll region inside it to 0 — every wrapper between the root and a flex-1 scroll needs `.flex_1()`; and `when(desktop(), …)` freezes the branch at the first build (the 0×0 first frame), so the shell never re-lays out — pass the function item itself (`when(desktop, …)`), which `IntoReactive` accepts for fn pointers on 0.8.1 (element/reactive.rs L1301).
