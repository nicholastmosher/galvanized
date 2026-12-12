# 004 — Contact gossip discovery (encrypted endpoint re-learning)

**Status:** DRAFT — **Tabled by Nick 2026-12-11** in chat: "I'm going to
consider the 'contact-gossip-discovery' ticket as tabled, because I was
imagining the libp2p DHT style gossip in order for that to work. Might
revisit later." Same-day research (docs-verified, `iroh` 1.5.0 /
`iroh-gossip` 0.103.0) confirmed why the mechanism doesn't match that
imagination: iroh has no libp2p-style peer-assisted bootstrap — no DHT,
peer routing, or peer-exchange; reachability comes from relay servers
plus DNS/pkarr address lookup, and iroh-gossip requires out-of-band
bootstrap EndpointIds to join a topic (peers support each other only
inside a joined topic). The ruled design below is kept on record for
revisit, unchanged.
**Depends on:** 001 (contacts/connections/documents flows — decision 1 + the
"Encrypted gossip discovery" spec are this ticket's design contract), 003
(item C endpoint identity + the landed contacts/0 symmetric card/line
exchange this composes onto)
**Blocks:** — (002 item 7 defers to this ticket's landing)

## Why

A Contact is a Keyhive identity — *who*, not *where*. The "where" is the
iroh `EndpointId`, and it moves: device changes, endpoint rotation
(003 item C's "Get a New Address"). Today the only way a peer learns a
fresh endpoint is the `galvanized/contacts/0` exchange, which requires a
live dial to a stored endpoint — so if a contact rotated and every stored
line is dead, both peers deadlock as "unreachable" with no automatic
re-learning.

Ticket 001 decision 1 (Nick, 2026-11-23) designed the fix and deferred it:
contacts that opted in broadcast **sealed** discovery queries over
iroh-gossip; the network sees only ciphertext, so even opted-in users'
social graphs (who is looking for whom) never touch the wire.

**This ticket is privacy- and security-shaped by design: it puts identity
keys to work as encryption keys and ships a protocol whose entire purpose
is keeping an association off the network. It waits for Nick's review
before implementation starts.**

## Current state (anchors — re-derived in worktrees/agent0, 2026-12-10)

- **iroh is now crates.io `=1.5.0`; the galvanized fork is retired**
  (commit `0852ec04` in agent0). The fork's sole delta was the
  `endpoint::quic` exposure (abandoned per Nick, 2026-12-10);
  `VarInt`/`ClosedStream` come from the `noq` crate directly. The
  `[patch.crates-io]` section now pins only the keyhive stack.
- Endpoint + protocol composition: `crates/galvanized-nsh/src/sync.rs`
  — `SyncHandle::create` binds `Endpoint::builder(N0)` from the
  vault-payload secret, `set_alpns` (subduction + contacts), and a manual
  ALPN-routed accept loop (`handle_incoming`). A gossip transport joins
  this same endpoint.
- Endpoint identity: `SyncHandle::endpoint_id` = public half of the
  persisted secret; rotation is explicit-button + queued to next boot
  (003 item C, landed 2026-12-05).
- Fresh-line bookkeeping seam: `crates/galvanized-nsh/src/lib.rs`
  (`App`), the `peer_ticket_rx` drain loop — any incoming
  `ConnectionCard` re-aims the directory record's `ticket` and keeps
  Redial live. Gossip-learned lines should feed this same path.
- Directory: `crates/galvanized-nsh/src/directory.rs` —
  `ContactRecord { identity_hex, ticket, display_name, petname,
  phone, email, notes }`, schema v4 in the sealed directory doc.
  `identity_hex` is the X25519 pairing key on the lookup side.
- Dependencies added (workspace): `iroh-gossip = 0.103.0`
  (`default-features = false, features = ["net"]`; requires
  `iroh ^1.4`/`iroh-base ^1` — the crates.io pin satisfies it),
  `chacha20poly1305 = 0.10`, `x25519-dalek = 2`, `noq = 1.5`.

## Design (as ruled — quoted rulings in "Design questions" below)

Protocol (from 001's "Encrypted gossip discovery", restated on today's tree):

1. **Keys.** X25519 via ed25519→X25519 conversion: my seed is the Keyhive
   signing key (vault payload `signer_key`, already flowing into
   `SyncHandle::create`); the contact side is their ed25519 public key
   (`ContactRecord.identity_hex`). No separate keypair exists.
2. **Sealed frame.** ChaCha20-Poly1305 over
   `{ sender_endpoint_id, sender_contact_card, timestamp }`, associated
   data = message-type byte (`0x01` discovery query, `0x02` response).
   Frame = `[type] || nonce || ciphertext || tag`. iroh-gossip carries it
   as an opaque payload.
3. **Query.** Broadcast one sealed query per contact that is opted-in
   discovery-side but has no live connection. No recipient tags
   (linkable) — receivers try-all-decrypt each message against every
   known contact's key: one X25519 + one AEAD attempt per contact
   (~100 µs each). Foreign key → tag verification fails → drop silently.
4. **Response.** The discovered contact encrypts
   `{ my_endpoint_id, my_contact_card, timestamp }` back to the querent
   and broadcasts. The querent maps it to the directory record and emits
   a `ConnectionCard` onto the bookkeeper seam — fresh line re-aims the
   record; Redial then completes the connection the ordinary way.
5. **Rendezvous (the real hole) — strategy (a), made modular.** A
   deterministic public TopicId. Opt-in nodes seed topic membership with
   **every endpoint they have ever connected to** (directory records'
   last-known lines + live sessions) — endpoints learned yesterday
   bootstrap today's mesh, so knowledge of "where peers are" propagates
   over time. Degradation: two peers with no shared endpoint history and
   no LAN overlap cannot bootstrap on a bare public topic; future
   strategies (opt-in seed nodes, per-pair topics) address that. The
   topic join + seed logic sits behind a small bootstrap-strategy trait
   so variants swap without touching the sealed-frame protocol.
6. **Opt-in toggle, per-device:** a field in the vault/session payload
   (rides reseal exactly like `endpoint_secret` per 003 item C), default
   OFF — contacts never leak endpoints without the user's explicit
   opt-in, and the choice stays device-local.
7. **Cadence:** after boot-online completes, plus a jittered periodic
   sweep, querying only contacts without a live connection; hard rate
   limit (query interval floor). Redial-failure-triggered queries were
   floated but not ruled — excluded from the first slice.

### Implementation slices

1. **Crypto module** — ed25519→X25519 conversion + sealed-frame
   encode/decode with the type-byte AD; pure functions, unit-tested
   (round-trip, wrong-key rejection, type-byte tamper rejection).
2. **`gossip.rs`** (peer of `contacts.rs`) — iroh-gossip spawn on the
   shared endpoint at `SyncHandle::create`, topic join behind the
   bootstrap-strategy trait, try-all-decrypt responder, query scheduler
   gated by the opt-in flag, discovered lines → bookkeeper channel.
3. **UI wiring** — the toggle (vault-payload field + switch), discovery
   state surfaced on the contact page.
4. **Headless e2e** — two-peer discovery (shape of
   `dial_flow_two_peer_gate_admits`): peers with only stale endpoints
   discover fresh ones via the topic and dial; negatives: foreign
   ciphertext never decrypts, toggle-off ⇒ zero broadcasts.

## Design questions for Nick

All ruled 2026-12-10 in chat (agent0 session; quoted):

1. **Rendezvous/bootstrap** — *"Let's start with (a), but make this
   strategy modular so we can consider other options in the future."*
2. **Crypto deps** (`chacha20poly1305`, `x25519-dalek`, correcting 001's
   incorrect `keyhive_crypto` claim — grep shows the keyhive stack has no
   x25519/chacha) — *"Ok to add."*
3. **Toggle home** — *"As you recommend for now"* → per-device, in the
   vault/session payload.
4. **Query cadence** — *"Sounds good"* → boot-after-online + jittered
   periodic, disconnected contacts only.
5. **iroh fork** (surfaced mid-scoping) — *"We can abandon the need for
   endpoint::quic to be exposed. Just try to choose iroh versions that
   make galvanized-nsh compile."* → crates.io `iroh = "=1.5.0"`, `noq`
   for `VarInt`/`ClosedStream`; landed `0852ec04`.

Remaining open details (non-blocking, propose during implementation):
exact TopicId derivation constant; sweep interval value (propose 60 s ±
jitter); the Redial-failure probe question above.

## Verification

- Compile gate: `cargo check -p galvanized-nsh --lib` on crates.io
  `iroh =1.5.0` (the fork-retirement commit) — **pending**: jj workspaces
  under `worktrees/` cannot currently load the cargo workspace at all
  (workspace-relative path deps resolve two levels above the repo root
  only from the default checkout; surfaced to index0, 2026-12-10). First
  compile runs in a build-capable workspace (default, or a sibling
  workspace provisioned per flow rules).
- Then: `cargo fmt`, `cargo clippy`, unit tests for the crypto slice,
  the headless two-peer discovery e2e, and a two-peer runtime smoke
  including the rotation scenario (B rotates; A re-finds B via gossip).
