# Reactive effects cannot spawn from bare test runtimes (nsh-core 0.8.1)

**Learned:** 2026-12-13 · **Updated:** —
**Applies to:** nsh-core 0.8.1 (`nsh_core::element::reactive::Runtime`) + UI
effects registered via `effect(...)` whose bodies call the app's
`spawn_detached` (`Owner::detached().run(|| spawn(...))`)
**Confidence:** observed (reproduced by test in the galvanized worktree)
**Sources:** the reproduced panic at
`~/.cargo/registry/.../nsh-core-0.8.1/src/element/ambient.rs:321`
("the core sets the executor") from
`crates/galvanized-nsh/src/sync.rs::restart_tests`
(2026-12-13) · the app-side wiring
`crates/galvanized-nsh/src/lib.rs::spawn_special_republish_effect`

## The fact

A headless test that enters a bare `reactive::Runtime` (plus
`Owner::detached()`) CAN register a UI-style effect and the effect DOES
re-run on tracked signal writes (a `DocHandle` version bump in our case).
But when the effect's body spawns work through the app's
`spawn_detached` (a detached-owner `spawn`), the spawned work panics with
**"the core sets the executor"** at `nsh-core 0.8.1
src/element/ambient.rs:321` — the ambient executor is not set for the
spawned context outside the app's core lifecycle.

## Consequence for tests

UI-boot wiring that persists through effects (e.g. the directory
document's republish + vault re-seal effect in `lib.rs`) cannot be
exercised end-to-end headlessly: the reactive re-firing runs, but the
spawned publish never completes, so such tests cannot distinguish "the
effect fired" from "the publish died". Drive the effect *body*
sequentially instead (delta-publish since the publish pointer, advance
the pointer, re-seal) — as `restart_tests::
contacts_persist_across_restart_after_a_delta_publish_and_reseal` does.
Whether the effect fires in the real app remains observable only from
app logs at runtime.
