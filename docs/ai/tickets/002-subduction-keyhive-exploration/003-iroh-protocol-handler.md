# 003 — Iroh `ProtocolHandler` for Subduction: implementation investigation

**Status:** DRAFT — decisions blocked on Nick; investigations runnable by an agent.
**Depends on:** 001 (the adopt decision is now made — Nick ruled "use the stack");
this ticket turns that ruling into the first concrete build step.

> Nick's ruling (this thread): starting from this jj revision, Galvanized will
> use Automerge / Autosurgeon / Subduction / Keyhive / Onomancy. First
> implementation step: an Iroh `ProtocolHandler` that drives the Subduction
> sync protocol over the existing `plugin-p2p` `Endpoint`. Use
> `subduction_iroh` as inspiration; build on top of it cleanly if possible,
> otherwise build on the same building blocks as a new implementation.

## Why

The `ProtocolHandler` is the seam where Subduction meets Galvanized's
networking. It has to exist before any sync, auth, or naming work can land,
because Galvanized's `P2p` actor owns a single Iroh `Endpoint` and dispatches
incoming connections by ALPN to registered `ProtocolHandler`s. Subduction
must arrive as one such handler, or it doesn't run on Galvanized's network at
all.

This ticket is the investigation + decision list for that step. It does **not**
contain the implementation; it defines what to build, what to decide first, and
what to probe before writing code.

## The forced integration shape (grounded in the real code)

Three facts, read from the local trees, determine the shape:

### Fact 1: Galvanized's `P2p` actor owns `endpoint.accept()` — Subduction cannot.

`crates/plugin-p2p/src/actor/mod.rs:220` runs `self.endpoint.accept()` in its
tokio `select!` loop, reads the ALPN (`actor/mod.rs:308` `handle_connection`),
and dispatches to a registered `ProtocolHandler` via
`handler.on_accepting(accepting)` → `handler.accept(connection)`. This is
Galvanized's own ALPN dispatch; it does **not** use `iroh::protocol::Router`.

`subduction_iroh::server::accept_one` calls `endpoint.accept().await` itself
(`subduction_iroh/src/server.rs`). Two consumers of `endpoint.accept()` on one
`Endpoint` is impossible. **So `accept_one` cannot be used on Galvanized's
shared `Endpoint`.** This is the deciding fact.

### Fact 2: `subduction_iroh`'s building blocks are public and reusable.

From `subduction_iroh/src/{lib,transport,handshake,tasks,client}.rs`:

- `IrohHandshake::new(SendStream, RecvStream)` — `pub const fn`. Wraps a
  QUIC bi-stream pair as `subduction_core::handshake::Handshake<Sendable>`.
- `IrohTransport::new(PeerId, Connection) -> (Self, Receiver<Vec<u8>>)` —
  `pub`. Implements `subduction_core::transport::Transport<Sendable>`.
- `tasks::listener_task(IrohTransport, RecvStream)` and
  `tasks::sender_task(SendStream, Receiver<Vec<u8>>)` — both `pub async fn`.
  `read_framed`/`write_framed` are `pub(crate)` (length-prefixed framing,
  50 MiB cap).
- `client::connect(&Endpoint, addr, &Signer, Audience)` and
  `client::iroh_peer_id(&Connection)` — `pub`.
- `ALPN = b"subduction/0"` — `pub const`.

So everything needed to run the post-`Connection` accept path is public. The
only thing `subduction_iroh` does **not** expose is a
`from_connection(conn: Connection) -> ...` entry point that skips
`endpoint.accept()`. That's the gap a Galvanized handler fills.

### Fact 3: `IrohSamod` is the in-house `ProtocolHandler` template.

`crates/plugin-p2p/src/iroh_repo.rs:106` already implements
`ProtocolHandler` for a sync engine. Its `accept` body is the exact shape we
need:

```rust
async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
    let (send, recv) = connection.accept_bi().await?;
    // build transport, run engine acceptor, await handshake_complete
}
```

