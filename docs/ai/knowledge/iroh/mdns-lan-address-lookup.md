# mDNS / LAN address lookup for iroh 1.x (LAN dialing)

**Verified:** 2026-12-13, against the pinned `iroh = "=1.5.0"` and
crates.io/docs.rs metadata (by the `iroh-lan-dial` session; informs
003/013).

- **iroh 1.x renamed "discovery" → "address lookup."** The N0 preset
  (`iroh::endpoint::presets::N0`) = Minimal (crypto provider) +
  `PkarrPublisher::n0_dns()` + `PkarrResolver::n0_dns()` +
  `DnsAddressLookup::n0_dns()` (all against n0's `iroh.link`) +
  `relay_mode(default_relay_mode())`. There is also
  `presets::N0DisableRelay` (same lookups, `RelayMode::Disabled`).
  Address lookups are added via `Builder::address_lookup(...)` /
  `endpoint.address_lookup().add(...)` — pluggable.
- **Why NAT'd peers pair relay-only:** pkarr/DNS resolve the *external*
  mapping; on a shared LAN nothing discovers the local addresses, so
  direct QUIC attempts fail and dialing falls back to the relay.
  `Endpoint::watch_addr()` composes the socket's direct IP addrs with
  the home relay, so contact cards (`ConnectionCard.endpoints`) already
  exchange direct addrs — the missing piece is *local discovery*.
- **Official mDNS lookup exists:**
  [`iroh-mdns-address-lookup`](https://crates.io/crates/iroh-mdns-address-lookup)
  0.6.1 (n0-computer, `iroh-address-lookups` repo; deps `iroh ^1.0.0` +
  `swarm-discovery`). Advertises this endpoint's addresses over
  mDNS and answers LAN lookups; `MdnsAddressLookup::builder().build(id)`
  then `endpoint.address_lookup().add(mdns)`, and `mdns.subscribe()`
  streams `DiscoveryEvent::Discovered/Expired`. Publishes direct addrs +
  up to one relay url; `AddrFilter` can prune what is advertised.
- **No `iroh-mdns` crate exists on crates.io** (404); community
  alternatives (`iroh-mdns-sd`, `iroh-mdns-peer-lookup`) are nascent —
  the n0 `…-address-lookup` crate is the mature one (~600k downloads,
  current maintenance as of 2026-10).
