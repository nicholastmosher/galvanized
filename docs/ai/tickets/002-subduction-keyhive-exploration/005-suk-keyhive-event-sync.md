# 005 — SUK keyhive-event sync in `galvanized-nsh`: grants travel, fetches authorize

**Status:** DRAFT — written 2026-11-28 from the 2026-11-28 pull (subduction
`9715a47`, keyhive `4fab17b`). Awaiting Nick's ruling on Q1–Q5 before
implementation.
**Depends on:** 003 (the Iroh handler — landed). Unblocks 004
(live-document sync: nothing syncs until fetch/put gate open) and 004 UX
(domain modeling assumed grants propagate). Supersedes nothing.

> The user-level flow Nick is driving — connect two peers, exchange cards,
> create a document on peer A, grant Admin to peer B, paste the document
> anchor on peer B, fetch — **fails** with "document not found on any
> connected peer". Diagnosis (2026-11-28, verified in source): the fetch is
> refused by **peer B's own outgoing policy gate before anything is sent**,
> because B's local Keyhive has never learned of the document or the grant.
> The missing piece is the third Subduction message protocol —
> `subduction_keyhive` ("SUK") — that gossips Keyhive events (delegations,
> revocations, CGKA ops, contact cards) between replicas. The 2026-11-28
> pull shipped that machinery in a directly embeddable form, plus new e2e
> tests that codify the exact flow.

## Summary (high-level)

Keyhive access is **local certificates**: `access_for_doc` answers strictly
from the certificates a replica holds. A grant (delegation) signed on peer A
is only "real" on peer A until its bytes reach peer B — some channel must
carry them. Subduction carries document *content* (sedimentree
commits/fragments) but never certificates; the certificate courier is a
separate side protocol, SUK (`subduction_keyhive`). Upstream's own e2e test
prose states the rule plainly: *"membership travels ONLY over SUK; until
then the server neither stores nor serves the document"*
(`subduction_keyhive/tests/e2e.rs:117-119`).

`galvanized-nsh` runs Subduction with only the sync arm. There is no SUK
channel, so B's hive never learns anything, so B's outgoing policy gate
denies the fetch, so `fetch_blobs` returns `Ok(None)` (refusals are
deliberately indistinguishable from absence — privacy), so the UI says
"document not found on any connected peer". **The flow is correct; the
implementation is missing a protocol.** This ticket ports the SUK arm into
`galvanized-nsh` on the 2026-11-28 pulled code, which made the port near-
mechanical (a `KeyhiveAccess` seam with a ready-made impl for our exact
Keyhive type, a composite-wire precedent, and a runnable e2e reference).

## The situation before the pull — why the fetch fails

### What works, step by step

1. **Identity mapping is sound.** One Ed25519 signer is shared by Keyhive
   and Subduction (`crates/galvanized-nsh/src/lib.rs` — `signer_bytes` from
   `KeyhiveHandle::create` feeds `SyncHandle::create`), so
   `PeerId.as_bytes() == Keyhive Identifier bytes`; the doc anchor's
   verifying-key bytes == the Keyhive `DocumentId` bytes == the
   `SedimentreeId` bytes. Nothing is mis-copied in the UI; `generate_doc`
   mints fresh random keys, so the `[0u8;32]` dummy initial-heads cannot
   collide.
2. **Connections work.** Dial + accept run the Subduction handshake, both
   sides `add_connection`, peers list each other.
3. **The grant works locally.** `add_member` inserts a live, caller-signed
   Keyline `Delegation` (`keyhive_core/src/keyhive.rs:1524-1566` pre-pull
   shape). On peer A, `access_for_doc(B, doc)` is immediately
   `Some(Admin)` — pure local certificate-graph query, no content or CGKA
   dependency. The UI field blanking means the grant genuinely landed.
4. **The fetch dies at the door.** Before constructing any outgoing sync
   round, `subduction_core` consults the **requester's own** policy:
   `subduction_core/src/subduction.rs:2380` — commit comment (pre-pull)
   *"A sync request discloses the document ID and local inventory even when
   no content is sent. Gate every outgoing round."* The question asked is
   "does my hive believe this counterparty has ≥ Relay over this document?"
   B's hive knows nothing about the document → `None` → refuse. Nothing goes
   on the wire; A's grant is never consulted (A's serving gate at
   `handler/sync.rs:814` **would** have passed).