`IrohSamod` uses samod's `make_acceptor`/`Transport`/`Codec`. A Subduction
handler replaces those with `IrohHandshake` +
`subduction_core::handshake::respond` + `IrohTransport` + `tasks::*`.

### Fact 4: the `Subduction` engine is builder-constructed.

`subduction_core/src/lib.rs` + `subduction.rs`: `SubductionBuilder::new()`
requires `.signer(s)`, `.storage(store, Arc::new(policy))`, `.spawner(spawner)`,
then `.build()` returns `(subduction, handler, listener, manager)`. The
`subduction: Arc<Subduction<...>>` has `add_connection(Authenticated<Conn>)` and
`full_sync_with_peer(&peer_id, ...)`. `listener` and `manager` are background
tasks to spawn. The `handler: Arc<Hdl>` is a `Handler` impl that processes
inbound protocol messages (e.g. `KeyhiveProtocol`, or a custom one).

## Build-vs-reuse verdict

**Build on `subduction_iroh`'s public building blocks as a new, thin
`ProtocolHandler` impl in Galvanized.** Not a wrapper around
`accept_one`/`connect` (impossible on the shared endpoint), and not a from-
scratch reimplementation of the transport/handshake (the framing, stream
adapter, and task shape are reusable as-is).

Concretely, a `GalvanizedSubductionHandler` would:

1. Own an `Arc<Subduction<...>>` (built once at init via `SubductionBuilder`).
2. `impl ProtocolHandler`:
   - `on_accepting(accepting)` → delegate to the default (yield the
     `Connection`).
   - `accept(connection)` →
     `connection.accept_bi()` → `IrohHandshake::new(send, recv)` →
     `subduction_core::handshake::respond(IrohHandshake, |hs, peer_id| { …
     IrohTransport::new(peer_id, connection.clone()); listener_task +
     sender_task }, &signer, &nonce_cache, our_peer_id, discovery_audience,
     now, max_drift)` → `subduction.add_connection(authenticated)`.
   - `shutdown()` → stop the `Subduction` background tasks.
3. The listener/sender tasks spawned inside `accept` run on the tokio runtime
   the `P2p` actor already holds (`actor/mod.rs:51`
   `tokio::runtime::Handle::current()`).

This is ~the body of `subduction_iroh::server::accept_one` from
`accept_bi()` onward, re-entrant through the `ProtocolHandler` trait, reusing
`IrohHandshake`/`IrohTransport`/`tasks::*` verbatim. The dial side reuses
`client::connect` unchanged (it already uses `endpoint.connect(addr, ALPN)`,
which is what the dispatch model expects).

The one piece we likely **cannot** reuse as-is is the closure that builds
`IrohTransport` + tasks inside `handshake::respond` — but that closure body is
trivial and is shown verbatim in `server.rs`/`client.rs`, so re-expressing it
in the handler is not a reimplementation, it's wiring.

## Dependency-source and version-compat: the hard part

`galvanized/Cargo.toml`:

- `iroh = { git = "https://github.com/nicholastmosher/iroh", branch = "galvanized" }`
- `automerge = "0.8"`, `autosurgeon = "0.11"`, `samod = "0.9"`
- `willow25 = "0.5"` (still present — the Willow substrate this decision
  supersedes; see ticket 001)

`galvanized/Cargo.lock`:

- The iroh fork resolves to **version `1.0.2`** (git source, `#074a627`).
  There is also a registry `iroh 1.0.2` entry — a pre-existing dual-iroh
  situation in the graph (likely via `iroh-ping`).
- `automerge 0.8.0`.

`subduction/Cargo.toml` (workspace):

