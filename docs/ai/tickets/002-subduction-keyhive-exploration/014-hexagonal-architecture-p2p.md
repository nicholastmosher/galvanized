# 014 — Hexagonal architecture for Galvanized's p2p core (research + recommendation)

**Status:** IN_PROGRESS (design ruled 2026-12-13 — the four answers below,
verbatim; implementation runs in this ticket, contacts-first. Nick,
same chat: "Making the ticket was not the full work, it was just the
scoping part"; "We will not close this ticket until the work for it is
implemented")
**Depends on:** 002/003 (iroh `ProtocolHandler` — landed; the transport seam this
research frames); pairs with 002/013 (libp2p experiment — this research
describes the port shape that experiment would build against)
**Blocks:** — (none; the work is scoped and implemented in this ticket)

## Why

Nick's research brief (2026-12-13): hexagonal architecture typically splits an
app into a pure **domain** plus **inbound** (driving) and **outbound** (driven)
adapters joined over port trait seams — an HTTP server is the typical inbound
adapter, a database or service client the typical outbound adapter. **Question:
could a peer-to-peer app be programmed the same way — a center of domain-pure
objects and logic, connected via port trait seams to the "information
repositories" (sync network, storage, identity, naming)?**

This ticket is the ordered deliverable: distill the primary source (the
[How To Code It guide, *Master hexagonal architecture in Rust*][guide]),
map it onto a p2p app, ground it in the current tree, and recommend.
Findings only — nothing here changes code, and nothing here is a ruling until
Nick ratifies it (then it moves to `DECISIONS.md`).

[guide]: https://www.howtocodeit.com/guides/master-hexagonal-architecture-in-rust

**Security- / privacy-adjacent (flagged per AGENTS.md).** The hexagon's
adapter edges are exactly where untrusted-input handling, wire decoding, and
capability/authorization gates live. Any follow-on implementation that moves
peer-input handling or policy across a seam is security-adjacent and waits
for Nick before it is implemented. This analysis keeps that boundary explicit
(§"Design" point 5).

**One discovery that reframes the question.** `galvanized-domain` already
exists in the tree as Nick's own hexagonal sketch:
`crates/galvanized-domain/src/contacts.rs:13` declares a domain trait
`ContactRepo` ("Data store for Contacts") implemented by `AutomergeContactRepo`
(`:19-23`) and held by `State { contact_repo: Arc<dyn ContactRepo> }` (`:3-5`).
So the question is not "could we introduce ports/adapters?" — Nick already
started — but "does the pattern extend across the whole p2p stack, and what
has to change in the shape?"

## Current state (anchors — re-derive before leaning on)

Derived 2026-12-13 in this worktree (`worktrees/research-hexarch`, rev
`qmmyoqru`); every line number re-grepped here, not lifted from `ARCHITECTURE.md`
(which predates this tree region).

- `crates/galvanized-domain/src/lib.rs:1` — `pub mod contacts;` only; the
  domain crate is a seed. The sketch's types are placeholder-empty (`Contact
  {}`, `ContactId {}`) and adapter bodies are `todo!()`.
- `crates/galvanized-nsh/src/sync.rs` — **3,227 lines** holding the de-facto
  whole hexagon inside the *UI wrapper crate*:
  - upstream adapter seams filled with Galvanized types: `NshSpawn` (`:106`,
    `impl Spawn<Sendable> for NshSpawn`), `NshTimeout` (`:118`, `impl
    Timeout<Sendable>`), and composition visible at the type level —
    `type NshEffects = Config<NshStore, HivePolicy, MemorySigner, NshTimeout,
    NshSpawn>` (`:265`). Upstream `subduction_core::Config` is a five-port
    effects bundle (storage / policy / signer / timer / spawner); Galvanized
    already supplies custom adapter types for several of its slots.
  - wire-codec seam: `NshWireMessage` (`:172-177`) with `Encode` (`:191-205`)
    / `Decode` (`:207-238`) over the sync + keyhive wire enums.
  - inbound protocol adapters: `NshHandler` (`impl Handler<Sendable, NshConn>`
    `:337-371`; `RemoteHeadsNotifier` `:373-377`) and `SubductionHandler`
    (`impl ProtocolHandler for SubductionHandler` — the iroh `accept` path —
    `:564-671`).
  - outbound face + composition root: `SyncHandle` (`:729-754`) — `create`
    (`:775`), `dial` (`:1000`), `publish_document` (`:1059`),
    `fetch_document_with_retry` (`:1396`), `materialize_local` (`:1238`),
    `connect_from_card` (`:1446`), `exchange_cards` (`:1585`).
  - authorization edge: `authorize_render` (`:1383`), `render_filter`
    (`:1731`), unit tested (`:1876` `render_filter_gates_by_power`).
- `crates/galvanized-nsh/src/keyhive.rs` — the type-level port/adapter
  documentation for the identity stack: parameter table `:9-24` pinning
  keyhive's 8 generic parameters (`MemorySigner`, `MemoryCiphertextStore`,
  `NoListener`, `OsRng`, `MemoryKeyline`, …); `pub type Hive` `:52-61`; the
  policy seam `pub type HivePolicy = subduction_keyhive::policy::SubductionKeyhive<…>`
  `:66-71`.
- Outbound adapters already extracted as pure crates:
  `crates/galvanized-store/src/fs_keyhive_storage.rs` (+ `paths.rs`),
  `crates/galvanized-vault/src/{crypto.rs,vault.rs}`; naming wrapper
  `crates/galvanized-nsh/src/onomancy.rs`.
- Predecessor seam layering (GPUI era): `crates/plugin-subduction/src/{protocol,policy,runtime,sync}.rs`.
- Rulings this research stands on:
  - `docs/ai/memory/STATE.md:137` — "**Framework separation (ruled)**:
    components built as pure Rust crates with thin NSH wrappers".
  - `docs/ai/memory/DECISIONS.md:117-122` — signer/storage "easy to replace
    … behind a trait seam" (2026-11-10); `:123-130` the runtime/spawner
    ruling (custom `Spawner` over the actor's tokio handle); `:160-176` the
    adopt-stack ruling superseding arc `001`'s from-scratch Willow sync.
- A repo-wide markdown grep for `hexagon(al)?|ports and adapters` (2026-12-13)
  finds **no prior ruling or design discussion** of this topic in `docs/`;
  the only hit is an unrelated dev-log musing about hexagonal *tiles* in a
  game UI.

## Findings — the guide distilled (source)

Source read 2026-12-13: [guide] (Parts I–IV; the page self-labels **v1.1.7**;
"Part V: Advanced hexagonal architecture in Rust" is announced but **not yet
published** — retry/caching/resilience recipes are absent and marked "coming
next"). The guide's framing: "any application that receives external input or
makes requests to the outside world can benefit" — the p2p question is
therefore in scope, but the concrete answers below are mine.

The pattern in the guide's terms:

- **Ports are domain traits; adapters call or implement them.** A *driven*
  ("outbound") port such as `AuthorRepository` is a trait **owned by the
  domain**; a SQLite adapter implements it. A *driving* ("inbound") port such
  as `AuthorService` is the interface the domain **provides**; the HTTP
  handler calls it. Dependencies point inward only; concrete types meet only
  in the composition root.
- **`Service` is the heart:** a plain struct `Service<R, M, N>` generic over
  its port dependencies, implementing the driving trait, coordinating the
  business logic (persist → metrics → notify). Handlers receive
  `AppState<AS: AuthorService>` — injected abstraction, `Arc`-shared.
- **Async in traits, spelled deliberately** (the guide does not use
  `#[async_trait]`; bare `async fn` in a trait lacks the `Send` future bound
  a web runtime needs):
  `fn create_author(&self, req: &CreateAuthorRequest) -> impl Future<Output =
  Result<Author, CreateAuthorError>> + Send`, with the trait bound
  `Clone + Send + Sync + 'static` (a walk-through of the full bound
  choreography is one of the guide's lessons).
- **Domain models:** newtype-validated constructors (`AuthorName::new` may
  fail); separate create-vs-saved types (`CreateAuthorRequest` vs `Author`);
  **no `serde` derives on validated domain models** (serde on domain types is
  only acceptable where *any* value of the fields is valid — otherwise
  adapters gain a constructor-free path to invalid models). Inbound adapters
  convert raw wire data into domain requests through explicit
  `try_into_domain()` steps.
- **Error types:** each port returns an **exhaustive** domain error enum with
  a catch-all `Unknown` variant wrapping `anyhow::Error` (exhaustive — not
  `non_exhaustive` — because the app owns every call site; new variants
  *should* break callers until handled). Adapters own third-party error
  mapping (transaction start/commit, unique-violation → `Duplicate`). The
  transport layer maps domain errors to *public* errors and never leaks
  domain error text onto the wire. Don't panic on unexpected errors (panics
  poison held mutexes; surprise teammates).
