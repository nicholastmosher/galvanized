# 013 — libp2p experiment in galvanized-nsh

**Status:** DRAFT
**Depends on:** 002/003 (Iroh `ProtocolHandler` for Subduction — the landed
`SubductionHandler`/accept-loop/wire shape this experiment mirrors)
**Blocks:** —

> **Privacy- and identity-shaped.** Several candidate slices put identity
> material in contact with a new network stack whose discovery protocols are
> public-facing (DHT records, rendezvous registrations, gossip topics). The
> identity question (Q2) must be ruled before implementation starts, per
> `AGENTS.md`'s security bar. Nothing here is implementable until Nick rules.

## Why

Nick asked (2026-12-13) to experiment with using libp2p as the peer-to-peer
protocol "again, this time in our NSH app", and asked which libp2p modules
Galvanized's functionality would need. The history — and what changed since —
grounds the ticket:

- **2026-01-06 (README dev log):** a working libp2p swarm with mDNS peer
  detection; open step "Need to get libp2p-stream connections established,
  unlocks e.g. automerge-repo".
- **2026-02-18 (README dev log):** `crates/libp2p-ui` (today
  `crates/unused_libp2p-ui`) — "I was investigating libp2p as a potential p2p
  solution, but it felt a bit clunky to use its API in GPUI, so I dropped it."
- **2026-05-01 (README dev log):** "Down the road I want to look at making
  the p2p stack explicitly modular, by adding a second implementation
  (probably libp2p) capable of meeting all the needs of the platform." The
  README's Technical Foundations still names it: "Peer-to-peer connectivity:
  Iroh, maybe libp2p, maybe modular."
- **2025-12-05 (README dev log):** the concern that predates all of it —
  Iroh and libp2p mint different public id formats from the same key
  material, and associating identities across stacks without leaking those
  associations is exactly what Galvanized's privacy posture resists.
- **2026-12-11:** 003/004 (contact gossip discovery) was TABLED because Nick
  "was imagining the libp2p DHT style gossip in order for that to work";
  same-day research confirmed iroh has no peer-assisted bootstrap (no DHT,
  no peer exchange — relays + DNS lookup, topics need out-of-band bootstrap
  ids). This experiment is that ticket's revisit vehicle (it does not
  un-table 003/004 on its own).

What changed since the 2026-02 drop: the app is now `galvanized-nsh` (NSH),
and its p2p layer is already a tokio actor — `SyncHandle`
(`crates/galvanized-nsh/src/sync.rs`) — that feeds mpsc channels the NSH UI
state drains (`on_connected` / `on_disconnected` / `on_invite` /
`on_peer_ticket`, `crates/galvanized-nsh/src/lib.rs:875-879`; the
`peer_ticket_rx` drain re-aims directory records at
`lib.rs:906-916`). A libp2p `Swarm` is driven the same way — an async task
pumping `SwarmEvent`s (in-tree tutorial:
`rust-libp2p/src/tutorials/ping.rs`) — so the "clunky in GPUI" objection does
not re-apply: a swarm task can feed the existing channels verbatim, and the
iroh accept loop's shape (one task, channel fan-out) is the shape libp2p
wants too.

The workspace already carries the dependencies from the first attempt
(`galvanized/Cargo.toml:67-70`: `libp2p 0.54.1` features-full,
`libp2p-stream 0.2.0-alpha`, `libp2p-swarm 0.45`) — declared, unused by any
workspace member today.

## Current state (anchors — re-derived against the default worktree, 2026-12-13)

The p2p layer lives in `crates/galvanized-nsh/src/sync.rs` (module header
`:1-25`: iroh endpoint + NSH port of `plugin-subduction`, two message arms
multiplexed over one connection):

- **Endpoint + identity:** `sync.rs:794-797` —
  `Endpoint::builder(N0).secret_key(endpoint_secret).bind()`; the secret
  rides the vault payload (003/002 item C, landed 2026-12-05); the public
  half is the "phone number" (`endpoint_id`, `:992-994`). The subduction
  `PeerId` is derived from the signer's verifying key (`:865`).