5. **Every refusal collapses to `Ok(None)`.** Server-side denial answers
   `SyncResult::Unauthorized` with empty heads (not an error); requester-side
   denial skips the round; zero peers and call errors are swallowed per
   round; `LoadError::Unavailable` → `Ok(None)`
   (`subduction.rs:1155-1187`). `fetch_document` therefore returns `Ok(None)`
   and the UI prints "document not found on any connected peer"
   (`crates/galvanized-nsh/src/ui/mod.rs`, fetch button handler): a
   misleading but privacy-preserving message — by design, the requester
   cannot distinguish "no access" from "doesn't exist".

### Two more reasons a "clever bypass" can't work

- **Receiver-side ingest re-checks.** Even if the outgoing gate were made
  permissive, incoming items pass the receiver's own `authorize_put` before
  storage (`subduction_core` ingest path), which fails identically on B (doc
  unknown). Both directions require B's hive to know the document.
- **The publish-time push already failed.** `publish_document` →
  `add_sedimentree` → `sync_with_all_peers(id, subscribe=true)`. A's outgoing
  gate passed, but B's serving gate refused (B can't know the doc yet) →
  `SyncResult::Unauthorized`. It is not re-triggered by later grants. So the
  doc was unshippable from the moment of creation — before any grant.

### Root cause, one sentence

Grants never leave the granter's replica: `galvanized-nsh` has no SUK event
channel (and discards `AddMemberUpdate`), and Subduction by design will not
ask about, serve, or store a document unless the *local* Keyhive already
believes an authorized peer relays it.

## What the pull provided

subduction `c5bde74` (v0.22.0-nightly.2026-11-04) → `9715a47`
(v0.23.0-nightly.2026-11-28), ~25 commits. keyhive `2f0f618` → `4fab17b`.
Everything below verified in the pulled trees on 2026-11-28.

### subduction — the pieces that make the port nearly mechanical

| Change | Commit | What it gives Galvanized |
|---|---|---|
| **`KeyhiveAccess` trait** | `19cddd1` (`#380`) | `subduction_keyhive/src/access.rs:51-138`: 11-method seam (`total_ops`, `is_known_agent`, `events_for_agent`, `all_agent_events`, `sign_bytes`, `ingest_events`, `receive_contact_card`, `to_archive`, `ingest_archive`, …) through which the whole SUK protocol operates. `native.rs:88-279` ships the impl for `keyhive_core::Keyhive` — **our `Hive` is exactly that type**, so plugging in needs no glue of our own. Grants/revocations/CGKA ops read **directly out of the hive** — the discarded-`AddMemberUpdate` problem is moot in this design. |
| **Keyline port** | `a89482f` + `42cbf87` (`#342`) | Policy is now exactly our shape: `access_for_doc(peer, doc) ≥ Power` (`subduction_keyhive/src/policy.rs:315-359`); the old `DocumentNotFound` requirement is **deleted** — a pure power query. All values are canonical `KH` frames (serde dropped), checked against keyhive_wasm vectors (`5a6d6c5`). Content ref is `ChangeId` = sedimentree commit id (`change_id.rs`). |
| **Put checks the requestor, not the author, at `Relay`** | `389da7f` | `PUT_POWER = Power::Relay` (`policy.rs:74-78`), checked on the connected requestor only (`policy.rs:369-394`). Rationale (commit msg): author-based acceptance diverges on revocation arrival order (sedimentree only grows → never converges); relays push content they did not write; readers push CGKA ops; authorship is decided at read time. **Our `KeyhivePolicy::authorize_put` requires `Edit｜Admin` per requestor and must be updated or it will wrongly refuse relayed commits and CGKA ops.** |
| **e2e test suite = the missing flow, working** | `f926111` (`#414`) | `subduction_keyhive/tests/e2e.rs` (574 lines) + reusable node harness `test_utils/node.rs` (563 lines) + `subduction_cli/tests/keyhive_e2e.rs`. Scene: server-as-relay; Bob's contact card reaches Alice "as an invite would"; `add_member(server, Relay)` → `sync_keyhive` → publish → `add_member(bob, Read)` → `sync_keyhive` → convergence; assertions on serve/refuse/revoke. Tests: `membership_travels_over_the_subduction_connection`, `the_server_admits_what_alice_grants`, `the_server_refuses_bob_once_alice_revokes_him`, `readers_get_cgka_state_through_a_relay`, `strangers_connect_but_unrelayed_documents_stay_refused`, `invalid_identities_are_refused_at_connect`. |
| **Real E2EE content now works** | e2e + keyhive_core 0.12 | `try_encrypt_content` / `try_decrypt_content`; `readers_get_cgka_state_through_a_relay` (e2e.rs:231-271) proves a Relay-carrying server **cannot decrypt**. This is the upstream answer to the "Relay level reads plaintext" gap in our unencrypted blob transport (security flag from the 11-28 analysis). |
| **Durability** | `6db501b`, `9262a2c`, keyhive `b254c30`, `e24dd04` | Ingested events persisted reliably; archives from other versions preserved; ingest keeps other agents' pending events when one stalls; events verified before dedup. Production-grade machinery we should not reimplement. |
| **Runtime/scale hardening** | `5cf6cc3`, `f1623ef`, `130b517` | Worker-thread mutations so `Local` stores need not be `Send`; extracted minimized-tree store; shared tree store + failure bypass. Not load-bearing for us now; context for the type params. |

