# iroh (with noq)

**What:** n0's p2p transport stack (QUIC-based) — galvanized's sync and
contacts substrate; endpoints are composed of per-protocol ALPNs and
connections carry our app protocols.
**Versions in use (workspace pins, 2026-12-10):** `iroh` =1.5.0,
`iroh-metrics` 1.0.2, `noq` 1.7.0.
**Canonical docs:** <https://docs.rs/iroh/1.5.0/iroh/> ·
<https://docs.rs/noq/1.7.0/noq/>
**Notes:**

- [telemetry-observability.md](telemetry-observability.md) — per-connection
  byte/RTT telemetry APIs (`Connection::stats()`, `noq::PathStats.rtt`),
  the why (one QUIC connection per ALPN ≈ per-protocol-per-peer), what
  iroh 1.5.0 does *not* expose, the two `closed()` shapes, and the
  drop-blocked auto-close wrinkle a polling registry hits; live-verified
  against the pinned versions by the 2026-12-12 `ConnTracker` work.
- [mdns-lan-address-lookup.md](mdns-lan-address-lookup.md) — iroh 1.x's
  "discovery"→"address lookup" rename, what the `N0` preset actually
  bundles (why NAT'd peers pair relay-only), and the official
  `iroh-mdns-address-lookup` crate for LAN dialing; informs 003/013.