- **Protocol multiplexing by ALPN:** `sync.rs:869-872` (`set_alpns` —
  `subduction_iroh::ALPN` + `crate::contacts::ALPN`), contacts responder
  wiring `:884-889`, ALPN-routed accept loop `:890-902` +
  `handle_incoming` `:1694-1725`.
- **Dial path:** `:1000-1037` —
  `client::connect(&self.endpoint, addr, &self.signer, Audience::discover(b"galvanized-nsh"))`,
  then `subduction.add_connection(auth)`; cards: `ConnectionCard`
  `:686-691`, `exchange_cards` `:1585-1604`, `connect_from_card`
  `:1446-1477`, LAN-discovered peers `:1532-1579`.
- **LAN discovery** (003/013, DECIDED — relay stays; opt-in at runtime):
  opt-in gate `:798-809`, `attach_lan_discovery` `:1646-1685`, dep
  `iroh-mdns-address-lookup = 0.6.1` (`galvanized/Cargo.toml:61-63`).
- **Wire telemetry** (002/010): `ConnTracker` fed by
  `endpoint.metrics().socket` (`:822-826`) — iroh-specific counters.
- **Two-peer smokes:** `dial_flow_two_peer_gate_admits` `:2494-2654`,
  `lan_dial_by_discovered_endpoint_id` `:2665-2776`, ALPN consts
  `:2891-2893`.
- **iroh-gossip is declared but unused in code**
  (`galvanized/Cargo.toml:59`; grep-verified 2026-12-13 — only the tabled
  003/004 design references it).

Subduction's transport seam is transport-generic. `subduction_core`'s
`Transport<Async>` (`subduction/subduction_core/src/transport.rs:39-57`) is
`send_bytes` / `recv_bytes` ("next complete message frame") / `disconnect`, on
`Clone + PartialEq`; `MessageTransport<T>`
(`subduction_core/src/transport/message.rs:28-104`) wraps *any* such
transport. The iroh-only pieces are isolated in one import line
(`subduction_iroh::{client, handshake::IrohHandshake, tasks,
transport::IrohTransport}`, `sync.rs:86`); the handshake/`Audience` and
wire-message machinery are generic (`sync.rs:66-83`). **INFERRED:** a local
libp2p adapter is feasible without upstream changes; verify at slice-4 prep
whether `subduction_core::handshake` runs over a custom transport and what
replaces `subduction_iroh::client`'s dial bookkeeping (`listener_task` /
`sender_task` / `Authenticated`, `:1014-1027`).

The libp2p reference material in-tree is **rust-libp2p 0.48.0-unreleased**
(`rust-libp2p/Cargo.toml:6`) with the pre-2024 facade — no `quic`/`tls`/
`upnp`/`SwarmBuilder` re-exports (grep-verified 2026-12-13). Use it for
module reading (`src/tutorials/ping.rs`, `src/tutorials/hole_punching.rs`,
`examples/README.md`); code against the **pinned crates.io 0.54.1**,
whose facade (docs.rs, fetched 2026-12-13) adds: `swarm` (`SwarmBuilder`),
`quic`, `tls`, `upnp`, `identify`, `request-response`, `gossipsub`, `kad`,
`mdns`, `relay`, `dcutr`, `autonat`, `rendezvous`, `ping`, and top-level
`StreamProtocol`.

## Module mapping — what libp2p must supply for Galvanized's functionality

