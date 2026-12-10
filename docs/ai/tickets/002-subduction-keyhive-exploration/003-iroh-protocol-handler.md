# 003 — Iroh `ProtocolHandler` for Subduction: implementation investigation

**Status:** DONE — both compat probes and the handler implementation
LANDED (2026-11-10; re-pinned post-pull the same day) with all 8 decisions
ruled by Nick. The handler is exercised end-to-end by 005–007's runtime
smokes.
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

Nick ruled on Q1–Q3, Q5–Q8 on 2026-11-10 (recorded in `DECISIONS.md`). Q4 and
Q7 were asked-for-detail; the detail is below. Rulings confirmed so far:

1. **Crate layout — REPURPOSE `galvanized-sync`.** ✅ It becomes the
   Subduction/Keyhive integration crate.
2. **Dependency source — crates.io + `[patch]`.** ✅ Depend on
   `subduction_*`/`keyhive_*` from crates.io; `[patch.crates-io] iroh =
   { git = nicholastmosher/iroh, branch = galvanized }` (subject to Probe A).
3. **ALPN — reuse `b"subduction/0"`.** ✅ Upstream Subduction interop is in.
4. **Gating — permissive connect, document-level privacy.** ✅ Nick
   (2026-11-10): "Consider all decisions/rulings before we started on the
   Subduction path to be less-than-absolute. We can follow the basic
   patterns set by Subduction/Keyhive, they're the experts. In that spirit,
   the permissive connect is now fine, it's at the document level that we'll
   now be exercising privacy."

   **Meta-ruling:** prior arc `001` rulings (deny-by-default, no ungated
   path, public-as-granted-exception) are softened from "absolute" to
   guidance we may revise to match Subduction/Keyhive's expert design.
   Subduction's two-gate model — permissive connect (onboarding) +
   document-level `StoragePolicy` (fetch/put requiring Relay/Edit) — is
   adopted as Galvanized's own. Privacy lives at the document gate.

   First deliverable: permissive connect + a deny-all `StoragePolicy` (refuse
   all fetch/put until `SubductionKeyhive` is installed). See "Q4 in detail"
   below for the mechanism. Rationale is "following Subduction's patterns,"
   not "holding arc 001's line."
5. **Signer — `MemorySigner` placeholder, easy to replace.** ✅ Must be
   behind a trait seam so a vault-backed signer drops in later.
6. **Storage — `MemoryStorage`, easy to replace.** ✅ Same trait-seam
   discipline.
7. **Runtime — option (b).** ✅ Nick (2026-11-10): "Let's go with B."
   Bypass `subduction_tokio`; `galvanized-sync` uses `SubductionBuilder`
   directly with a ~3-line custom `Spawner` capturing the `P2p` actor's tokio
   handle. See "Q7 in detail" below.
8. **Scope — transport-only.** ✅ Keyhive policy + Onomancy are follow-ons.

### Q4 in detail — auth gating in the first deliverable

**The tension.** Arc `001` RATIFIED "deny-by-default, no ungated path, public
is a granted exception." Subduction has **two** enforcement points, which is the
same shape arc `001` specified ("two enforcement points, one truth"):

- `ConnectionPolicy::authorize_connect(peer_id)` — **permissive by design**.
  Any valid ed25519 key may connect. This is *not* a violation: it's how
  onboarding works (a fresh peer learns about new agents over a connection,
  via contact-card exchange). The privacy gate is on **data**, not on
  TCP-level connection.
- `StoragePolicy::authorize_fetch(peer, doc_id)` / `authorize_put(...)` —
  the **data gate**. This is where deny-by-default lives. Requires
  `Access::Relay`/`Access::Edit` respectively.

**There is no "no policy" option.** `SubductionBuilder` requires
`.storage(store, Arc::new(policy))` — it needs a policy object. So the
question is: *which policy object do we install in the first deliverable?*

**The recommended path — a deny-all `StoragePolicy` + permissive
`ConnectionPolicy`.** Concretely, a tiny policy struct in `galvanized-sync`:

- `authorize_connect` → `Ok(())` (permissive — matches Subduction's design).
- `authorize_fetch` → `Err(InsufficientAccess)` always.
- `authorize_put` → `Err(InsufficientAccess)` always.
- `filter_authorized_fetch` → empty `Vec` always.

**What this gives us:**
- Handshakes complete; connections establish; the authenticated transport is
  provably working (the thing this ticket is building).
- **Zero data syncs.** No fetch, no put, no document bytes flow in either
  direction. Nothing leaks,- A clean seam: the policy is behind `Arc::new(policy)` in the builder. Swapping
  the deny-all for `subduction_keyhive::SubductionKeyhive` (once the Keyhive
  instance + identity land in a follow-on ticket) is a one-line change at
  build time — no rearchitect, no handler change.
- The honest UI state is visible: "sync refused: authorization not configured" —
  never a silent open sync, never a silent close.

**Why not a permissive-all policy** (allow all connect + all fetch + all put):
that would let the first deliverable actually sync data, which is a tempting
demo but (a) violates the RATIFIED deny-by-default stance, (b) creates an
"it works but is insecure" state we'd have to explain, and (c) risks shipping
a milestone where the gate exists but is off. Deny-all-storage proves the
transport *and* keeps the gate closed — you get to test the handshake and
connection lifecycle without any data exposure.

**Why not block the handler on a real `SubductionKeyhive` policy from day
one:** that requires the `Keyhive` instance + identity + signer seam to be
real first, which is ticket 001's follow-on work. The handler would wait on
the whole auth stack. The deny-all path lets the transport land independently
and the auth stack land on top, through the same seam.

**Net:** the first deliverable is deny-by-default *in effect* — the engine is
wired, the gate exists, it refuses everything until a real policy replaces it.
That is the stance arc `001` RATIFIED, achieved through Subduction's existing
seam rather than a new one.

### Q7 in detail — runtime / spawner composition

**How Galvanized runs tokio today.** `crates/app-galvanized/src/bin/main.rs`
is:

```rust
#[tokio::main]
async fn main() {
    application().run(move |cx| { gzed::init(cx); });
}
```

So a **multi-thread tokio runtime is the outermost driver**, and GPUI's event
loop runs *inside* it. `tokio::runtime::Handle::current()` — grabbed by
`plugin-p2p/src/actor/mod.rs:51` (`Actor::spawn`) and `plugin-p2p/src/v1.rs:30`
(`init`) — is the `#[tokio::main]` handle. There is one tokio runtime; GPUI's
foreground thread is one thread inside it. This is why `samod` (with
`features = ["tokio"]`) and `sqlx` (with `runtime-tokio`) already work.

**How Subduction wants to run.** `subduction_core` is sans-IO (no runtime).
`subduction_tokio` is the tokio façade. From
`subduction/subduction_tokio/src/core.rs:165`, `build()` does:

```rust
let (node, _handler, listener, manager) = SubductionBuilder::new()
    .storage(storage, Arc::new(policy))
    .signer(signer)
    .spawner(ManagedSpawn(tasks.clone()))   // ← subduction_tokio's own Spawner
    .timer(Timer)
    .build::<Sendable, _>();
tasks.spawn("core listener", listener);
tasks.spawn("core manager", manager);
```

So `subduction_tokio` has its **own task-management abstraction** (`Tasks` /
`ManagedSpawn` / `CancellationToken`), not raw `tokio::spawn`. Galvanized's
`P2p` actor has its **own** (`async_shutdown::ShutdownManager` + a tokio
`JoinSet`). These two abstractions need to be bridged or one adopted.

**The composition (no new runtime, no conflict).** Everything I/O and sync
lives on the one tokio runtime that already exists:

1. At init (`gzed::init` → the repurposed `galvanized-sync::init`), build
   the `Subduction` engine once. Spawn its `listener` + `manager` on tokio.
   This is the same pattern `subduction_tokio::build` uses, just spawned via
   Galvanized's tokio handle.
2. Register the `ProtocolHandler` on `P2p` for `b"subduction/0"`.
3. `ProtocolHandler::accept(connection)` is *called from* the `P2p` actor's
   tokio task (`actor/mod.rs:308` `handle_connection` is spawned on the
   actor's `JoinSet`). Inside `accept`, the per-connection
   `subduction_iroh::tasks::listener_task` / `sender_task` get
   `tokio::spawn`ed on the same runtime. No GPUI executor is involved here.
4. When sync state changes and the UI must react, re-enter GPUI **foreground**
   via `entity.update(cx, …)` or a channel tokio → foreground. **Never hold
   `&mut App` across an `.await`** (CONVENTIONS). The handler/subduction
   tasks never touch `cx` directly; they hand results to a foreground task.

**The one seam to decide: `Spawner`/shutdown bridging.** Three options:
- (a) **Use `subduction_tokio`'s `Tasks`/`ManagedSpawn`** and wire its
  `CancellationToken` to the `P2p` actor's `ShutdownManager`. Most faithful
  to subduction's intended runtime shape; adds `subduction_tokio` as a dep.
- (b) **Bypass `subduction_tokio`** and use `SubductionBuilder` directly with
  a thin custom `Spawner` that spawns on the `P2p` actor's tokio handle + a
  `CancellationToken` tied to its `ShutdownManager`. Fewer deps; we own the
  glue; matches the existing `IrohSamod` which doesn't use a subduction
  runtime abstraction.
- (c) **Use `subduction_tokio`'s higher-level `SubductionClient`/`Node`**
  (`node.rs`) which hides the `Tasks` plumbing behind a client API. Highest
  level; least control.

**Recommendation when asked: (b).** It mirrors `IrohSamod` (which owns its
  own task spawning and doesn't pull a samod runtime crate), keeps
  `galvanized-sync`'s deps minimal (`subduction_core` + `subduction_iroh`,
  not `subduction_tokio`), and keeps shutdown under the `P2p` actor's
  existing `ShutdownManager`. The `Spawner` impl is ~5 lines over
  `tokio::spawn` with the actor's handle.

**The thing to verify (Investigation 7) — VERIFIED.** I read
`subduction_tokio/src/tasks.rs`: `Tasks::new` captures
`tokio::runtime::Handle::current()` into `Inner.runtime` (`:37`) and
`spawn` uses `self.0.runtime.spawn(future)` (`:97`) — a **stored handle**,
not raw `tokio::spawn`. So the faithful pattern for (b) is the same:
`galvanized-sync`'s custom `Spawner` captures the `P2p` actor's
`tokio_handle` (which `Actor::spawn` already grabs at `actor/mod.rs:51`) and
spawns on it, mirroring `subduction_tokio::Tasks` without duplicating its
`TaskTracker`/`CancellationToken`/registry machinery (the `P2p` actor's
`ShutdownManager` + `JoinSet` already provide that). The custom spawner is
~3 lines: `struct GalvanizedSpawn(Handle); fn spawn(..) { self.0.spawn(fut) }`.
Since the actor's handle *is* the `#[tokio::main]` default handle, this is
trivially correct, and capturing it explicitly is the robust form.

**GPUI discipline note.** Subduction tasks must NOT be spawned via
`cx.spawn` (GPUI foreground thread) — they belong on tokio. `cx.spawn` is for
foreground work that touches entities; `cx.background_spawn` / the tokio
runtime is for I/O. The handler is called from tokio, spawns subduction tasks
on tokio, and only the *result* of sync ("new data arrived", "peer connected")
crosses to GPUI foreground via a channel + `entity.update`. This is the
existing `cx.willow()`/`cx.vaults()` pattern (CONVENTIONS / KNOWN_TRAPS).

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
7. **Read `subduction_tokio`'s `TokioSpawn`** to confirm it's a trivial
   `Spawner` impl over `tokio::spawn` and that it accepts an existing
   `tokio::runtime::Handle` (the `P2p` actor has one). — **DONE (verified
   in this ticket §"Q7 in detail"):** `Tasks::new` captures
   `Handle::current()` and spawns via the stored handle; the faithful
   Galvanized pattern is a ~3-line `Spawner` capturing the actor's handle.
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

## Probe results (EXECUTED 2026-11-10)

### Probe A — iroh fork compatibility: PASS

Ran `cargo build -p galvanized-sync` with `subduction_iroh` +
`subduction_core` added as deps and a `[patch.crates-io] iroh = { git =
"https://github.com/nicholastmosher/iroh", branch = "galvanized" }`
section in `galvanized/Cargo.toml`.

- **First build left two iroh versions** in the lock: registry `iroh
  1.3.0` (pulled by `iroh-ping` + `subduction_iroh`) and fork `iroh
  1.5.0` (used by `plugin-p2p` and the galvanized plugins). The
  `[patch]` did not unify them on its own because a stale lock pin
  (from `iroh-ping`) held `1.3.0` in place.
- **Fix:** `cargo update -p iroh@1.3.0` forced the registry entry to
  re-resolve through the patch. After that, only one iroh version
  remains: **fork `1.5.0`**. `subduction_iroh 0.13.0` and `plugin-p2p`
  now share the same `iroh::endpoint::Connection` type, so the handler
  CAN pass a `Connection` from `plugin-p2p`'s dispatch into
  `subduction_iroh::IrohTransport::new`.
- **Note:** the fork has advanced from `1.0.2` (the version the lock
  showed at the start of the session) to `1.5.0`. No API drift blocked
  the build. The `[patch]` approach (decision Q2) works.
- Build succeeded with only warnings (dead arc-`001` stubs in
  `galvanized-sync` — `NotConfiguredAuthenticator`, `DenyAllValidator`,
  `Hub`, etc.). Those stubs are expected to be replaced by the
  Subduction integration.

### Probe B — automerge 0.11 blast radius: PASS (with bumps)

The simplest fix was **bump samod, not rip it out**. samod stays as a
dependency; it will be removed plugin-by-plugin as subduction replaces
each plugin's sync.

Findings:
- `subduction_core` / `subduction_iroh` do **not** depend on `automerge`
  at all (verified in the lock). They are automerge-agnostic at the
  transport layer. So galvanized is free to follow samod to whatever
  automerge version samod needs, with no subduction conflict.
- **samod 0.14+ jumped to `automerge ^0.12`** (verified via crates.io
  deps API: 0.14, 0.15, 0.16 all require `automerge ^0.12.0`). **samod
  0.13 is the last samod on `automerge ^0.11.0`** — and automerge 0.11
  is what the whole Ink & Switch stack uses (subduction, keyhive, onomancy).
  So `samod 0.13` + `automerge 0.11` is the alignment point.
- **Applied bumps:** `automerge 0.8 → 0.11`, `samod 0.9 → 0.13`,
  `autosurgeon 0.11 → 0.13`. With these, the automerge graph unifies
  on **0.11** (one version, no split). `plugin-automerge`,
  `plugin-chat`, `plugin-contacts`, `plugin-form`, `plugin-p2p` all
  compile.
- **One small fix:** `plugin-contacts/src/protocol.rs` uses
  `tokio::task::block_in_place`, which needs the `rt-multi-thread`
  tokio feature. Added `rt-multi-thread` to the `tokio` workspace dep
  (it was `features = ["rt"]`). This is also needed for the
  subduction handler runtime (Q7 — the `P2p` actor's
  `Handle::current()` is the `#[tokio::main]` multi-thread runtime).
  This may have been a pre-existing latents; flagging it since it's not
  strictly caused by the version bumps.
- `samod 0.13` keeps the **old `Dialer` trait** shape (`connect →
  Result<Transport, Box<dyn Error>>`, no `type Error` / `DialError`).
  The `IrohDialer` impl in `plugin-p2p/src/iroh_repo.rs` needed no
  change for 0.13 (a fix I tried for 0.16 was reverted). If samod is
  later bumped past 0.13, that impl will need `type Error` + `DialError`.
- **Full `cargo build --workspace` succeeds** (only warnings). `cargo
  fmt -p plugin-p2p` ran clean.

### Net dependency state after the probes

`galvanized/Cargo.toml` now has:
- `automerge = "0.11"`, `autosurgeon = "0.13.0"`, `samod = "0.13.0"`.
- `iroh` git fork unchanged (already there); new `[patch.crates-io] iroh`
  redirect so transitive crates.io `iroh` deps (subduction_iroh) land on
  the fork.
- New workspace deps: `subduction_core`, `subduction_iroh`,
  `subduction_crypto`, `sedimentree_core`, `future_form`,
  `keyhive_core`, `keyhive_crypto` (all crates.io).
- `tokio` gained `rt-multi-thread`.
- `galvanized-sync/Cargo.toml` gained the subduction stack + `iroh` +
  `tokio` deps (Probe A wiring; still has `willow25` and `automerge`
  from the arc-`001` stubs — those get cleaned up when the stubs are
  replaced by the Subduction integration).

### What this unblocks

Both probes pass. The dependency graph is unified on `iroh` fork
`1.5.0` and `automerge 0.11`, with `subduction_iroh` compiling
against the fork and `samod 0.13` coexisting on `automerge 0.11`.
Ticket 003's implementation (the `ProtocolHandler` + `Subduction`
wiring in `galvanized-sync`) can now proceed with no dependency
blockers. The `cargo update -p iroh@1.3.0` step and the version
bumps are already landed in the tree.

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