- **`main` is the composition root and little else:** it constructs adapters,
  injects them into `Service`s, and starts its own wrapper types (a
  hand-written `HttpServer` that hides axum entirely — `main` never learns
  axum). The less in `main`, the smaller the untestable dead zone.
- **Domain boundaries:** (1) a domain is a tangible arm of the business;
  (2) entities that must change **atomically** belong in one domain, and
  cross-domain operations are *never* atomic (leaking transactions into
  business logic to fake cross-domain atomicity means the boundaries are
  wrong). **Start with a single, large domain** and split when observed
  friction says so — premature fragmentation is the named failure mode.
- **When it is the wrong tool** (the guide's own honesty section): thin-CRUD
  apps with little business logic ("don't need ports and adapters");
  high-frequency/embedded paths where per-call translation costs matter;
  **solo developers who fit the codebase in their head and don't expect to
  swap dependencies** — abstraction makes that case *more* fragile, not less.
  The sweet spots: real business logic, multiple swappable adapters, growth
  ambitions. Adoption is cultural as well as technical; the guide begs teams
  to *document the convention*.
- The guide's example structure splits code into `domain` / `inbound` /
  `outbound`; the crate/module granularity is explicitly a taste decision.

**What the source does not cover** (this research fills the gap): network
peers as a driving side; event/stream-shaped ports; unsolicited inbound
traffic; partition-tolerant stores. Part V's unpublished recipes (retries,
caching) are relevant to galvanized's fetch-retry (`sync.rs:1396`) and
redial-cadence flows when they appear.

