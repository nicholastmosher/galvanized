# 002 — Onomancy name system investigation

**Status:** DRAFT — blocked on Nick. Companion to ticket 001; no code
changed, nothing here is a ruling.
**Depends on:** 001 (soft — Onomancy is layered on Keyhive, so its
usefulness to Galvanized is conditional on the ticket-001 adopt decision,
or at least on adopting Keyhive's identity model).

## Why

Nick surfaced two more resources — the Onomancy API guide
(<https://automerge.org/docs/keyhive/onomancy-guide/>) and the
`inkandswitch/onomancy` repo — and asked to fold them into this
investigation arc.

Onomancy is the missing third layer of the Ink & Switch stack:

```
┌──────────────────────────────────────────────────────────────┐
│ Onomancy        — names over self-certifying keys              │  naming
│   petnames ~/… (local/private) · automerge:… (shareable)      │
│   @host/… (DNSSEC-rooted, public/optional)                    │
├──────────────────────────────────────────────────────────────┤
│ ARK / subduction_keyhive — access control + E2EE membership    │  auth
│   (ticket 001)                                                │
├──────────────────────────────────────────────────────────────┤
│ subduction_core + subduction_iroh — sync protocol + transport  │  sync
│   (ticket 001)                                                │
├──────────────────────────────────────────────────────────────┤
│ keyhive_core / keyhive_crypto — identity, keys, delegation     │  core
│   (ticket 001)                                                │
└──────────────────────────────────────────────────────────────┘
```

It is directly relevant to two long-standing `OPEN_QUESTIONS.md` items:
**Discovery** ("how do users find each other / content without a central
controller? currently only out-of-band tickets") and **Contacts as a
first-class, locked app**. It also reframes the **Endpoint ↔ Profile**
privacy question, because Onomancy names *documents/identities*
(ed25519 verifying keys), not network locations.

## TL;DR

1. **Onomancy is also Rust.** `inkandswitch/onomancy` is a Rust workspace
   (10 crates, all path-versioned `0.3.0`, MIT/Apache-2.0) with a
   `onomancer` binary and `onomancy_wasm` JS bindings. It depends on
   `keyhive_core` and `keyhive_crypto` — same substrate as ticket 001.
   The JS package `@inkandswitch/onomancy` is `0.1.0` (alpha).
2. **It is a local-first name system, not a directory service.** Three
   name kinds, all resolving to an Automerge doc whose ID is an ed25519
   verifying key (a Keyhive document ID):
   - `automerge:3RFyJz…/foo` — doc anchor, self-certifying, shareable.
   - `~/john/pics` — petname, local, **your signed root doc, not
     shareable**.
   - `@example.com/foo` — DNSSEC-rooted, shareable, **verifies locally
     from the baked-in IANA root KSK** (no CA, no trusted resolver).
3. **Naming is just data in a doc.** A "namestore" is a flat string-keyed
   map at a reserved key (currently `onomancy`, provisional) inside an
   ordinary Automerge document, synced via Subduction like any other doc.
   No separate naming service. Resolution is a greedy longest-key-match
   walk across documents, no backtracking, no symlinks; "partial" (unsynced
   target) is a normal verdict, not an error.
4. **It is honest about its verification gap.** Every verdict carries an
   `authority` grade — `trusted-substrate` (nothing checked beyond the
   substrate) or `carriage-verified` (Keyhive delegation chain replayed) —
   and a `warning` that spells out what was *not* checked. Content
   authorship is not yet checkable. The grade-up path (signed Automerge
   ops / verified ingest) has a seam but is not landed.
5. **It aligns with Galvanized's privacy stance — with one explicit public
   act.** Petnames are private; doc anchors are shareable but not
   published; `@dns` names are an **opt-in, DNSSEC-public** binding. That
   stratification maps onto "public is a granted exception" — but `@` is
   public by construction (the binding is in DNS, visible to anyone), so
   it must be a deliberate user choice.
6. **Version skew is a real integration risk.** Onomancy pins
   `keyhive_core = "0.5"`; `subduction_keyhive` (ticket 001) uses `0.7`;
   `keyhive_core` latest on crates.io is `0.10` (three releases in the
   week before ticket 001). Onomancy is lagging Subduction on the core
   crate, and both are pre-alpha churning. Adopting both means either
   pinning a compatible triplet or accepting drift.

## What the Onomancy guide tells us (the user-facing model)

- **`Name` parses, doesn't validate.** A raw string becomes a structured
  value or throws. No string names downstream of the parser. A 16-byte
  legacy Automerge doc ID is rejected (valid Automerge URL, but not
  self-certifying, so cannot anchor a name). bs58check checksum means
  transcription typos fail loudly — never silently denote another key.
- **Anchors are disjoint by sigil; parsers never fall back between
  families.** That is what makes the spellings "unphphishable" — you
  cannot be tricked into reading a `~` name as a `@` name.
- **Namestore values must be atomic.** Automerge JS strings are
  collaborative `Text` by default; concurrent char-level merges could
  splice two anchors into garbage. JS writers must use
  `new ImmutableString(url)`. A `writeEdge(handle, path, target)` helper
  "belongs in the package so this cannot be gotten wrong; it does not
  exist yet." (Flag: a Galvanized-side Rust adapter would own this
  invariant by construction.)
- **`HeldDocuments`** is the in-memory doc set: "the replication
  substrate reduced to 'documents this tab happens to have'." It drives
  the real `onomancy_protocol` resolver over the real `onomancy_automerge`
  adapter — production code with a toy substrate, not a mock.
- **Verdicts** are `resolved` (with `authority` + `warning` + `document` +
  optional `note`) or `partial` (`consumed`/`total` + `reason`:
  `dangling segment` | `unsynced target`, optional `target`). `resolve`
  only rejects for unparsable names, a missing root on a `~` name, and
  live-anchoring failures. "Under partition, unavailable is not wrong."
- **Live DNSSEC** (`resolveHostname`) fetches the chain over DoH,
  validates from IANA anchors baked into the Wasm, grades freshness
  (`fresh`/`stale`/`deferred`). Works in browser/worker/Node. Transport
  is untrusted-by-construction — "a byte courier, all validation happens
  locally."
- **ARK ↔ Onomancy doc-ID alignment is by construction:** a Keyhive
  document ID *is* an ed25519 verifying key, and its `automerge:…` URL
  parses verbatim as an Onomancy doc anchor. Proven by a spike at
  `onomancy_wasm/demo-ark`. No adapter needed for the anchor itself.
- **Bridge gotchas (from the guide, found "the hard way"):** use
  `repo.create2` not `repo.create` (the latter silently produces a
  non-self-certifying, non-anchorable doc); namestore values must be
  `ImmutableString`; pin one copy of `@automerge/automerge-repo` (ARK
  rides a `-subduction.*` lineage; a second mainline copy breaks
  `repo.subduction`).

## What the `onomancy` Rust workspace is

From the repo README + `Cargo.toml` (re-derive before leaning on these):

| Crate | Purpose |
|---|---|
| `onomancy_core` | Substrate-neutral kernel: generic `Name<A>`, digests, signed-unit skeleton, wire primitives |
| `onomancy_dnssec` | DNS anchoring: `@` names, certificate/statement/TXT codecs, sans-IO RFC 4034/4035 validation, IANA trust anchors baked in |
| `onomancy_protocol` | Sans-IO machines: resolution walk, comparison ladder, binding-cache derivation. Defines the `AuthorityVerifier` seam |
| `onomancy_automerge` | Automerge substrate adapter: namestores, decision documents, petnames |
| `onomancy_chain` | Sans-IO DNSSEC chain building (questions out, records in, framed links) |
| `onomancy_publish` | Ceremonies (bind · refresh · rotate · migrate) emitting self-verified Plans |
| `onomancy_keyhive` | Keyhive authority verification: delegation-chain replay behind `AuthorityVerifier` |
| `onomancy_hickory` | Host chain courier: stub DNS transport driving the chain builder |
| `onomancy_wasm` | Wasm/JS bindings, DoH chain courier, live browser demo |
| `onomancer` | The agent (binary): resolve · name · keygen · vouch · bind · refresh · rotate · migrate · record · watch |

Layout principle (from the README): "follows the role stack
(verifier / publisher over one pure core), not client/server: every
participant is a verifier and servers are keyless byte couriers.
Everything outside the network boundary is pure." This is the same
sans-IO discipline as `subduction_core` and `keyhive_core` — and the same
discipline arc `001` adopted for `galvanized-sync`'s actor core.

`onomancy_keyhive` (from `src/lib.rs`) is the real `AuthorityVerifier`:
it replays each "carriage" (a `Signed<Delegation>` chain) into a
**throwaway `keyhive_core` 0.5 instance** to answer two questions —
`authorizes(root, signer, carriage)` and `on_path(carriage, generation)`.
The throwaway-instance dance is a documented workaround pending an
upstream "pure bytes-in" verification API (see §"Open upstream asks").

## How it maps onto Galvanized

| Galvanized concept | Onomancy analog | Fit |
|---|---|---|
| Discovery (open Q: find peers/content, no central controller) | The whole system: petnames + doc anchors + optional `@dns` | Direct candidate answer |
| Contact (remote Profile proxy, "who you know", sensitive) | Petname (`~/…`) = a local name you assign to a remote identity doc, in your signed root doc | Strong — and naturally locked (your root doc can be E2EE/locked) |
| Out-of-band "ticket" (current sharing mechanism) | Doc anchor `automerge:3RFyJz…` — self-certifying, shareable, bs58check-typo-safe | Direct replacement candidate |
| Endpoint ≠ Profile (privacy: don't bind location to identity) | Onomancy names *documents* (ed25519 keys), never network locations | Reinforces the separation |
| Profile (a persona) | A Keyhive document/identity that a petname or `@dns` name resolves to | Composes with ticket 001's Profile↔Individual mapping |
| Space (a shared area) | A document a namestore edge points at; "team/brooke" walks root→team→brooke | Plausible — a Space's namestore could be its sharing surface |
| "Public is a granted exception" | Petnames private; doc anchors shareable-but-unpublished; `@dns` opt-in public | Stratification matches; `@` is the explicit public grant |
| Sovereignty (no CA, no trusted server) | `@dns` verifies from IANA root KSK locally; DNS is a byte courier | Aligns |

The two strongest fits are **Contacts as petnames** and **doc anchors as
the ticket mechanism**. Both are long-standing open questions and both get
a concrete, privacy-aligned answer here without inventing a new protocol.

## Privacy considerations for Nick

These are security/privacy-shaped; they go to Nick, not the agent.

1. **`@dns` names are public by construction.** Binding `@expede.wtf` to a
   document puts the association in a DNSSEC-signed TXT record visible to
   anyone. This is an opt-in, deliberate public act — consistent with
   "public is a granted exception" — but it must be presented to the user
   as exactly that: a public, non-revocable-from-DNS binding (DNSSEC
   records can be replaced/rotated, but the historical chain is public).
   Petnames (`~`) and doc anchors (`automerge:`) do **not** have this
   property.
2. **The namestore walk is an association graph.** A root namestore with
   edges `team → brooke → …` reveals a social graph to anyone who can read
   the root doc. For `@dns`-anchored roots, the root must be
   **world-readable for strangers to resolve at all** (this is an open
   upstream ask — see §"Open upstream asks", Ask 4). So `@dns` implies a
   public naming graph. Petname docs (`~`) are your own signed root,
   private/locked — no public graph. Galvanized would likely want
   petname-docs private by default and reserve `@dns` for explicitly
   public identities/spaces.
3. **Verification grade is honestly limited today.** `trusted-substrate`
   means "the substrate enforced membership on sync, but nothing verified
   the bytes the resolver extracted." `carriage-verified` means the
   Keyhive delegation chain replayed. Full content-authorship verification
   (every op's author on the delegation path) is not landed. The verdict
   `warning` makes this unavoidable to read. Galvanized must not present a
   resolved name as "authenticated" beyond what the grade says.
4. **Petname divergence / phishing.** Two peers can assign the same
   petname to different identities. The guide's UI guidance: "A verified
   badge must be computed from the cache, never inferred from a label's
   spelling. One QR scan can plant `~/wellsfargo.com`, and the only honest
   thing an interface can say about that label is what the cache knows."
   This is a UX rule Galvanized's Contacts UI would have to enforce.
5. **Endpoint privacy vs. resolution.** Onomancy resolves names to
   *document IDs* (keys), not endpoints. Connecting to a peer still needs
   an Iroh `EndpointAddr` (ticket 001's transport), which is a network
   location. So name resolution and connection establishment remain
   separable — good for the Endpoint≠Profile stance, but the
   *document-id → endpoint* mapping (where do I connect to reach the holder
   of this doc?) is still an open rendezvous question that Onomancy does
   not solve by itself. It likely composes with Subduction's sync/relay
   model.

## Open upstream asks (from `design/keyhive-coordination.md`)

These gate the most interesting integrations and are upstream decisions,
not Galvanized's. Recording them so Nick can weigh dependency risk.

| Ask | Blocks | Galvanized relevance |
|---|---|---|
| 1. `Signed<Delegation>` encoding stability (frozen or versioned) | Old certificates/ statements still verifying in 10 years | If Galvanized issues `@dns` bindings or gossips contact evidence, evidence rot is a real risk |
| 2. Pure bytes-in delegation verification API (no live replica/async/storage) | In-browser authority verification without a throwaway Keyhive | `onomancy_keyhive` currently uses a throwaway instance as a workaround; a pure API deletes it |
| 3. Naming attenuation below admin (hostname-scoped cert issuance) | Delegating naming without delegating document control | Org/Space admin model — "may bind this hostname, nothing else" |
| 4. Public, world-readable documents under ARK | Strangers resolving through a namestore at all | Required for `@dns`-anchored public identities; ARK defaults to E2EE member-only |
| 5. Signed Automerge ops + what ingest exposes | Upgrading `carriage-verified` → full verification | Content-authorship checks on resolved docs |
| 6. ARK ↔ carriage encoding bridge (portable proof export) | Static-file proofs consumable by both the JS and Rust lineages | Gossipable self-authenticating evidence (Bluetooth/QR at a field campout) |

Plus an `automerge-repo`-side ask: agreement on the
`.well-known/<owner>/<artifact>` prefix convention so application keys and
protocol keys share one top-level map without enumerating each other
(Onomancy claims only `.well-known/onomancy/`).

## Tradeoffs vs Galvanized's current direction

**For adopting Onomancy (given ticket 001 adopts Keyhive):**
- Concrete answer to Discovery and Contacts — two long-open questions —
  without a new protocol, from the same team and substrate.
- Petnames are a textbook fit for Contacts-as-locked-app: a local, signed,
  private name → remote identity mapping. Lives in a doc that can be
  E2EE/locked.
- Doc anchors give a self-certifying, typo-safe ticket format for sharing
  Spaces/docs out-of-band — replaces Galvanized's ad-hoc tickets.
- Optional `@dns` gives a sovereignty-respecting global-name path (verifies
  from IANA root, no CA) for users who *want* a public handle — opt-in,
  not default.
- Sans-IO / pure-core discipline matches arc `001`'s architecture stance.

**Against / cautions:**
- **Pre-alpha, alpha JS, unstable.** Same caveat as ticket 001, stacked on
  top of it — three alphas if Galvanized depends on Keyhive + Subduction +
  Onomancy.
- **Version skew.** Onomancy pins `keyhive_core 0.5`; Subduction uses
  `0.7`; latest is `0.10`. Onomancy is behind. Adopting both requires
  resolving a compatible triplet (likely bumping Onomancy's dep or
  pinning/forking).
- **Verification gap is real today.** `trusted-substrate` resolves a name
  without verifying the doc's authorship. Don't ship "authenticated name"
  UI until the grade-up lands, or scope the UI to say exactly what the
  grade says (Onomancy already forces this via the `warning`).
- **Public-naming privacy surface.** `@dns` + world-readable root
  namestores publish a social graph. This is opt-in but must be designed
  as such; default identity should be petname/private.
- **Rendezvous still open.** Onomancy resolves name → doc id, not name →
  endpoint. The doc-id → endpoint connection step still needs Subduction
  sync/relay or another rendezvous. Onomancy is necessary but not
  sufficient for "find and connect."
- **Upstream coordination asks are unresolved.** Public docs under ARK
  (Ask 4) and encoding stability (Ask 1) are not blockers for a
  petnames-only initial use, but they gate `@dns` and gossiped-evidence
  flows.

## Open questions for Nick

Shape- and privacy-shaped; Nick's call.

1. **Adopt scope.** Assuming ticket 001 lands as "adopt Keyhive/Subduction"
   — does Galvanized also adopt Onomancy, and at which layer first?
   Recommendation when asked: **petnames + doc anchors first** (Contacts
   + ticket sharing), defer `@dns` until public-docs-under-ARK (upstream
   Ask 4) and the public-graph privacy model are settled.
2. **Contacts = petnames.** Confirm: a Contact is a petname edge in the
   user's private (locked) root namestore, resolving to a remote Profile's
   Keyhive document. This would replace the current `plugin-contacts`
   direction (which keys off `EndpointId`) and resolve the "rework chat
   onto Profiles, not endpoints" open question's identity half.
3. **`@dns` privacy default.** Is the `@dns` global-name path in scope for
   Galvanized at all, given it publishes a binding? If yes, is it
   per-Profile opt-in, per-Space opt-in, or out of scope for now?
4. **Public naming graph.** If `@dns` is in scope, world-readable root
   namestores are required. Is a public social-graph acceptable for the
   public-identity case, or does Galvanized want a narrower public surface
   (e.g., resolve only one hop, not the whole walk)?
5. **Ticket format.** Replace Galvanized's ad-hoc out-of-band tickets with
   Onomancy doc anchors (`automerge:<bs58check-ed25519>/…`)? They are
   self-certifying and typo-safe. This is mechanism-shaped but ties into
   the public/private decision.
6. **Version skew handling.** Pin a compatible Keyhive/Subduction/Onomancy
   triplet, vendor, or fork? (Same question class as ticket 001 Q5, now
   covering three crates.)
7. **Rendezvous.** Accept that Onomancy resolves name→doc-id and leaves
   doc-id→endpoint to Subduction sync/relay, or does Galvanized want a
   single name→connection path? (Composes with ticket 001 Q7 on sync
   servers.)

## Relationship to ticket 001 and the broader arcs

- **Conditional on 001.** Onomancy sits on Keyhive; if ticket 001 rules
  "stay the course" (build `galvanized-sync` from scratch on Willow),
  Onomancy does not apply directly — Galvanized would need to build its
  own petname/naming layer over Willow subspaces. The investigation is
  still useful as a design reference (the name grammar, the
  greedy-walk-no-symlinks resolution, the authority-grade honesty pattern).
- **If 001 rules "adopt":** this ticket's "adopt petnames + doc anchors
  first" recommendation becomes the Discovery/Contacts implementation
  path, layered on the adopted Keyhive/Subduction.
- **Touches `000` T5 (Contacts persistence ProfileID + EndpointId) and
  T6 (auto-reconnect).** A petname-based Contact model re-shapes T5
  (Contact = petname edge → doc id, not a stored EndpointId) and changes
  T6's reconnect story (reconnect by doc-id rendezvous, not last-seen
  endpoint).
- **Touches `OPEN_QUESTIONS.md`:** Discovery, Contacts-as-locked-app,
  Endpoint↔Profile association, and "rework chat onto Profiles." All get
  a concrete candidate answer here.

## Verification

None. Research ticket; no code changed, no builds/tests run. All
external-repo claims are RELAYED (read from `raw.githubusercontent.com` /
the Onomancy guide on 2026-11-09), not EXECUTED. Re-derive any
file/line/crate-version anchors against the live repos before relying on
them — `onomancy` is alpha and `keyhive_core` shipped three versions in
the prior week.

Specifically RELAYED:
- Onomancy name grammar, anchor table, verdict shapes (automerge.org guide).
- `onomancy` workspace crate list + roles + `keyhive_core = "0.5"` dep
  (repo README + `Cargo.toml`).
- `onomancy_keyhive/src/lib.rs` throwaway-instance AuthorityVerifier model.
- `design/keyhive-coordination.md` upstream asks (1–6 + adjacent).
- ARK ↔ Onomancy doc-ID alignment and bridge gotchas (guide §"Using ARK
  documents as the substrate").

EXECUTED: nothing.

## Records (if Nick rules "adopt")

- Move the ruling to `DECISIONS.md` at the true tail; cross-link from
  ticket 001's ruling.
- Update `OPEN_QUESTIONS.md`: move Discovery and Contacts-as-locked-app
  toward resolution with pointers here (strike through only once Nick
  rules).
- Update `STATE.md`'s pending-decision block to cover the naming layer.
- Add the `onomancy_*` crates to `ARCHITECTURE.md`'s external-heavyweights
  list (alongside the ticket-001 Keyhive/Subduction additions).
- Open follow-up tickets in this arc for: the Contacts-as-petnames
  migration (re-shapes `000` T5/T6), the ticket-format switch to doc
  anchors, and (if `@dns` is in scope) the public-identity privacy model.