### Wire/mux precedent for embedding

`subduction_cli/src/wire.rs` defines `CliWireMessage { Sync(SyncMessage), Ephemeral, Keyhive }` multiplexed over **one** physical connection by 4-byte schema headers (`b"SUK\x01"` per `subduction_keyhive/src/wire.rs:39`; `MessageTransport<T>` is message-type agnostic — `Connection<K, M>` for any `M: Encode + Decode`). And `subduction_iroh/src/transport.rs` is byte-oriented (`send_bytes`/`recv_bytes`), so the same pattern works over our Iroh connection without touching `subduction_iroh`.

### Composite handler precedent

`subduction_cli/src/handler.rs` (post-pull): `CliKeyhiveProtocol = handler::HandlerProtocol<SendableRuntimeKeyhive, …>`, `CliKeyhiveHandler = KeyhiveHandler<Sendable, SendableRuntimeKeyhive, FsKeyhiveStorage, CliConn>`, dispatching `Sync` → SyncHandler, `Keyhive` → KeyhiveHandler. `subduction_keyhive/src/runtime.rs` provides `SendableRuntimeKeyhive` (concrete alias: `MemorySigner`, `ChangeId`, `MemoryCiphertextStore`, `NoListener`, `RuntimeKeyline = MemoryKeyline<ContentHeads<ChangeId>>`) and `init_sendable_keyhive`.

### keyhive repo (2f0f618 → 4fab17b)

- `ad48bc7` `Keyhive::add_member_to_each` — batched delegations (later, multi-member docs).
- `4da8186` `has_agent()`, `85e3b28` `has_key_for()` — the probes behind `is_known_agent` / content-key checks.
- Nothing changes the grant model; galvanized's path deps already target this code.

### What did NOT change

`subduction_core`'s outgoing gate still consults the local `authorize_fetch`
before sending (`subduction.rs:2380`), the serving gate is unchanged
(`handler/sync.rs:814`), and access still comes only from locally held
certificates. The block is not policy-logic; it is missing state. Also
unchanged: `fetch_blobs`'s refusal-collapse. Upstream's tests are now the
authoritative description of all three.

## What the port looks like in `galvanized-nsh`

```
        ┌──────────────────── one iroh connection (ALPN subduction/0) ─────────────────────┐
        │  NshWireMessage (schema-tagged enum, new)                                        │
        │    ├─ Sync(SyncMessage)      ─→ SyncHandler (unchanged; gets upstream policy)     │
        │    └─ Keyhive(KeyhiveMessage) ─→ KeyhiveHandler (subduction_keyhive)              │
        │                                   └─ KeyhiveProtocol over KeyhiveAccess(our Hive) │
        │                                       ├─ sync_keyhive on connect + periodic       │
        │                                       └─ MemoryKeyhiveStorage (prototype-grade)   │
        └───────────────────────────────────────────────────────────────────────────────────┘

grant: A add_member(B) ──(delegation enters A's hive event index)── SUK gossip ─→
       B ingests certificates → B's keyline has routes → B's outgoing gate passes →
       A's serving gate passes → blobs flow → B's ingest accepts → fetch succeeds
```

Concrete edit surface (all paths `crates/galvanized-nsh/src/`):

- `sync.rs` — `NshWireMessage` enum + `Encode`/`Decode` (follow
  `subduction_cli/src/wire.rs`); retype `NshSubduction`'s transport and
  handler generics to the enum; composed `NshHandler` { sync core, keyhive
  arm }; policy swapped to upstream semantics (see Q2); `dial`/accept paths
  register the peer with the Keyhive protocol and kick an initial sync.
- `keyhive.rs` — `KeyhiveHandle` type params to upstream defaults
  (see Q3); wire `KeyhiveAccess` = `native.rs`'s impl of our `Hive`.