## Design — the same hexagon, with a p2p shape

**Direct answer: yes.** A p2p app keeps a domain-pure core connected through
port traits to its repositories, with these adjustments to the web shape.
INFERRED throughout — informed by the surveys below, not stated by the guide.

Upstream is already structurally hexagonal (RELAYED from read-only surveys of
`keyhive`, `subduction`, `onomancy` — corroboration status in Verification):

- `keyhive_core` is IO-free (tokio only as a dev-dependency) and takes its
  adapters as **constructor arguments**: `Keyhive::generate(signer,
  ciphertext_store, event_listener, keyline, csprng)` over trait seams
  `AsyncSigner`, `CiphertextStore`, `Keyline`, `MembershipListener`,
  `FutureForm`, `CryptoRng`. Transport is explicitly *not* in keyhive.
- `subduction_core` is transport-agnostic: its `Transport` trait is the
  adapter (`subduction_iroh` is one implementation, ALPN `subduction/0`), and
  hosts fill an `Effects` bundle — `Signer`, `Storage` +
  `StoragePolicy`/`ConnectionPolicy`, `Spawn`, `Timeout` — exactly what
  `NshEffects` pins at `sync.rs:265`.
- `onomancy` layers sans-IO (`onomancy_core` → protocol) with `Namestore`
  (`reference(path) -> Option<DocAnchor>`) as its resolution port.

So the structural answer: hang Galvanized's domain on the *same kind* of
seams the substrate exposes, instead of letting the concrete types flow into
app code. Galvanized has, in effect, already lived inside the pattern's
strongest argument — the 2026-11-01 from-scratch sync plan superseded on
2026-11-10 by the adopt-stack ruling was a plan-level full substrate swap at
the center of the app, and the "easy to replace, behind a trait seam"
signer/storage rulings are ports in spirit. The upstream stack simply names
what galvanized already practices.

**The five p2p adjustments:**