| Galvanized capability (today, on iroh) | libp2p 0.54.1 module(s) | Notes |
|---|---|---|
| Identity, keys, peer ids | `core::identity` (ed25519 `Keypair`; `PeerId` derived from the public key) | Same ed25519 seed → different public ids per stack (iroh `EndpointId` raw, subduction `PeerId`, libp2p `PeerId` multihash/proto). See Q2 — privacy-shaped. |
| Transport + channel security | `tcp` + `noise` + `yamux` (classic), or `quic` (Quinn-based; closest iroh parity), `dns`, (`tls` optional) | `quic` exists at the 0.54.1 pin but not in the 0.48 checkout. Desktop-native only today; classic TCP stack is the low-friction experiment default, `quic` the iroh-parity option. |
| Reachability (relays + hole punching) | `relay` (v2, client mode) + `dcutr` + `autonat` (+ `upnp`) | **No public infrastructure ships with libp2p by default**: hole punching needs a self-hosted public relay node (any VM; `hole_punching.rs:28-50`; iroh by contrast has N0 relays preset). The experiment can stay LAN-only; WAN is Q5. |
| LAN discovery (opt-in) | `mdns` (tokio backend) | Direct fit for the 003/013 posture: opt-in flag, surfaced UI, per-platform gating, attach-failure non-fatal. |
| WAN discovery / "DHT style gossip" (tabled 003/004) | `gossipsub` (topic pub/sub), `kad` (Kademlia DHT records + peer routing), `rendezvous` (register/discover at a rendezvous point) | Composition is Q3. Gossipsub carries 003/004's sealed-frame protocol verbatim (its design is transport-neutral; topic bootstrap swaps iroh's topic-ids-out-of-band for mDNS/rendezvous/kad-learned addresses). Kad's records are publicly visible — the exact association-leak surface 003/004's sealed frames exist to avoid; surface before any kad slice. |
| Per-protocol multiplexing (ALPN today) | Composed `#[NetworkBehaviour]`s: `request_response` (discrete req/resp), and/or `libp2p-stream` (`Control` open/accept with `StreamProtocol` matching — generic streams) | Two behaviors on one swarm mirror `set_alpns`'s two ALPNs; libp2p can split the two arms (`NshWireMessage::Sync`/`Keyhive`, `sync.rs:172-177`) into two protocols instead of one connection's wire enum. |
| Sync/content channel | `MessageTransport` + sender/listener tasks over the iroh connection | A local adapter wrapping libp2p streams as subduction `Transport` (grounded above); the choice of stream vs request-response is Q4. |
| Liveness | `ping` | Parallels the declared `iroh-ping = 1.0` dep. |
| Peer metadata on connect | `identify` (supported protocols, agent) | Complements the subduction handshake; useful for capability probing before dialing sync arms. |
| Telemetry | `metrics` (OpenMetrics over behaviors/swarm) | Different shape from 002/010's `ConnTracker` over `endpoint.metrics().socket`; **INFERRED** that no per-peer/per-protocol bytes exist at swarm level without the metrics stack — out of this experiment's scope; verify separately if 002/010 is to ever cover libp2p. |

The carrier for all of it: `swarm` + `SwarmBuilder` (one composed behaviour,
one event-pump task), which replaces today's endpoint/accept-loop pair.

## Experiment plan (slices)

Proposed sequencing (scope per Q1; identity per Q2 before any of it):

0. **Seam.** Where the swarm lives, so the iroh path is untouched: propose a
   `galvanized_nsh::sync::libp2p` sibling of `sync.rs` behind a build
   feature/flag (deps are already in `[workspace.dependencies]`, so no cost
   to other members), feeding the *same* channels
   (`on_connected`/`on_disconnected`/`on_peer_ticket`,
   `lib.rs:875-916`) so the NSH UI wiring is untouched by the experiment.
1. **Swarm skeleton + LAN.** Identity ruling applied; tokio transport;
   behaviours `ping` + `identify` + `mdns`; the channel bridge. Headless
   two-peer smoke: mDNS discover → dial → ping (the iroh twin:
   `lan_dial_by_discovered_endpoint_id`, `sync.rs:2665-2776`).
2. **contacts/0 over libp2p.** The card exchange as a `request-response`
   (or stream) protocol; discovered/connected peers land through the
   existing `peer_ticket_rx` seam (`lib.rs:906-916`); Settings-style
   surface re-derived from 003/013's UI at slice time.
3. **Discovery.** Gossipsub topic carrying 003/004's sealed-frame protocol
   (crypto slice of that ticket applies verbatim: ed25519→X25519 +
   ChaCha20-Poly1305, type-byte AD); bootstrap strategies
   (mdns-learned addresses → rendezvous → kad) behind the same
   strategy seam 003/004 already ruled modular. Scenario: B rotates, A
   re-learns B's new endpoint over the topic (003/004's revisit case).
4. **Subduction sync frames over libp2p.** The local `Transport` adapter
   (stream-based per Q4); two-peer doc publish/fetch/materialize smoke in
   the shape of `dial_flow_two_peer_gate_admits` (`:2494-2654`). This is
   the real test of the 2026-05-01 bar: a second implementation "capable
   of meeting all the needs of the platform".