- `lib.rs`/`ui/mod.rs` — protocol init alongside `SyncHandle::create`;
  fetch UX retry (see Q5); optionally surface access state.

No changes needed to `subduction_iroh` (byte transport) or the Iroh endpoint
(single ALPN carries both message kinds once schema-tagged).

## Decisions for Nick

Security- and mechanism-shaped; each with a recommendation, none pre-picked.

- **Q1 — Dependency sourcing.** Options: (a) path deps into
  `../inkandswitch/subduction/*` (precedent: keyhive already is; also allows
  re-probing the `[patch.crates-io]` iroh fork against 0.14), or (b) wait for
  a crates.io release of subduction 0.22-era + `subduction_keyhive 0.14`
  (nightly tags are tags, not published releases; publish timing unknown).
  **Recommend (a)** path deps — matches Nick's pattern, unblocks now, and the
  `[patch]`/fork probe (ticket 003 Probe A discipline) must be re-run either way.

- **Q2 — Adopt upstream policy semantics (incl. put = requestor ≥ `Relay`).**
  This *loosens* the put gate from our `Edit｜Admin` to `Relay`, and drops
  author checking, justified by upstream with convergence + relay/CGKA
  reasoning; authorship enforcement moves to materialization-at-read-time
  (certificates + revocation watermarks). Security-adjacent: it means a mere
  `Relay` connection could push opaque bytes into a tree, but read-time
  materialization decides what counts. Options: (a) adopt `SubductionKeyhive`
  wholesale (recommended: one code path, upstream-tested, converges), (b) keep
  our hand-rolled policy and only relax put ourselves (risk: drift from
  upstream; breaks CGKA-op relaying that 004/E2EE work needs).
  **Recommend (a)**, with the relaxation stated in the PR's Public API /
  Breaking Changes section.

- **Q3 — Content ref type `T`.** Options: (a) switch `Hive`'s `T` to
  upstream's `ChangeId` (sedimentree commit id; matches
  `SendableRuntimeKeyhive`, `RuntimeKeyline`, `SyncHandler`'s defaults, and
  future `try_encrypt_content`), or (b) keep `[u8;32]` (works — all
  `subduction_keyhive` types are generic — but nothing else upstream is
  instantiated that way; no `SendableRuntimeKeyhive`-style reuse).
  **Recommend (a)**; `ChangeId` bytes are exactly the automerge change hashes
  we already compute for loose commits (`ChangeId` encodes length-prefixed 32
  bytes, `change_id.rs:60-81`).

- **Q4 — Keyhive storage.** Options: (a) `MemoryKeyhiveStorage` now, behind
  the same replace-later seam as `MemorySigner`/`MemoryStorage` (prototype
  parity with the rest of `galvanized-nsh`), (b) go straight to FS-backed
  (`FsKeyhiveStorage` exists upstream, or sqlite to match the vault).
  **Recommend (a)** for this ticket with the seam named; persistence is a
  follow-on (vault-adjacent, shape-shaped on its own).

