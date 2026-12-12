# NSH 0.8.1 migration facts for a Rust desktop app (window model v2, clipboard Answer, reactive runtime)

**Learned:** 2026-12-12 · **Updated:** —
**Applies to:** NSH platform crates 0.5.1 → 0.8.1 (crates.io: 0.8.0 2026-12-02, 0.8.1 2026-12-04, 0.9.0 2026-12-09; docs tool `latest` = 0.8.0), `galvanized-nsh` pinned 0.8.1 as of ticket `003/010` phase 1
**Confidence:** verified
**Sources:** nsh-core-0.8.1 registry sources (`~/.cargo/registry/src/index.crates.io-…/nsh-core-0.8.1/src/desktop/window.rs`, `…/element/ambient.rs`, `…/element/reactive.rs`), nsh-platform-macos-0.8.1/src/app.rs (run_app), the nsh docs tool (`docs/rust`, `docs/windows`), and galvanized-nsh's boot fix verified in the running app (ticket `003/010`, this session).

The 0.5.1 → 0.8.1 bump compiled almost silently but changed **desktop runtime behavior** the headless suite cannot catch. Three verified facts, each with its fix shape:

## 1. Window model v2: the app must declare its windows

- **Symptom:** a bump-era Rust app boots, the `App` root component body runs once, and then nothing: **no window, no error, no panic** — the process lives on (Nick's report + a repro whose debug log ended at the body; zero panics/errors; 100% reproducible).
- **Cause (primary source, nsh-core 0.8.1 `desktop/window.rs`):
  `MainWindowOptions::visible_at_launch`** — *"Whether the host shows when the app starts: **never in the window model v2**, where it is the invisible app host… the app declares its windows with `<Window>`"* (returns `false`; a test pins it). The platform's `run_app` creates its window anyway (`nsh-platform-macos app.rs` ~L1390-1410) and then gates the show on it: `let shown = !held && launch.visible_at_launch();` — never true. In 0.5.1 the host window WAS the app's window; in v2 it is invisible infrastructure.
- **Fix (verified in the running app):** the root declares its window in the tree —
  `app_window().id("main").title(..).default_size(size(..)).content(move || { …views… })`
  imported as `use nsh_core::{element::desktop::window as app_window, prelude::*};` (the docs' TSX example `mount(() => <Window id="main">…)` is the normative shape; a root returning bare views relies on nothing at desktops in v2). Constraints the fix confirmed: `Window::content` takes an **`Fn()` closure** (not an element — content is re-made per opening), so non-`Copy` captures (mpsc senders) must be **cloned at the closure head**; signals are `Copy` handles and just move.
- **Migration note:** `nsh.json`'s `"window"` key (title, size) now configures the *host*, which never shows them — a Rust app carries its window's title/size on the `window()` element. The old `AppOptions { title, size }` in a standalone `main.rs` only style the invisible host.
- Also verified at 0.8.1: NSH **always** sends a `Tokens(…)` command to the backend at boot — even with no `nsh.json` theme — and nsh-platform-macos 0.8.1 does not implement it (`warn_unsupported`: `macos: Tokens(…) is not supported on this platform and is ignored`). **Consequence:** the Tailwind-class CSS-var token machinery is inert on macOS 0.8.1 — a pure-Rust app reading `theme()` in bindings is unaffected (colors resolve in Rust, not via backend tokens); typed styles keep working.

## 2. Clipboard: `set_clipboard` returns `Answer<ClipboardWrite>`

- 0.8.1's `set_clipboard` (nsh-core `element/ambient.rs`) schedules the write itself; the answer says whether the system clipboard took it — **"drop it when that does not matter, the write happens either way."** Discarding is the documented pattern; rustc/clippy only `#[must_use]`-warn at statement form. No await needed; no behavior change.

## 3. The reactive graph is per-runtime (thread-affine), no longer global

- 0.8.1 panics on signal use outside an entered runtime: *"no reactive runtime: signals are used on the engine thread, while components run"* (`element/reactive.rs`).
- Recipe for tokio-side tests that create signals or `DocHandle`s (which bind signals): enter `nsh_core::element::reactive::Runtime` + a detached `Owner` before driving the runtime — the recipe the restart tests already used (`sync.rs` restart tests); the shares E2E test now needs it.

## Version-pinning side notes

- The shares-transport framing bug surfaced during phase-1 gating (encode sends `[len][frame][len][sig]`, the reader consumed one field) was **pre-existing from the module's landing, version-independent**; fixed at root by reading to EOF and decoding the whole envelope — then the shares E2E passed 4/4 over the real relay.
- `nsh-base`'s theme file = shadcn `cssVars` (`{"cssVars": {"theme": {…}, "light": {…}, "dark": {…}}}`) at `nsh.json`'s `"theme"`; custom tokens land as `theme().color("name")` (and class names like `bg-up`).