1. **A p2p app has two driving faces.** The guide's inbound adapter is an
   HTTP server; here the local user drives through `galvanized-nsh` screens,
   and *remote peers drive through protocol frames* — the `accept` path of
   `SubductionHandler` (`sync.rs:564`) is an inbound adapter keyed by ALPN
   instead of URL. Both faces decode raw input, validate/authorize at the
   edge (the `try_into_domain()` step's moral equivalent), and call the same
   domain core.
2. **The outbound adapters are the "information repositories":** document
   store (automerge + `galvanized-store`), contact/directory, identity
   (signer + keyhive stores, vault), naming (onomancy), and *transport
   itself* (iroh today; the 002/013 libp2p candidate). A
   `DocumentStore`/`ContactRepo`-family of ports — the shape Nick's sketch
   points at — is the natural seam family.
3. **Ports need two shapes, not one.** Call-shaped ports (create doc, grant,
   dial, publish) map cleanly onto the guide's repository methods.
   Event/stream-shaped ports don't exist in the guide at all: remote heads
   arriving unsolicited (`RemoteHeadsNotifier`, `sync.rs:373`), keyhive
   membership events, push subscriptions. The core either consumes streams
   through ports as they arrive, or — a further INFERRED variant — inverts
   into an event-driven core that takes inputs and emits effects; both fit
   the guides' dependency rule.
4. **Transport choice changes the adapter's shape** (RELAYED — surveyed
   against the *local* rust-libp2p checkout, pinned at `b8c3b282`,
   2022-09-05, i.e. well before the 0.5×-era crate reorganization; the
   structural shape below is expected to hold across versions, but specific
   type names must be re-verified against whatever libp2p 002/013 adopts): iroh's model is an *async, per-ALPN
   accept-handler* — a port can mirror it with async methods. libp2p's
   `Swarm` is *poll-driven* (a `Stream`), composed from `NetworkBehaviour`s
   whose methods are synchronous state mutations usable on loop turns: its
   adapter needs a command-queue + event-drain split; `PeerId`/`Multiaddr`/
   per-behaviour event enums are exactly the leak surface a port must wrap;
   handles held across loop turns (`ResponseChannel`) are a foot-gun.
   002/013's experiment is therefore precisely a test of this port's
   feasibility.
5. **The trust/authorization edge is the security boundary.** In web hexarch
   the edge validates HTTP input; here the edge is a *peer*: wire frames are
   untrusted input, and the capability gates (`HivePolicy`, upstream
   `authorize_fetch`/`authorize_put`, the write-side `render_filter` of
   002/006, write-side enforcement) are policy objects. The pattern maps
   cleanly: the domain declares the authorization seams; concrete policies
   (e.g. upstream `SubductionKeyhive`) remain adapters. Nick's meta-ruling
   (2026-11-10: permissive connect, privacy exercised at the document gate)
   and identity-≠-endpoint both sit at these edges and are unaffected by the
   wording.

