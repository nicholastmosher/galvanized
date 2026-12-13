# 013 — Iroh LAN dialing via mDNS address lookup

**Status:** DECIDED (Nick ruled all 4 design questions 2026-12-13 — recorded inline; ready to pick up. Awaiting landing on main)

> **Implementation note (2026-12-13, same day).** Nick picked the ticket up;
> implemented in the `iroh-lan-dial` workspace. Two contract notes vs. the
> written plan: (a) the mDNS opt-in is persisted in the vault payload
> (`lan_discovery: bool`, serde default false) with a Settings toggle;
> (b) iroh's lookup registry can ADD services at runtime but not remove
> them (and clearing it would drop the n0 pkarr/DNS trio whose publishers
> need the endpoint secret at bind time), so turning discovery OFF takes
> effect at the next launch — attached immediately on ON, mirroring the
> address-rotation UX. Verified: workspace suites green; the new live
> `lan_dial_by_discovered_endpoint_id` test (run with `--ignored` on a real
> LAN) discovered the peer over mDNS and dialed a direct `network_path=Ip`
> connection. Pending: Nick's hand verification of the Settings UI.
>
> One caveat discovered while validating: `cargo check --workspace` fails in
> `crates/plugin-p2p` (E0283 in v1.rs), reproduced at the base commit
> (yykypnwm) — pre-existing, untouched here.
**Depends on:** 003 (one ticket: combined contact/connection flow + first-class contacts + endpoint identity)
**Blocks:** —

> **Numbering note (2026-12-13).** This ticket was drafted as `012` while a
> concurrent fleet session landed a different `012`
> (`012-nsh-base-component-adoption.md`) into this arc mid-flight. Per the
> folder convention (next free number wins), this ticket renumbers to `013`
> before landing.

## Why

Today Galvanized's Iroh connections pair only through the n0 Iroh relay:
two peers on the same Wi-Fi still route every packet through the relay,
adding latency and a hard external dependency. Nick wants peers to dial
each other directly over a LAN.

Root cause of the relay-only pairing is in how the endpoint is built
(`crates/galvanized-nsh/src/sync.rs:788`,
`Endpoint::builder(N0).secret_key(secret_key).bind()`). The `N0`
preset (`iroh` 1.5.0, `endpoint/presets.rs`) bundles exactly:

- a `PkarrPublisher` + `PkarrResolver` + `DnsAddressLookup` against the
  n0 `iroh.link` DNS server (publishes/resolves the endpoint's
  addresses, keyed by endpoint id), and
- `relay_mode(default_relay_mode())` — a n0 home relay.

On a NAT'd LAN, the pkarr/DNS lookup hands each peer the other's
*external* NAT mapping, so direct QUIC paths fail and both sides fall
back to the relay. Nothing on the endpoint discovers local-network
peers today.

Two facts make this cheap to fix:

1. **iroh 1.5 renamed its discovery system "address lookup" and made it
   pluggable.** Builder methods: `.address_lookup(...)` — an address
   lookup is anything implementing the address-lookup trait.
2. **n0 publishes an official mDNS address lookup**:
   [`iroh-mdns-address-lookup`](https://crates.io/crates/iroh-mdns-address-lookup)
   0.6.1 (n0-computer, 2026-10-20, ~600k downloads; declared dep
   `iroh ^1.0.0` so it is compatible with our `= 1.5.0` pin). It
   advertises this endpoint's addresses over mDNS (`swarm-discovery`
   crate) and answers lookups for other endpoints on the LAN — "no
   relay or outside internet needed" (its docs).

## Current state (anchors — re-derive before leaning on)

- `crates/galvanized-nsh/src/sync.rs:788` — the sync engine's endpoint:
  `Endpoint::builder(N0).secret_key(secret_key).bind().await?`. Relay
  online is deliberately *not* a boot gate (see the comment at ~793).
- `crates/galvanized-nsh/src/sync.rs:1496` — `endpoint_addr_of` uses
  `endpoint.watch_addr()`, which composes the socket's direct IP addrs
  with the home relay (`iroh-1.5.0/src/endpoint.rs:1287`).
- `crates/galvanized-nsh/src/contacts.rs:143` — our contact card's
  endpoint line carries `endpoint_addr_of(&self.endpoint)`: tickets
  already exchange direct IP addrs alongside the relay URL.
- `crates/galvanized-nsh/src/ui/mod.rs:2489` — paste flow parses the
  ticket as a `ConnectionCard`; `crates/galvanized-nsh/src/lib.rs:638`
  — boot warm redial of stored cards.
