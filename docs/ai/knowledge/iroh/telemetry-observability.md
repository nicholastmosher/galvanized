# Per-connection byte and RTT telemetry (`Connection::stats()`, `noq::PathStats`)

**Learned:** 2026-12-11 · **Updated:** —
**Applies to:** iroh 1.5.0 / noq 1.7.0 / iroh-metrics 1.0.2 (workspace pins)
**Confidence:** relayed — adopted from the cited investigation, whose claims
were docs-verified against exactly these pinned versions on 2026-12-10; not
re-run this session.
**Sources:**
[`docs/ai/tickets/002-subduction-keyhive-exploration/010-iroh-bandwidth-telemetry.md`](../../../tickets/002-subduction-keyhive-exploration/010-iroh-bandwidth-telemetry.md)
("Findings" section, docs-verified) · `DECISIONS.md` 2026-12-10 (telemetry
rulings) · docs.rs for the pinned versions.

## What iroh 1.5.0 exposes

- **Per-connection QUIC stats:** `iroh::endpoint::Connection::stats()` →
  `noq::ConnectionStats`, with `udp_tx` / `udp_rx` carrying true wire bytes
  summed across all paths, past paths included.
- **Latency per path:** `Connection::rtt(path_id)`; obtain paths via the
  `Connection::paths()` snapshot, or the `paths_stream()` / `path_events()`
  streams (`PathEvent`). The RTT is QUIC's continuously-updated estimate
  from real traffic; it goes stale when the path idles.
- **Granularity for free:** each app protocol runs as its own QUIC
  connection on its own ALPN, so **per-connection stats ≈
  per-protocol-per-peer**. Our live endpoint speaks exactly two ALPNs:
  `subduction_iroh::ALPN` (sync) and `galvanized/contacts/0` (cards /
  endpoint lines); iroh-gossip discovery (ticket
  `003-nsh-ui-flows/004`) is designed but not yet wired.
- **Endpoint-global counters:** `iroh::metrics` is a **default** feature
  (the workspace does not trim iroh features), so iroh's in-process metrics
  are available; iroh can feed OpenTelemetry/Prometheus.
- **What is *not* there:** no `Endpoint::connections()` enumeration
  (checked against the full `Endpoint` impl surface) — connection handles
  must be tracked by our code where they are created/accepted.

## Ruled readout (recorded in DECISIONS, 2026-12-10)

Per-contact rows with rates + totals; wire-bytes per connection keyed by
ALPN (coincides with per-connection stats); a 1 s tick with a 60-sample
sparkline; scope `galvanized-nsh` only. Everything is strictly **on-device**
— counters are read from in-process handles; nothing sends bytes anywhere.
Any off-device export is a separate, security-shaped decision.
