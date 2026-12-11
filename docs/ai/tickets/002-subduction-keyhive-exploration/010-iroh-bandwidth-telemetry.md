# 010 — Iroh bandwidth telemetry: per-protocol, per-peer bytes readable on-device

**Status:** DRAFT — awaits Nick's review. Shaped from an API investigation
(2026-12-10) of the exact versions in our `Cargo.lock` (`iroh` 1.5.0,
`iroh-metrics` 1.0.2, `noq` 1.7.0); every API claim below was checked
against the published docs for those versions, not from memory.
**Depends on:** 003 (the Iroh `Endpoint` + `SubductionHandler` substrate —
landed). Blocks nothing yet; a UI-surface follow-up may be filed into
`003-nsh-ui-flows` after Q1 is ruled.

## Why

Nick wants to measure the bandwidth Galvanized's protocols are using over
Iroh, readable **on-device in near-real-time**. Today the tree has **no
byte accounting anywhere** (searched 2026-12-10: no `Connection::stats()`
or `Endpoint::metrics()` usage in any crate, and `subduction_iroh` /
`sedimentree_core` carry only storage-level stats — trees, commits,
fragments, redb files — never transport bytes).

The live substrate is one Iroh endpoint composed of exactly two app
protocols: `subduction_iroh::ALPN` (sync) and `galvanized/contacts/0`
(cards/endpoint lines), plus iroh-gossip discovery being designed
(003-nsh-ui-flows/004, DRAFT). As multi-peer usage grows toward the relay
(Nick's smokes already run 2–4 peers), there is currently no way to answer
"how much are we pushing to the N0 relay, to peer X, for SUK grants vs
document sync".

**Privacy posture, said up front:** this ticket is
privacy-adjacent in one direction only — telemetry could leak associations
off-device. Everything scoped below is **strictly on-device**: counters are
read from our own in-process connection handles and iroh's in-process
metrics; nothing here sends any byte anywhere. Any future off-device
export (OpenTelemetry/Prometheus — iroh can feed both) is a separate,
security-shaped decision that does not ride this ticket.
Also note what these numbers *are*: wire-level bytes (see Q2), so they
count ciphertext and QUIC overhead, never plaintext content.

## Current state (anchors — re-derive before leaning on)

All re-derived against the default worktree, 2026-12-10.

- `crates/galvanized-nsh/src/sync.rs:753-763` — `SyncHandle::create` binds
  the endpoint: `Endpoint::builder(N0).secret_key(secret_key).bind()`
  ("sync: creating Iroh endpoint").
- `sync.rs:811-825` — `endpoint.set_alpns(vec![subduction_iroh::ALPN,
  crate::contacts::ALPN])`, then the composite accept loop
  routed by ALPN.
- `sync.rs:912-920` — `SyncHandle::dial` — the outbound dial path every
  bookkeeping wrapper funnels through.
- `sync.rs:541-551` — `SubductionHandler::accept` — inbound sync
  connections.
- `sync.rs:1425-1449` — `handle_incoming` — reads the negotiated ALPN and
  routes contacts (`contacts.on_accepting`) vs subduction.
- `crates/galvanized-nsh/src/contacts.rs:36-40` — `pub const ALPN: &[u8] =
  b"galvanized/contacts/0"`; `contacts.rs:65-75` `CardResponder::accept`;
  `contacts.rs:149-150` — the outbound `exchange` dial
  (`endpoint.connect(addr.clone(), ALPN)`).
- `crates/galvanized-nsh/src/ui/mod.rs:2178-2182` —
  `spawn_dial_and_bookkeep` (unified dial wrapper: paste flow, per-contact
  redial, session-boot redial), carrying `connected_peers:
  Signal<Vec<String>>` — the existing status bookkeeping a telemetry
  snapshot would parallel.
- `Cargo.toml:56-65` — `iroh = "=1.5.0"` (crates.io, deliberate bump), no
  `default-features = false` anywhere in the workspace → iroh's default
  features apply.
- iroh-gossip is **not yet wired** into the runtime endpoint: the dep sits
  in `galvanized-nsh` for 003-nsh-ui-flows/004's ruled design; only legacy
  `crates/unused_misc/` demos use it.

## Findings — what exists already (iroh 1.5.0 / noq 1.7.0, docs-verified)

Two API layers, both available **today** with the current pin and no
dependency changes:

**A. Endpoint-global counters — `iroh::metrics`.** The `metrics`
feature is one of iroh's DEFAULT features and we do not trim features, so
`Endpoint::metrics() -> &EndpointMetrics` is already compiled in
(`EndpointMetrics { socket: Arc<SocketMetrics>, net_report, address_lookup }`).
`SocketMetrics` carries wire byte counters per transport direction:
`send_ipv4` / `send_ipv6` / `send_relay` (bytes sent), `recv_data_ipv4` /
`recv_data_ipv6` / `recv_data_relay` / `recv_data_custom` (bytes
received), plus connection/path counters (`num_conns_opened/closed`,
`relay_conns_*`, `holepunch_attempts`). Counters are atomics (`.get()`).
This answers "total bytes up/down; how much went via relay vs direct"
with near-zero code. Limitation: endpoint-wide only — **no per-peer or
per-protocol attribution**.

**B. Per-connection QUIC stats — `iroh::endpoint::Connection::stats() ->
noq::ConnectionStats`.** `ConnectionStats { udp_tx: UdpStats, udp_rx:
UdpStats, frame_tx, frame_rx, sent_bytes, lost_bytes, … }`, where
`UdpStats { datagrams, bytes, ios }` — bytes inside UDP datagrams, i.e.
true wire bytes summed across all paths, past paths included. Adjacent
APIs: `Connection::rtt(path_id)`, `Connection::paths()` (snapshot),
`paths_stream()` / `path_events()` — the `PathEvent` stream yields a final
per-path stat block on close, giving direct-vs-relay lifetime accounting
without poll drift. Because each app protocol is its own QUIC connection
on its own ALPN, **per-connection stats ≈ per-protocol-per-peer** —
exactly the granularity sought. Limitation: iroh exposes **no
`Endpoint::connections()` enumeration** (checked the full `Endpoint` impl
list); whoever holds a `Connection` clone is the only one who can poll it,
so we must register connections at our own accept/dial sites (four of
them, listed above; gossip's accept side must be captured too once it
lands).

**Not found / does not exist:** per-protocol or per-message counters in
iroh itself; any byte accounting in `subduction_iroh`; prior art in this
tree to copy. Optional iroh plumbing (verified, deliberately NOT part of
this ticket): `iroh_metrics::Registry::register_all` +
`MetricsServer::spawn` serves OpenMetrics over HTTP, and `MetricsGroupSet::
iter()` collects a name→value map — candidate paths if Nick ever wants
export, each carrying the privacy decision above.

## Mechanism (scoped)

1. **`ConnTracker`** (in `galvanized-nsh`, beside sync/contacts): a
   registry of live `Connection` clones keyed by (remote `EndpointId`,
   ALPN), fed from the four sites above — `SyncHandle::dial`,
   `SubductionHandler::accept`, `handle_incoming`→contacts accept,
   `contacts::exchange` — and dropping entries when the connection's
   `closed()` resolves.
2. **Sampler**: a cadence task (baseline 1 s, INFERRED — Q3) polls every
   tracked connection's `stats()`, diffs against the previous sample →
   per-(peer, protocol) rates (bytes/s up and down) plus cumulative wire
   totals; publish a snapshot the UI can watch in the same shape as the
   existing `connected_peers` bookkeeping. Cheap per tick — `stats()` is a
   handful of atomic reads, no allocation in iroh for it.
3. **Readout**: near-real-time surface. Smallest shape: a totals row plus
   a per-contact traffic line on the existing contacts pages. Bigger
   shape: a dedicated diagnostics/statistics tab (Q1; could live in
   003-nsh-ui-flows).
4. **Sanity cross-check**: tracker totals must stay ≤ the
   `Endpoint::metrics().socket` counters (A) — a natural invariant and a
   debug assertion.
5. **No new dependencies, no iroh bump, no off-device byte.** Legacy
   endpoints (`plugin-p2p`, `plugin-form`, `plugin-galvanized::Vault`
   profiles) stay out of scope per Q4.

## Design questions for Nick

1. **Readout surface** — per-contact rows + totals only, a dedicated
   diagnostics tab, or both? The mechanism lands here in arc 002 either
   way; the surface could be its own ticket in `003-nsh-ui-flows`.
2. **Which numbers** — wire-bytes (rate + cumulative) is what this
   mechanism gives naturally, honestly labelled as ciphertext+overhead.
   App-payload semantics (e.g. "sync payloads vs handshake vs gossip")
   would need counting in our framing paths — more code, and E2EE would
   then show plaintext-vs-ciphertext distinctly. Baseline proposal: wire
   bytes only; app-layer attribution becomes a follow-up if wanted.
3. **Sampling cadence & history** — 1 s tick with last-sample-only is the
   near-real-time baseline; a small ring per peer (e.g. 60 samples) buys a
   sparkline. Keep or drop the ring?
4. **Scope confirmation** — INFERRED the legacy per-plugin/vault-era
   endpoints are dormant since gzed's boot moved to the galvanized-nsh
   substrate; telemetrizing them would be dead wiring. Confirm exclusion.

## Verification

- `cargo fmt`, `cargo clippy -p galvanized-nsh`, `cargo test -p
  galvanized-nsh` — tracker tests: register → sample → diff → close-drop;
  cross-check invariant vs `SocketMetrics`.
- Headless two-endpoint smoke (pattern exists:
  `dial_flow_two_peer_gate_admits`, `sync.rs` — `#[ignore]`-gated on the
  real relay, run explicitly): drive a card exchange or fetch, assert the
  serving side sees nonzero `udp_rx.bytes` for the right (peer, ALPN) key
  and the dialing side sees nonzero `udp_tx.bytes`.
- Runtime: Nick's two-peer smoke with per-peer data dirs; after a typed
  change + refetch, the readout concentrates on the subduction-ALPN row
  and totals sit below `SocketMetrics`; numbers spot-checked against OS
  traffic while a document transfers. Light/dark screenshots if a UI
  surface ships.
- Off-device audit: the diff introduces no send/upload calls; nothing
  leaves the process because of this feature.