- `iroh = "1.0"` (resolves to **1.1.0** in subduction's lock).
- `automerge = "0.11"`, `keyhive_core = "0.7"` (subduction_keyhive) — but
  keyhive_core latest on crates.io is **0.10.0** (three releases in the prior
  week).
- `subduction_iroh = "0.13.0"`, `subduction_core = "0.21.0"` (both published
  to crates.io; confirmed via the crates.io API).

### The two compat probes that gate everything

These must be run **before** writing the handler, because the answer changes
the dependency strategy.

**Probe A — iroh fork compatibility.** Can `subduction_iroh` + `subduction_core`
compile against Nick's iroh fork (1.0.2) instead of crates.io iroh 1.1.0?
- Mechanism: add a `[patch.crates-io]` section to `galvanized/Cargo.toml`
  redirecting `iroh` to the git fork, add `subduction_iroh`/`subduction_core`
  as deps, and run `cargo build -p <new-crate>`. The fork is 1.0.2;
  subduction_iroh asks `iroh = "1.0"` (semver-allows 1.1.0). The 1.0.2→1.1.0
  gap is small but the API surface `subduction_iroh` touches
  (`Endpoint`, `EndpointAddr`, `Connection`, `SendStream`, `RecvStream`,
  `endpoint::presets::N0`, `VarInt`) must be unchanged.
- Outcomes:
  - **Compiles clean** → depend on `subduction_iroh`/`subduction_core` from
    crates.io with a `[patch]` for iroh. Cheapest path.
  - **Compiles after bumping the fork to 1.1.0** → bump the fork, then as
    above. Still cheap; depends on Nick's fork being easy to advance.
  - **API drift blocks it** → vendor or fork `subduction_iroh` into the
    galvanized workspace as a path dep and adjust its iroh dep to the fork.
    More maintenance; matches Nick's established fork pattern.

**Probe B — automerge 0.8 → 0.11 upgrade blast radius.** `subduction` and
`keyhive` need `automerge 0.11`; Galvanized is on `0.8` with `autosurgeon 0.11`.
- Mechanism: check whether `autosurgeon 0.11` supports `automerge 0.11` (read
  autosurgeon's Cargo.toml automerge dep range), then try bumping
  `galvanized/Cargo.toml` `automerge = "0.11"` and `cargo build` the crates
  that use it: `plugin-chat`, `plugin-automerge`, `plugin-contacts`,
  `plugin-form`, `plugin-timeline`.
- Outcomes:
  - **autosurgeon 0.11 already pairs with automerge 0.11** → bump is a
    one-liner; fix any breaking API calls in the plugins.
  - **autosurgeon needs a bump too** → cascade; check the latest autosurgeon
    and its automerge range.
  - **plugin-chat etc. break on 0.11 API changes** → scope a follow-up
    ticket for the port. The handler can still be built against subduction
    without the plugins compiling if the dep is feature-gated, but a
    half-broken tree is bad — prefer to land the bump first.

> These two probes are the *investigation* part of this ticket. They're
> runnable by an agent with `cargo build` and read access to the lock files.
> They do not change Galvanized's behavior; they only determine which
> dependency-source path the handler takes.

## Decisions for Nick

Shape- or mechanism-shaped; Nick's call before implementation.

1. **Crate layout.** Where does the `ProtocolHandler` + Subduction wiring live?
   Options:
   - (a) Repurpose the existing `galvanized-sync` crate (arc `001`'s from-
     scratch engine crate) as the Subduction/Keyhive integration crate. The
     arc `001` "build from scratch" ruling is superseded by this decision, so
     the crate's purpose changes.
   - (b) New crate `galvanized-subduction` (or `plugin-subduction`).
   - (c) Inside `plugin-p2p` alongside `IrohSamod`.
   Recommendation when asked: (a) — repurpose `galvanized-sync`. It already
   exists as a workspace member, is named for exactly this layer, and avoids
   a dead crate. The from-scratch engine body never landed, so there's no
   sunk code to remove.
2. **Dependency source.** crates.io + `[patch]` for iroh (if Probe A passes),
   vs. vendor/fork `subduction_iroh` as a path dep. Tied to Probe A's outcome.
3. **ALPN.** Reuse `subduction_iroh::ALPN = b"subduction/0"` (interop with
   upstream Subduction peers and Ink & Switch sync servers) or a
   Galvanized-specific ALPN like `b"galvanized/subduction/0"` (isolation).
   This partially re-opens arc `001`'s "no automerge-repo/JS interop"
   stance — adopting the stack implies at least Subduction-ecosystem interop
   is back on the table. Decision: do we want to interop with the public
   Subduction sync servers / other Subduction peers, or stay isolated?
4. **Auth gating in the first deliverable.** Subduction runs without a
   `ConnectionPolicy`/`StoragePolicy` (or with a permissive one). The
   privacy-primary stance (arc `001`, RATIFIED) says deny-by-default. Do we:
   - (a) Land the handler with **no keyhive gating** first (honest: "sync is
     ungated in this milestone"), and add `SubductionKeyhive` policy in the
     next ticket. Gets a working transport fast; flags the gap loudly.
   - (b) Block the handler on wiring `SubductionKeyhive` + a `Keyhive`
     instance + identity, so the first deliverable is already deny-by-default.
     Slower; matches the stance; requires the signer/identity seam (Q5) to be
     real from day one.
   Recommendation when asked: (a), with an explicit visible "authorization
     not configured" refusal state in the UI — never a silent open sync. The
     `ConnectionPolicy::authorize_connect` is permissive by design (onboarding),
     but `StoragePolicy` should refuse all fetch/put until keyhive is wired,
     so the first deliverable syncs *nothing* without a policy, which is
     deny-by-default in effect.
5. **Signer / identity seam.** The `SubductionBuilder` requires a `Signer`
   (ed25519). In Galvanized this key must come from the Vault
   (password-encrypted, capsec-gated) — it is a Profile/identity key, not
   the Iroh node key. For the first deliverable:
   - (a) `MemorySigner` with a generated key (in-memory, non-persistent) —
     honest placeholder, replaced by a vault-backed signer in a follow-up.
   - (b) Vault-backed signer from day one (requires the vault → Subduction
     key release path, which touches `cx.vaults()` capability flow).
   This is security-shaped. Per `AGENTS.md`, a placeholder must be marked as
   such, never presented as real mechanism. Recommendation: (a) with a clear
   `// PLACEHOLDER: vault-backed signer pending` and a ticket.
6. **Storage.** `MemoryStorage` (non-persistent, matches Galvanized's current
   in-memory Willow store) vs. `subduction_redb_storage` (persistent, new
   native dep). For the first deliverable, `MemoryStorage` matches the
   existing "everything is in-memory" state (KNOWN_TRAPS: Willow `_store_path`
   unused). Decision: memory now, redb in a follow-up? (Mechanism-shaped;
   likely (a).)
7. **Spawner / runtime.** `subduction_tokio::TokioSpawn` on the tokio runtime
   the `P2p` actor already holds. Confirm this composes with GPUI's
   foreground/background discipline (CONVENTIONS): the handler + subduction
   tasks run on tokio (background); results surface to GPUI foreground via
   `entity.update(cx, …)`. No new runtime. Likely (a) confirm-and-go, but
   flagging because it's the first place Galvanized's executor model meets
   Subduction's.
8. **Keyhive / Onomancy scope for this ticket.** Confirm: this ticket is
   **only** the Subduction transport/handler. Keyhive policy (ticket 001)
   and Onomancy naming (ticket 002) are follow-on tickets that consume this
   handler. The handler must be built so a `ConnectionPolicy`/`StoragePolicy`
   can be slotted in later without rearchitecting (the `SubductionBuilder`
   already takes `Arc::new(policy)`, so this is free).

## Investigations to run (agent-runnable, no decisions needed)

1. **Probe A: iroh fork build.** As described above. Report which of the
   three outcomes landed, with the exact compiler errors if any.
2. **Probe B: automerge 0.11 blast radius.** As described. Report which
   plugins break and the autosurgeon compat.
3. **Read `subduction_core`'s `SubductionBuilder` + `handshake::respond`
   signature precisely** (`subduction_core/src/subduction/builder.rs` and
   `src/handshake.rs`). The `respond` generic parameter list (signer,
   nonce_cache, audience, now, max_drift) and the closure shape must be
   exact before writing the handler. The `server::accept_one` call is the
   reference.
4. **Read `subduction_tokio`'s `TokioSpawn`** to confirm it's a trivial
   `Spawner` impl over `tokio::spawn` and that it accepts an existing
   `tokio::runtime::Handle` (the `P2p` actor has one).
5. **Check `subduction_iroh`'s tests** (`subduction_iroh/tests/`) for the
   intended end-to-end wiring — the tests show the cleanest usage of
   `connect` + `accept_one` + `Subduction::add_connection` and are the
   template for the handler's internal wiring.
6. **Confirm the `ProtocolHandler` trait shape in Nick's iroh fork.** The
   fork is 1.0.2-based; `iroh_repo.rs` shows `accept(&self, Connection) ->
   Result<(), AcceptError>` + `shutdown(&self)` + `on_accepting` via
   `DynProtocolHandler`. Confirm the fork hasn't added/removed methods vs.
   upstream 1.0.2. (Reads from the fork repo, which is not local — may need
   a `cargo doc` of the `iroh` crate or a grep of the vendored source once
   Probe A pulls it.)
7. **Map the existing `IrohSamod` lifecycle onto the handler.** How is
   `IrohSamod` constructed today, where is it registered, and is it actually
   wired into `gzed::init`? (`iroh_repo.rs` has its `init` commented out.)
   This tells us whether we're replacing a live handler or adding the first
   real one.

## Proposed minimal first deliverable (sketch — not yet to implement)

Scope: a `ProtocolHandler` that accepts Subduction connections on the chosen
ALPN, runs the Subduction handshake, and registers authenticated connections
with a `Subduction` engine backed by `MemoryStorage` + a permissive/no
storage policy + `MemorySigner`. No keyhive gating, no Onomancy. Deny-by-
default is achieved by having `StoragePolicy` refuse all fetch/put until a
real policy is installed.

Acceptance criteria:

- New (or repurposed) crate builds against the iroh fork + subduction crates.
- `ProtocolHandler` registered on `P2p` for the chosen ALPN; incoming
  connections complete the Subduction handshake and are added to a
  `Subduction` engine.
- Dial side: a peer reachable via `client::connect` (or a Galvanized wrapper)
  establishes an authenticated connection.
- Two-process smoke test: two `P2p` endpoints, one dials the other, handshake
  completes, `add_connection` succeeds on both sides. No data sync yet (no
  documents published) — just the authenticated transport.
- No `unwrap`/`expect`/`let _ =` on fallible calls; handshake failures emit
  visible errors, never silent closes.
- The signer is `MemorySigner` and is marked `// PLACEHOLDER: vault-backed
  signer pending` — not presented as the real mechanism.
- `cargo fmt`; `cargo test` for the new crate. No clippy unless Nick asks
  (RATIFIED 2026-07-30).

## Out of scope for this ticket

- Keyhive identity, membership, access levels, E2EE (ticket 001 follow-on).
- Onomancy naming / petnames / doc anchors (ticket 002 follow-on).
- Vault-backed signer (decision Q5; follow-up).
- Persistent storage / redb (decision Q6; follow-up).
- The Willow → Sedimentree data-model migration (ticket 001; this handler is
  transport-only, data-model comes after).
- Migrating `plugin-chat`/`plugin-automerge` off samod onto Subduction
  (follow-up; tied to Probe B's automerge bump).

## Verification

None yet. This is a planning ticket. The two probes (A, B) are the first
things to run; their results get recorded back here, and the chosen path
feeds the implementation ticket that follows.

## Records

- On Nick's rulings on Q1–Q8: record in `DECISIONS.md` at the true tail,
  cross-link from here.
- On Probe A/B results: append a "Probe results" section here with the real
  `cargo build` outcomes (EXECUTED, not RELAYED).
- Update `STATE.md`: the pending-decision block becomes "decision made;
  implementation in flight" once Nick rules on this ticket's questions.
- Supersede arc `001`'s "build `galvanized-sync` from scratch" ruling
  explicitly in `DECISIONS.md` with a pointer to this ticket and Nick's
  "use the stack" ruling from this thread.