5. **(Optional) WAN.** Self-hosted `relay_v2` + `rendezvous` server
   (libp2p ships both as examples/binaries; `hole_punching.rs:47-67`),
   `autonat`/`dcutr` hole punching, cards carrying relayed addresses.

## Design questions for Nick

1. **Experiment shape** — (a) parallel seam: a libp2p swarm alongside the
   iroh `Endpoint` in galvanized-nsh, feature/flag-gated, iroh untouched
   (recommend; modularization follows only if the experiment sticks, per
   the 2026-05-01 direction); (b) libp2p-only mode: the flag swaps the
   transport entirely; (c) the permanent transport abstraction now (the
   2026-05-01 "explicitly modular" design — bigger, and worth its own
   ticket if it's the ask).
2. **Identity mapping** *(privacy-shaped; rules before implementation)* —
   (a) derive the libp2p `identity::Keypair` from the vault's ed25519
   signer seed: one key everywhere, but the `PeerId` becomes a deterministic
   public function of the Keyhive identity — an association-leak surface if
   a PeerId ever travels on public discovery channels (gossipsub sources,
   kad records, rendezvous registrations; the 2025-12-05 README note);
   (b) a fresh persisted ed25519 seed as a second vault-payload field,
   shaped exactly like `endpoint_secret` with the symmetric rotation story
   (recommend — the PeerId stays unlinkable to the Keyhive identity, and
   003/002 item C already established the field-and-rotation pattern);
   (c) ephemeral per-boot keypair (no persistence; weakest reconnect
   semantics, fine for a LAN-limited experiment).
3. **Discovery composition** (the 003/004 revisit vehicle) — (a) gossipsub
   only (sealed frames, addresses from mDNS/rendezvous exchanges); (b) kad
   records as the "DHT style" mechanism (note the publicity of (key,value)
   records — that is the opposite tradeoff from 003/004's sealed frames, and
   any kad slice ships identity-public data); (c) both behind the ruled
   bootstrap-strategy seam (recommend — 003/004: "make this strategy
   modular so we can consider other options").
4. **Subduction-over-libp2p carrier** — (a) `libp2p-stream` generic streams
   wrapped in a local `MessageTransport`/`Connection` adapter (closest to
   today's sender/listener task shape; feasibility grounded above —
   recommend, **INFERRED** pending the hand-off verification at slice-4
   prep); (b) `request-response` per protocol id (maps the `Sync`/`Keyhive`
   arms to two `StreamProtocol`s; different from today's one-stream frame
   pairing semantics); (c) defer this slice — discovery + contacts only,
   revisit later.
5. **WAN reachability** — (a) LAN-only for the experiment (recommend for
   slices 1–3); (b) stand up a self-hosted `relay_v2` + rendezvous node
   (small cloud VM; no N0-equivalent exists); (c) IPFS public bootstrap
   nodes (public identity exposure — against Galvanized's posture; propose
   never, listed for completeness).
6. **Version pin** — keep `libp2p 0.54.1` (already in workspace deps; the
   0.48.0 checkout is reading material only), or bump to the newest
   releases during the experiment (their `SwarmBuilder`/stream APIs differ).
   Recommend 0.54.1 for a first experiment; state the bump criterion later.

## Verification

At filing this is the plan; nothing was built or run this session
(exploration + filing only). Per slice, when implemented:

- `cargo check -p galvanized-nsh` with the libp2p seam enabled (per Q1's
  shape) and with it disabled (the default iroh path builds unchanged
  before anything else runs);
- `cargo fmt` + `cargo clippy -p galvanized-nsh` + `cargo test -p
  galvanized-nsh` — the existing iroh suites (`two_peer_tests`,
  `restart_tests`, materialize tests) must stay green and untouched by the
  seam;
- the headless smokes named per slice (LAN discover→dial→ping; card
  exchange landing a directory record; rotation re-learn over the topic;
  two-peer doc sync over libp2p transport);
- a runtime two-real-peer smoke on one LAN for the LAN slices, mirroring
  003/013's verification posture.
