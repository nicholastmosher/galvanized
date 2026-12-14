# knowledge/nsh/ — Native Shell (NSH)

The sibling project (`~/git/github.com/longbridge/nsh`) that embeds native UI
in apps: Rust owns the runtime, reactive graph, layout and renderer; QuickJS
runs app code. Galvanized apps are NSH Rust apps, so what NSH's own showcase
apps do — and how — is reference material for `galvanized-nsh`'s UI
(`crates/galvanized-nsh/src/ui/`, cf. fleet waves in `docs/ai/FLEET_WAVES.md`).

**Applies to:** NSH 0.6.0 (workspace `Cargo.toml` `[workspace.package]`,
edition 2024, rust-version 1.97) — pin facts to this when citing. Note:
the **docs tool serves NSH 0.8.0 documentation**; the 2026-12-12 docs notes
below are pinned to 0.8.0 and carry a version-skew caveat (the local tree
is 0.6.0 — verify exact APIs against the tree before porting).

**Canonical links** (repository-relative to the nsh tree):

- `AGENTS.md` — boot file and constraints (scope, compatibility, performance rules).
- `docs/dev/repository-map.md`, `docs/dev/engineering.md`, `docs/dev/api-naming.md` — where things live and how APIs are named.
- `website/docs/rust.md` — Rust-only apps (`AppSource::Rust`, `#[native_module]`).

## Notes index

- [`gallery-rs-theming.md`](gallery-rs-theming.md) — gallery-rs theming: role palette over raw colors, AdaptiveColor pairs, tints/Tone, and the Finish surface system (gradients + adaptive shadows + rim + blur).
- [`gallery-rs-component-patterns.md`](gallery-rs-component-patterns.md) — gallery-rs component patterns: stateless builders with a styled root (`styled_root!`/`content!` macros) vs stateful native-motion controls with the owner-driven prop/event contract.
- [`gallery-rs-motion.md`](gallery-rs-motion.md) — gallery-rs motion and visual candy: shared spring constants, one animated value driving several bound visuals, staggering, press feedback, canvas effects.
- [`gallery-rs-responsive-shell.md`](gallery-rs-responsive-shell.md) — gallery-rs responsive shell: sidebar+pane desktop layout, round-robin card columns, the terminal idiom, and device-input adaptation.
- [`design-guides-visual-language.md`](design-guides-visual-language.md) — NSH 0.8.0 design guides: normative visual language (semantic-only color tokens, spacing grammar, concentric radii, alignment invariants, density tiers, text-size-is-zoom, elevation) + stable shells, hidden desktop title bar, responsive ladder.
- [`design-guides-motion.md`](design-guides-motion.md) — NSH 0.8.0 motion system: UI-thread-native animation, tool-by-what-changes taxonomy, the required motion inventory, motion tokens, named recipes (sliding selection, popup growth, list wave), reduced motion.
- [`styling-tailwind-theme-tokens.md`](styling-tailwind-theme-tokens.md) — NSH 0.8.0 styling/Tailwind: one native style set via Rust methods / style prop / classes; natively applied state styles and web-CSS differences; theme tokens (nsh.json `"theme"`) with light/dark and runtime `setTheme`.
- [`reactivity-and-component-model.md`](reactivity-and-component-model.md) — NSH 0.8.0 reactivity/component model: run-once components + native bindings, traps, resource; unit choice (plain fn vs `#[component]`), three-layer architecture, presentation rules (cursor, selectable, variants).
- [`0-8-1-migration.md`](0-8-1-migration.md) — NSH 0.8.1 platform migration facts: window model v2 (the host never shows — declare windows with `window()`), clipboard `Answer`, the per-runtime reactive graph (test recipe), the unimplemented backend `Tokens` command at 0.8.1 (macOS).

**Source of the notes:** Nick-directed survey (`/harvest`, 2026-12-12) of
`examples/gallery-rs` — the Rust-only gallery app (`theme.json`, `native/src/ui/`,
`native/src/shell.rs`, `native/src/demos/`), written to match the TSX gallery
(`examples/gallery`) design. Everything in these notes was read out of the
primary sources this session.
- [`consumer-motion-shell-0-8-1.md`](consumer-motion-shell-0-8-1.md) — the motion + shell recipes re-derived for an nsh 0.8.1 Rust consumer (prelude-only paths, sliding indicator, entrances, `If`/`View` caveats).
- [`native-alert-dialog-inputs.md`](native-alert-dialog-inputs.md) — nsh-base 0.8.1 native alerts: at most one text field, and Windows/Linux/terminal/GPUI hosts show none — typed-input app dialogs need an app-UI surface.
- [`reactive-effects-in-test-runtimes.md`](reactive-effects-in-test-runtimes.md) — bare test runtimes cannot host UI-effect spawns (nsh-core 0.8.1 ambient-executor panic on detached-owner spawn): drive the effect body sequentially in tests instead.