- **Q5 — Sync timing & fetch UX.** Convergence is asynchronous
  (upstream's tests use `eventually`-style polling). The fetch button can
  fire before B's Hive ingested the grant, indistinguishable from a plain
  miss. Options: (a) periodic SUK sync/refresh task (CLI precedent: 2s cache
  refresh + on-demand) + fetch retries a couple times with short backoff + a
  UI message that distinguishes "still converging / denied / no peers" via
  logs, (b) push-based only (sync immediately on connect and on grant),
  no retry. **Recommend (a)** now, (b)'s push-on-grant hook as a fast-follow.
  Error-visibility rule: at minimum, log which gate refused (the debug lines
  exist: `policy rejected outgoing sync` / `policy rejected fetch request`).

## Action items (prioritized)

Scope letters: S ≈ an hour-scale edit; M ≈ a focused session; L ≈ several.
Estimates are RELAYED judgments from the code read, not measured.

1. **P0 (S/M) — Re-pin dependencies + re-run the iroh-fork probe.** Add
   workspace deps for `subduction_keyhive 0.14`, `subduction_core 0.22`,
   `subduction_iroh 0.14`, `subduction_ephemeral` (if adopting the CLI's
   three-arm shape), `sedimentree_core 0.18` — path deps per Q1(a). Re-verify
   ticket 003 Probe A: `subduction_iroh 0.14` against Nick's `[patch.crates-io]`
   iroh fork. `cargo build --workspace` green.
2. **P0 (M) — `NshWireMessage` + codec.** Schema-tagged enum
   (`Sync`/`Keyhive`; include `Ephemeral` only if needed now), `Encode`/
   `Decode` following `subduction_cli/src/wire.rs`. Retype
   `MessageTransport<IrohTransport>` usage and the `SyncHandle` plumbing.
3. **P0 (M) — Composed handler + protocol wiring.** `NshHandler { sync, keyhive }`
   with `Message = NshWireMessage` (mirror `subduction_cli/src/handler.rs::CliHandler`);
   `KeyhiveHandler<Sendable, OurKeyhive, MemoryKeyhiveStorage, NshConn>` from
   `subduction_keyhive::handler`; `add_peer` on **both** dial and accept
   paths (accept is where A today has no hook at all); inbound dispatch arm.
4. **P0 (M) — Initial + periodic keyhive sync.** On connect:
   `sync_keyhive(peer)` / equivalent handler entry; background task
   mirroring the CLI's cache-refresh cadence (Q5). Convergence assertions
   via `access_for_doc` in debug logs.
5. **P1 (S) — Policy swap.** Replace hand-rolled `KeyhivePolicy` fetch/put
   logic with upstream `SubductionKeyhive<K>`-equivalent semantics per Q2
   (fetch ≥ Relay; put = requestor ≥ Relay; no author check). Keep
   connect-permissive. Note: our `filter_authorized_fetch` already matches.
6. **P1 (S) — `ChangeId` switch** per Q3; regenerate the hive type alias;
   keep `create_document`'s dummy-head TODO pending item 8.
7. **P1 (M) — Two-peer smoke verification.** Manual (the app is a
   two-window `nsh` run): connect, cards, create, grant, fetch; with
   `RUST_LOG=debug` assert the sequence: A `sync request` → B ingest →
   B fetch passes → blobs land. Compare with
   `e2e.rs::the_server_admits_what_alice_grants`. Then port that test
   into `galvanized-nsh` behind the standard test binary.
8. **P1 (S) — Grant-event completeness.** After 3-7 pass, confirm the
   grant UI's `add_member` path leaves the delegation in the event index
   (no explicit plumbing needed under the `KeyhiveAccess` design) and that
   revocation propagates (`e2e.rs::the_server_refuses_bob_once_alice_revokes_him`
   as the checklist).
9. **P2 (S) — Fetch UX + error visibility.** Retry/backoff + status
   distinction per Q5(a); never bury a refusal in an identical message.
10. **P2 (S) — Docs.** Update `crates/galvanized-nsh/src/sync.rs` module
    doc (today it says "deny-all policy... pending a Keyhive-backed
    policy" — stale), `docs/ai/ARCHITECTURE.md` p2p section, and STATE.
    `cargo fmt` + `cargo test` on touched crates (no clippy per DECISIONS).
11. **P3 (separate tickets) — Follow-ons, not in scope here:** real E2EE
    content via `try_encrypt_content` (drops the plaintext-transport gap;
    pairs with 004's live-sync fragments), keyhive storage persistence to
    disk/vault, relay patterns (server-as-relay scene), Onomancy contact
    integration with SUK contact cards, multi-member docs
    (`add_member_to_each`).

**Total scope:** P0+P1 core ≈ 3-5 focused sessions (largest unknowns: the
handler/protocol generic plumbing against our `Hive` alias, and re-probing
the iroh fork), P2 ≈ 1 session. Assumptions: no upstream API surprises
between today's tree and implementation start; `MemoryKeyhiveStorage`
compiles `Sendable` on the engine thread like the rest of NSH.

## Verification plan

- **Automated:** port `the_server_admits_what_alice_grants` (grant → SUK →
  fetch/refuse matrix) and `the_server_refuses_bob_once_alice_revokes_him`
  using `subduction_keyhive`'s `test_utils::node` patterns, into the
  crate's single test binary.
- **Manual (two-peer NSH):** the exact flow Nick drove, with
  `RUST_LOG=debug`; expected trace story: B-side `policy rejected outgoing
  sync` *before* the grant propagates, and its *absence* after; A-side
  `recv_batch_sync_request` for B's fetch. Success = B holds and renders the
  document; revoked B gets refused; stranger peers stay refused.
- `cargo build --workspace` green; `cargo fmt`; `cargo test` on
  `galvanized-nsh` (no clippy unless asked).

## Out of scope (here)

Encrypted content transport, persistence of keyhive state, relay
orchestration, Onomancy/SUK contact-card integration, UI polish for
membership display. Each has a named follow-on above; 004-domain-modeling
(arch `002`) overlaps on UX and should be read before UI work.
