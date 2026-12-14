# Host-implemented seams across the Ink & Switch stack

**Learned:** 2026-12-13 · **Updated:** —
**Applies to:** subduction at rev `9715a47` (matches the workspace pin
`9715a472`), keyhive at rev `4c1fb34` (2026-12-10 checkout; the workspace
pins `keyhive_core` 0.12.3), onomancy at rev `e29ca5d` (2026-09-02 checkout)
**Confidence:** mixed — the galvanized-wired subsets are **observed** (the
types and traits are pinned in galvanized's own tree and were re-grepped
2026-12-13); upstream-internal details marked **RELAYED** below come from a
read-only survey of the pinned checkouts and carry their cited module paths.
**Sources:** galvanized receipts: `crates/galvanized-nsh/src/keyhive.rs:9-24`
(parameter table), `:52-61` (`Hive` alias), `:63-71` (`HivePolicy`);
`crates/galvanized-nsh/src/sync.rs:106` (`NshSpawn`), `:118` (`NshTimeout`),
`:265` (`NshEffects`), `:337` (`NshHandler`), `:564` (`SubductionHandler`),
`:729` (`SyncHandle`) · RELAYED surveys: ticket
`002-subduction-keyhive-exploration/014` (Verification section) ·
`docs/ai/tickets/002-subduction-keyhive-exploration/014-hexagonal-architecture-p2p.md`.

## subduction — the host fills an effects bundle

- **`subduction_core::Config` is a five-port bundle** over
  `{Storage, Policy, Signer, Timeout, Spawn}` — galvanized's own composition
  alias is the receipt:
  `type NshEffects = Config<NshStore, HivePolicy, MemorySigner, NshTimeout, NshSpawn>`
  (`galvanized-nsh/src/sync.rs:265`). Two of the five slots are Galvanized
  adapter types (`NshSpawn` impls `Spawn<Sendable>` at `:106`;
  `NshTimeout` impls `Timeout<Sendable>` at `:118`), the rest map onto
  upstream/policy types.
- **Policies are host-supplied objects** — `StoragePolicy`
  (`authorize_fetch`/`authorize_put`) and `ConnectionPolicy`
  (`authorize_connect`); galvanized installs the upstream
  `subduction_keyhive::policy::SubductionKeyhive` via `HivePolicy`
  (`keyhive.rs:63-71`). RELAYED (survey): the trait sources live at
  `subduction_core/src/policy/{storage,connection}.rs`.
- **Host runtime is swappable** — galvanized ruled a custom `Spawner`
  capturing the app's tokio handle (DECISIONS 2026-11-10, option B), so
  `subduction_tokio` stays out of the dep tree.
- RELAYED (survey, rev `9715a47`): construction is
  `SubductionBuilder::new().signer(..).storage(store, policy).spawner(..).build()`
  returning `(subduction, handler, listener, manager)`; the core is
  transport-agnostic over one `Transport` trait
  (`subduction_core/src/transport.rs`) with `subduction_iroh` as one
  implementation (ALPN `subduction/0`); everything is generic over
  `FutureForm` (`Sendable`/`Local`).

## keyhive — adapters are constructor parameters of `Keyhive`

- **`Keyhive` is generic over 8 parameters** and `Keyhive::generate(signer,
  ciphertext_store, event_listener, keyline, csprng)` takes the adapters as
  arguments — galvanized pins all eight in the documented table
  (`keyhive.rs:9-24`) and the `Hive` alias (`:52-61`):
  `Sendable`, `MemorySigner`, `ChangeId`, `Vec<u8>`,
  `MemoryCiphertextStore`, `NoListener`, `OsRng`, `MemoryKeyline`.
- The seam families a host swaps: signer (`AsyncSigner`), ciphertext store,
  keyline store, membership event listener, RNG, `FutureForm`. RELAYED
  (survey, rev `4c1fb34`): `keyhive_core` is IO-free (tokio is a
  dev-dependency only) and holds **no transport** — sync/gossip is
  subduction's job; the listener seam is the egress host apps use for
  external event flows.

## onomancy — sans-IO layers with a thin resolution port

- RELAYED (survey, rev `e29ca5d`): layered
  `onomancy_core` (name grammar, digests, signed units) → `onomancy_protocol`
  (resolve, verdicts); the resolution port a host implements is
  **`Namestore::reference(path) -> Option<DocAnchor>`**
  (`onomancy_protocol/src/resolve/namestore.rs`), with petname pinning in
  the automerge adapter (`PetnameStore`). Observed: galvanized wraps the
  stack in `crates/galvanized-nsh/src/onomancy.rs`.

## Why this matters

These are, in hexagonal-architecture terms, the *outbound ports* the
substrate itself already defines: a galvanized domain that hangs its own
ports on these seams (signer, storage, policies, spawner, namestore) never
needs to import iroh/subduction/keyhive concrete types into app code. The
full mapping is ticket 002/014.