- `crates/galvanized-nsh/src/sync.rs:980` — `dial()` calls
  `client::connect(&self.endpoint, addr, ...)` with an `EndpointAddr`;
  address resolution for an id-only address goes through the
  endpoint's configured address lookups. INFERRED: no dial-path change
  is needed — a lookup that resolves LAN peers makes existing dials
  go direct.
- Other `Endpoint::builder(N0)` call sites exist outside galvanized-nsh
  (`crates/plugin-p2p/src/lib.rs:33`, `crates/plugin-p2p/src/actor/mod.rs:167`,
  `crates/plugin-galvanized/src/domain/vault.rs:223/490`,
  `crates/galvanized-nsh/src/shares.rs:751` — test helper). Scope this
  ticket to the galvanized-nsh sync endpoint; others only mirror the
  change if they are live surfaces.
- `Cargo.toml:58-61` — workspace iroh pins (`iroh = "=1.5.0"`).

## Implementation plan

1. **Add the dependency** (workspace level):
   `iroh-mdns-address-lookup = "0.6"` in `[workspace.dependencies]`,
   `galvanized-nsh` inherits it. No iroh version change; the crate is
   small (~800 lines, `swarm-discovery` underneath).
2. **Wire the lookup on the sync endpoint** at
   `crates/galvanized-nsh/src/sync.rs:788`:
   keep the `N0` preset (relay stays — it is the fallback when peers
   are off-LAN) and add the mDNS lookup, per the crate's docs:
   ```rust
   let endpoint = Endpoint::builder(N0).secret_key(secret_key);
   // mDNS advertisement is OPT-IN (ruled 2026-12-13): only attach the
   // lookup when the user has enabled LAN discovery in Settings.
   if lan_discovery_enabled {
       let mdns = iroh_mdns_address_lookup::MdnsAddressLookup::builder()
           .build(endpoint_id)  // id available pre-bind
           .map_err(...)?;
       endpoint.address_lookup().map_err(...)?.add(mdns.clone());
   }
   let endpoint = endpoint.bind().await?;
   ```
   (Exact ordering verified against the crate docs; the builder allows
   adding lookups before bind — confirm at implementation time.)
   **Gated per platform** (ruled 2026-12-13): feature/cfg-gate so the
   lookup attaches only where mDNS is available (desktop); the web
   target and platforms where multicast is unavailable see the setting
   disabled/absent.
3. **LAN-aware UI (small, IN SCOPE — ruled 2026-12-13):** `mdns.subscribe()` yields
   `DiscoveryEvent::Discovered/Expired` with the discovered
   `EndpointAddr`. Expose a "peers on this network" list in the
   Contacts tab — a local peer not in the directory can be dialed by
   tap, which naturally enters the existing one-ticket/consent flow.
   Keep this minimal; the dial machinery (003/003) is unchanged. The
   opt-in setting (item 2) lives in Settings; when off, the LAN-peers
   list is hidden too.
4. **Log a path annotation:** our `ConnTracker` telemetry can record
   whether a connection's remote addr is LAN-local vs relay, so we can
   *see* LAN pairing working (reuse the per-connection remote addr;
   compare against discovered mDNS endpoints).

## Design questions for Nick

Ruled by Nick in chat, 2026-12-13:

1. **Keep the relay at all?** — **RULED: yes.** Relay stays as fallback;
   it costs nothing when unused and keeps off-LAN contacts working. The
   LAN-only `presets::N0DisableRelay` mode is not used.
2. **mDNS privacy.** — **RULED: opt-in, not on by default.** The mDNS
   advertisement attaches only when the user enables LAN discovery in
   Settings; off by default. (This answers the enumerated-presence
   concern: nothing is broadcast until opted in.)
3. **Scope of the "peers on this network" UI** — **RULED: in this
   ticket.**
4. **Platform envelope** — **RULED: gated per platform is fine.** The
   lookup is feature/cfg-gated to desktop platforms; web stays without
   it.

## Verification

- `cargo test -p galvanized-nsh` green (existing dial/contacts suites,
  e.g. `dial_flow_two_peer_gate_admits`, must stay green — tests now
  bind with the mDNS lookup added; check for port/multicast conflicts
  in CI).
- Manual two-instance smoke on one LAN with the relay's URL made
  unreachable (or relay disabled): paste-ticket dial between the two
  instances pairs *directly* — verify via connection remote addr in the
  `ConnTracker` readout / tracing logs, not just "connected".
- Light+dark screenshots of the LAN-peers UI if item 3 is in scope.

---

Filed by the `iroh-lan-dial` fleet session (investigation-only run,
2026-12-13). Investigation sources: `iroh` 1.5.0 sources in
`~/.cargo/registry` (presets, `endpoint_addr.rs`, `endpoint.rs` watch_addr),
crates.io metadata for `iroh-mdns-address-lookup` 0.6.1, docs.rs API page.
