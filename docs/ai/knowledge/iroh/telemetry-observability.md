# Per-connection byte and RTT telemetry (`Connection::stats()`, `noq::PathStats`)

**Learned:** 2026-12-11 · **Updated:** 2026-12-12 (live-verified during the
implementation: closed() overloads, drop-blocked auto-close, per-connection
stats end-to-end, relay onboarding timing)
**Applies to:** iroh 1.5.0 / noq 1.7.0 / iroh-metrics 1.0.2 (workspace pins)
**Confidence:** verified (source-read against the pinned iroh 1.5.0 in the
2026-12-10 investigation; the 2026-12-12 additions read against
`~/.cargo/registry` sources for those pins AND exercised live by
`galvanized-nsh::sync::two_peer_tests`' relay-gated runs) — except the
relay-timing item, marked observed (environment-dependent).
**Sources:**
[`docs/ai/tickets/002-subduction-keyhive-exploration/010-iroh-bandwidth-telemetry.md`](../../../tickets/002-subduction-keyhive-exploration/010-iroh-bandwidth-telemetry.md)
("Findings" section, docs-verified) · `DECISIONS.md` 2026-12-10 (telemetry
rulings) · the `ConnTracker` implementation (`crates/galvanized-nsh/src/conn_telemetry.rs`)
and its two-peer smoke (2026-12-12) · iroh 1.5.0 sources
(`src/endpoint/connection.rs`, `src/socket/metrics.rs`,
`src/socket/remote_map/remote_state/path_watcher.rs`).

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

## Verified live while wiring the tracker (2026-12-12)

- **`closed()` has two shapes — don't confuse them.** On a `Connection`
  clone: `pub async fn closed(&self) -> ConnectionError` — it resolves with
  the close reason (including `ConnectionError::LocallyClosed` and
  `ApplicationClosed`, which are routine) once the connection ends
  (connection.rs:943). The `Option<Closed>` future with the "does not keep
  the connection alive / weak handle" docs belongs to
  `WeakConnectionHandle::closed()` (connection.rs:1352).
- **A registry that holds a `Connection` clone delays implicit closes.**
  Dropping every reference auto-closes a connection with error code 0
  (Connection docs on `Connection`), so a registry that keeps its own
  clone for polling blocks that path for ended protocol exchanges until
  the QUIC idle timeout. Observed: a contacts exchange ended via handle
  drops kept its `closed()` future pending ~30 s. Explicit
  `connection.close(code, reason)` (we call it in the responder when the
  card exchange completes) or a peer's close record resolve promptly.
- **Path shape for the direct/relay split:** `Connection::paths()` yields
  a `PathList` of `Path`s, each with `is_ip()` / `is_relay()` /
  `is_selected()`, `stats() -> PathStats` (`rtt`, `bandwidth_estimate`,
  `cwnd`, `current_mtu`, `lost_bytes`, path-scoped `udp_tx`/`udp_rx`) —
  all synchronous reads, safe under a registry lock (never across an
  `.await` in the sampler).
- **End-to-end shape re-confirmed by the two-peer smoke:** per-connection
  stats keyed (remote endpoint id, ALPN) show the dialing side's nonzero
  `udp_tx.bytes` and the serving side's nonzero `udp_rx.bytes` for the
  same protocol, rows attributable to the handshaked identity, and
  tracker totals at or below `Endpoint::metrics().socket` counters
  (`send_ipv4 + send_ipv6 + send_relay`, `recv_data_*`) — the natural
  debug invariant, tested explicitly.
- **Relay onboarding timing (observed, environment-dependent):** on this
  run's cold network, fresh N0-relay endpoints took ~30–45 s to come
  online once bound, longer than one dial attempt's own ~30 s timeout —
  a single-shot dial right after two fresh endpoints' binds can lose that
  race (also visible in the pre-existing
  `dial_flow_two_peer_gate_admits`). Retrying the dial past the first
  attempt succeeds immediately once the relay links.

## Ruled readout (recorded in DECISIONS, 2026-12-10)

Per-contact rows with rates + totals; wire-bytes per connection keyed by
ALPN (coincides with per-connection stats); a 1 s tick with a 60-sample
sparkline; scope `galvanized-nsh` only. Everything is strictly **on-device**
— counters are read from in-process handles; nothing sends bytes anywhere.
Any off-device export is a separate, security-shaped decision.