**Boundaries:** apply the guide's start-large rule — keep ONE large domain.
Candidate core for galvanized: documents, contacts/directory, identity/vault
and naming interactions — everything that is *galvanized's* business logic.
Sync mechanics (Subduction's protocol itself) and UI plumbing stay outside.
Ports are added when an actual second adapter (or the guide's equivalent
trigger) appears, never speculatively — "no business logic, no ports" is the
guard against the opposite failure mode.

**Honest costs (the guide's wrong-tool caveats, weighed):** "solo dev with
the codebase in head and no dependency swaps" would rule hexarch out — but
galvanized demonstrates the opposite profile: it *already planned* one full
substrate swap, iroh↔libp2p is a live possibility (002/013), and a
vault-backed signer is queued behind the existing seam ruling. The real,
unavoidable costs: more code per feature, and translation at every seam —
which must never sit on sync hot paths (commit/blob plumbing stays in the
sync adapter; domain ports carry app-meaningful types, not per-block types).

**Recommendation (INFERRED, awaiting Nick):** adopt the guide's vocabulary
and dependency direction as the *framing of the layering galvanized already
has*: `domain` = `galvanized-domain` (ports + validated models); outbound
adapters = `galvanized-store`, `galvanized-vault`, the sync/transport stack
(`plugin-subduction`-era modules → `galvanized-nsh/src/sync.rs`, later their
own crates), naming wrapper; inbound adapters = nsh UI + the peer-protocol
accept path. **No big-bang extraction** — grow `contacts.rs` and pull seams
out of `sync.rs` opportunistically (the already-unit-tested enforcement logic
`authorize_render`/`render_filter` is the readiest candidate), and record the
vocabulary in the pending `ARCHITECTURE.md` refresh. Do not abstract tokio
(the guide's "grand-scale dependency" advice; the 2026-11-10 runtime ruling
— custom `Spawner` over the actor's tokio handle — already threads this
needle).

Mapping table (web shape → galvanized p2p):

| Guide's element | Galvanized's p2p equivalent | In-tree evidence |
|---|---|---|
| inbound adapter: axum routes | nsh screens (local user) | `crates/galvanized-nsh/src/ui/` |
| — (no web precedent; the p2p novelty) | remote peers' frames as a second driving face | `sync.rs:564` (`SubductionHandler` accept path) |
| driving port (`AuthorService` trait) | app-facing service seam | not yet present — the sketch's `State` holds a repo directly (`contacts.rs:3-5`) |
| outbound ports (repositories, metrics, notifier) | document store · contacts/directory · namestore · transport · signer | `ContactRepo` `contacts.rs:13`; `galvanized-store`, `galvanized-vault`, onomancy wrapper, `keyhive.rs:52-71` |
| adapter error mapping (third-party → domain) | decode failures · policy denials · storage errors → domain errors | `sync.rs:1383` `authorize_render`; `:1731` `render_filter` |
| composition root (`main`) | nsh boot + `SyncHandle::create` | `crates/galvanized-nsh/src/bin/main.rs`; `sync.rs:775` |
| transport wrapper hiding axum | wire-codec seam hiding iroh frames | `NshWireMessage` `sync.rs:172-238` |

## Design update — 2026-12-14: reachability belongs to the adapters (Nick's reframe)

Nick, in chat (2026-12-14, verbatim):

> The important requirement for discovery is not that peers are able to
> discover the iroh endpoints of their peers. The requirement is that an
> Identity may use one or more peer-to-peer adapters to achieve one or more
> byte streams to another Identity at a remote location. EndpointId (iroh)
> or PeerId (libp2p) are just implementation details for how to open those
> streams between Identities (keyhive).

This reframes the P2p adjustments above (point 2 and point 4 in
particular) and re-scopes the 002/013 experiment's remaining slices. What
follows is the amended design, standing until Nick rules otherwise.

### The amended shape

1. **The domain object is reachability, not addresses.** A connection is
   "open byte streams to **Identity B**, through **adapter R**, using
   reachability **entry E** that only R understands" — and the domain keeps
   a *set* of those per contact: adapter name → opaque reachability entry.
   Today's code reads the inverse (the domain parses iroh `EndpointAddr`s
   everywhere: `ConnectionCard.endpoints`, the directory `ticket`, the
   re-aim paths), so this is the extraction, and
   `galvanized-domain/contacts.rs` (the ruled contacts-first seam) is where
   the shape lives: `Contact` gains a reachability map; the directory
   document becomes a `ContactRepo` adapter that persists it.

2. **Consent splits from reachability.** The ticket (`ConnectionCard` as
   pasted string) conflates two lifetimes: the invitation credential (the
   keyhive contact card + consent — identity-keyed, does not rotate) and
   the reachability line (rotates whenever a number does). The reframe
   separates them: consent stays identity-keyed; reachability becomes
   per-adapter, per-device, and rotatable by exchange — which is exactly
   what discovery has been doing for the iroh leg alone. The card format
   grows additively: the existing iroh ticket string keeps parsing; the
   composite form carries one entry per adapter (serde-optional legs,
   INFERRED: no format break for pasted tickets).

3. **The transport port (the reframe names the port):** an adapter =
   { name; a reachability **codec** only the adapter parses;
   `open_streams(identity, purpose)`; `discover(listener)` }. "One or more
   adapters … one or more byte streams" also fixes the multiplexing
   vocabulary: *purposes* (sync, contacts, and anything future) map to
   adapter-native streams — the iroh adapter today multiplexes by ALPN +
   the `NshWireMessage` Sync/Keyhive enum (`sync.rs:172-238`), and the
   libp2p adapter by `StreamProtocol`s. This port is therefore the real
   proof of both this ticket and 002/013's slice 4 (the subduction
   transport adapter): sync streams opened through the second adapter.

4. **Discovery is an adapter capability, and its envelope is shared.**
   Each adapter runs its own discovery announcing its own legs (iroh:
   tickets + contacts, later iroh-gossip topics; libp2p: the gossipsub
   topic + mDNS/rendezvous), all wrapped in the same sealed AEAD envelope
   — `discovery.rs` stays transport-neutral, and its payload evolves from
   "one iroh line" to "per-adapter reachability entries" (additively: the
   iroh leg keeps the existing shape). Cold start stays per-adapter —
   003/004's "rendezvous (the real hole)" translates per transport — and
   each adapter owns its bootstrap strategy behind the already-landed
   seam (libp2p: `DiscoveryBootstrap` + the `KnownAddresses` starting
   strategy; the LAN mDNS pairing next; WAN needs a self-hosted
   rendezvous node for libp2p, since no public one exists).

