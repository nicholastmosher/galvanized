# Rust hexagonal pattern: ports, adapters, Service — operational facts

**Learned:** 2026-12-13 · **Updated:** —
**Applies to:** How To Code It guide *Master hexagonal architecture in
Rust*, page v1.1.7 (Parts I–IV read in full 2026-12-13; Part V announced,
not yet published)
**Confidence:** verified (every pattern fact below was read from the
primary source this session; nothing taken from secondary summaries)
**Sources:** <https://www.howtocodeit.com/guides/master-hexagonal-architecture-in-rust>
(single fetch) · the galvanized mapping + recommendation is ticket
`002-subduction-keyhive-exploration/014` — this note holds the pattern
facts, not galvanized's architecture (that is `ARCHITECTURE.md`'s to own).

## Vocabulary and direction of dependencies

- **Ports are domain traits.** A *driven* ("outbound") port (e.g. a
  `AuthorRepository`) is a trait **owned by the domain**; a concrete adapter
  (SQLite, an HTTP client) implements it. A *driving* ("inbound") port (the
  `AuthorService` trait) is the interface the domain **provides**; the HTTP
  handler calls it. All compile-time dependencies point inward; concrete
  types meet only in the composition root.
- **`Service` is the heart:** a plain struct `Service<R, M, N>` generic over
  its port dependencies implements the driving trait and coordinates
  business logic (persist → metrics → notify) so handlers never orchestrate
  adapters. Handlers receive an injected abstraction
  (`AppState<AS: AuthorService>`).
- **`main` is the composition root and little else:** builds adapters,
  injects them into `Service`s, starts its *own wrapper types* (a
  hand-written `HttpServer` hides axum entirely — `main` never imports it).
- The guide's example layout splits code into `domain` / `inbound` /
  `outbound` modules; granularity is explicitly a taste decision. "Document
  your decisions, I beg you."

## Rust mechanics

- **Async trait methods are spelled, not sugared:** bare `async fn` in a
  trait does *not* give the future a `Send` bound. The guide's form:
  `fn create_author(&self, …) -> impl Future<Output = Result<…>> + Send`,
  with the trait itself bounded `Clone + Send + Sync + 'static` (the full
  bound choreography is a dedicated lesson).
- **Domain models:** newtype-validated constructors (`AuthorName::new` may
  fail); create-vs-saved types kept distinct (`CreateAuthorRequest` vs
  `Author`); **no `serde` derives on validated domain models** — serde on
  domain types is only acceptable where *any* value of the fields is valid,
  otherwise adapters gain a constructor-free path to invalid models.
  Inbound adapters map raw wire data via explicit `try_into_domain()` steps.
- **Errors:** each port returns an **exhaustive** domain error enum
  (`non_exhaustive` is for libraries, not app cores) with a catch-all
  `Unknown` variant wrapping `anyhow::Error`. Adapters own third-party
  error mapping (transaction lifecycle, unique-violation → domain
  `Duplicate`). The transport layer converts domain errors to *public*
  errors and never leaks domain error text onto the wire. Don't panic on
  unexpected errors (panics poison held mutexes, surprise readers) —
  return the catch-all with context.
- Tokio counts as a "grand-scale" hard dependency: abstracting the runtime
  is discouraged (accepting it is the guide's advice); `anyhow` similarly
  flows freely.

## Boundaries and fit

- A domain is a tangible arm of the business; entities that must change
  **atomically** belong together; cross-domain operations are *never*
  atomic (leaking transactions into business logic to fake cross-domain
  atomicity means the boundaries are wrong).
- **Start with a single, large domain** and split on observed friction —
  premature fragmentation is the named failure mode.
- Wrong-tool cases (the guide's honesty section): thin-CRUD apps with
  little business logic; HFT/embedded paths where per-call translation
  costs matter; solo developers with the whole codebase in their head and
  no expected dependency swaps (abstraction makes *that* case more
  fragile). Sweet spots: real business logic, multiple swappable adapters,
  growth ambitions — adoptable day one.
- Unpublished Part V (retries, caching, resilience) is exactly the
  network-flavored territory; nothing on those topics exists in the guide
  as of v1.1.7.

## P2P relevance (short form — full analysis in ticket 002/014)

Nothing in the guide assumes request/response HTTP: "any application that
receives external input or makes requests to the outside world can benefit".
The p2p mapping needs, beyond the guide: a **second driving face** (remote
peers as an inbound adapter), **event/stream-shaped ports** (unsolicited
inbound: heads, grant events, push subscriptions), and
**transport-shaped adapters** whose shape depends on the network stack's
concurrency model (async accept-handler vs poll-driven event loop). All
INFERRED — owned by the ticket, not this note.