5. **The libp2p experiment's landed pieces already validate the runtime
   shape** (observed, not inferred): `sync_lib2p::Handle` is the
   command-queue + event-drain port (Dial/Exchange/join/publish commands,
   connection events out); `Handlers` absorbs per-protocol responders
   without parameter growth; and the boot wiring answered the contacts
   exchange on the libp2p wire carrying the *iroh* line — the first
   de-facto composite announcement, arriving across the second adapter.

6. **Privacy mapping survives the reframe intact** (and gains a rule):
   identity ≠ location still holds — each adapter mints its own phone
   number (iroh `endpoint_secret`, libp2p `libp2p_secret`; ruled
   002/013-Q2) and reachability entries name those ids, never the keyhive
   identity. Additive rule: **all reachability travels inside the sealed
   envelope** — adapter legs are never announced clear-text on a public
   carrier; the mesh-visible sender is the transport id alone. Security
   boundary unchanged: adapter edges validate their own entries (§ point
   5 above), and the ports-when-a-second-consumer-exists guard is now
   satisfied — there are two real adapters.

### Dispositions this forces

- **002/013 DQ3 (experiment shape)** is answered by events, not by
  ruling: the libp2p adapter exists as the parallel seam (Q1-a) and has
  demonstrated the port's runtime shape; the remaining slices re-scope
  around the port (discovery boot wiring becomes the composite-
  announcement wiring; slice 4 is promoted from experiment tail to the
  port's proof).
- **003/004 (tabled)** survives reframe: the sealed-frame design is the
  envelope for every adapter's announcements; its iroh-specific payload
  shape is superseded by the composite.
- **Multi-device legs** (one identity on several devices = several
  adapter entries) is a natural extension the reachability-set shape
  already supports — noted, not built.
- **Ticket-copy divergence:** this worktree's copy still reads DRAFT;
  the `research-hexarch` workspace carries a separately-ruled variant
  (IN_PROGRESS + contacts-first rulings). The copies reconcile at merge;
  this section is additive and expected to ride across unscathed.

## Design questions for Nick

1. **Do remote peers eventually drive the same domain ports the UI drives?**
   Option (a) converged: every UI action and every peer frame becomes a
   domain command — one mental model, but sync traffic (automerge/subduction
   payloads) must be framed into domain commands. Option (b) substrate below
   the domain: sync and CRDT convergence keep running beneath as a
   self-directed adapter (as Subduction effectively does today) and surface
   *results* to the domain (materialized documents, grant/heads events);
   app-level peer flows (`galvanized/contacts/0`, the 003-arc share
   side-channel and its 003/006 frame) *do* go through domain ports. My
   leaning (INFERRED): (b) — it fits what already works and keeps
   translation off the sync hot path.
2. **Adoption stance: vocabulary + incremental extraction (grow
   `galvanized-domain` from the existing sketch; pull seams out of
   `sync.rs` opportunistically as files are touched anyway), no rewrite —
   confirmed?** Or is a full port/adapter re-shape of the nsh stack wanted
   now, while the `ARCHITECTURE.md` refresh and `002/008`'s remainder are
   still in flight?
3. **Timing of a transport port:** should a `PeerTransport`-style port exist
   *before* the 002/013 libp2p experiment (so the experiment is a second
   adapter from day one), or only after it demonstrates value (ports at the
   second consumer; YAGNI)?
4. **Home of galvanized's own port traits:** the `galvanized-domain` crate
   (crates-level dependency direction: adapters depend on the domain crate;
   the domain crate depends on none of them) vs. guide-style
   `domain`/`inbound`/`outbound` modules inside consumers. Either satisfies
   the dependency rule; whichever Nick picks goes into the
   `ARCHITECTURE.md` refresh.

### Nick's rulings (chat, 2026-12-13) — verbatim, recorded in `DECISIONS.md`

1. "Option B" — substrate below the domain: sync and CRDT convergence keep
   running beneath the domain as a self-directed adapter (as Subduction
   effectively does today), surfacing *results* to the domain
   domain (materialized documents, grant/heads events); app-level peer
   flows (`galvanized/contacts/0`, the 003-arc share side-channel) go through
   domain ports.
 2. "Confirmed, opportunistically starting with Contacts" — the adoption
    stance (Q2): ports-and-adapters vocabulary, incremental extraction of
    the nsh-stack seams, no rewrite; the first extraction target is the
    Contacts seam (the `galvanized-domain/src/contacts.rs` sketch and its
    consumer surfaces), ahead of general opportunistic pass-bys.
 3. "Let's wait on PeerTransport until after the libp2p experiment" — no
    `PeerTransport`-style port until 002/013 demonstrates value (ports at
    the second consumer; YAGNI).
 4. "Adapters depend on the domain crate, the domain crate depends on none
    of them" — port traits live in the `galvanized-domain` crate; the
    Q4 choice goes into the pending `ARCHITECTURE.md` refresh.

 And the same chat brought the ticket's disposition ruling, verbatim:
 "Making the ticket was not the full work, it was just the scoping part";
 "We will not close this ticket until the work for it is implemented".
 Ticket 014 is therefore the scoping *and* implementation unit: it stays
 open (arc root, `IN_PROGRESS`) until the work lands — implementation
 starts with Contacts. Rationale, anchors and the distilled pattern facts
 live in `014-hexagonal-architecture-p2p.md` (arc root) and
 `docs/ai/knowledge/hexarch/`.

## Verification

- **EXECUTED:** fetched and read the full guide at
  <https://www.howtocodeit.com/guides/master-hexagonal-architecture-in-rust>
  (single fetch; Parts I–IV; footer self-labels v1.1.7; Part V marked
  "coming next" — nothing summarized that was not read).
- **EXECUTED:** anchor derivation in this worktree (rev `qmmyoqru`): targeted
  greps for `galvanized-domain` (`lib.rs:1`; `contacts.rs:3/13/19/23`),
  `galvanized-nsh/src/sync.rs` (all lines cited above, incl. file length
  3,227), `keyhive.rs:52/66`, `STATE.md:137`, `DECISIONS.md:117`, and a
  repo-wide markdown grep for prior hexagonal-architecture discussion (nil
  result).
- **RELAYED (sub-agent surveys, read-only, 2026-12-13):** keyhive
  crate/param structure — *corroborated in-tree* by
  `crates/galvanized-nsh/src/keyhive.rs:9-71`; subduction
  `Effects`/`Spawn`/`Timeout`/policy/trait surfaces — *corroborated in-tree*
  by `galvanized-nsh/src/sync.rs:106/118/265/337/564`; **libp2p survey — NOT
  corroborated in-tree** (`crates/unused_libp2p-ui` is an abandoned
  experiment; it is not evidence about current libp2p), and pinned to the
  *local* rust-libp2p checkout at `b8c3b282` (2022-09-05, pre-0.5×-era) —
  treat §"Design" point 4's libp2p shape as RELAYED and re-verify against
  the libp2p version 002/013 actually adopts.
- **NOT RUN:** no builds/tests — no code changed at filing. Any follow-on
  implementation is its own verification subject (`cargo fmt`/`clippy`/`test`
  for touched crates + the standing headless restart tests of 002/008).
- **Progress 2026-12-13 (slice 1 — contacts-first, after the rulings).**
  EXECUTED: `cargo fmt -p galvanized-domain -p galvanized-nsh`; `cargo
  clippy -p galvanized-domain -p galvanized-nsh --all-targets` (compiles;
  the printed warnings are pre-existing and outside the touched modules);
  `cargo test -p galvanized-domain` (**4/4** — the new domain tests);
  `cargo test -p galvanized-nsh directory` (**10/10** — the directory
  round-trips + `namestore_and_directory_persist_across_restart`, which
  boots the full stack through the adapter). The extraction: the contact
  model + the `DirectoryStore` port + validation logic now live in
  `galvanized-domain/src/contacts.rs` (the crate's only deps are serde /
  serde_json / thiserror — substrate-free per Q4); `galvanized-nsh/src/
  directory.rs` is the adapter implementing the port (schema, automerge
  operations, reactive binding; call sites keep compiling via re-exports).
  The substrate vocabulary left the domain error type:
  `DirectoryError::Automerge` became `DirectoryError::Storage`, and the
  non-directory-document upsert test follows it. The ruled shape holds:
  types + port live in the domain; reactive re-hydration and the sync-side
  merge stayed with the adapter (decision B).
