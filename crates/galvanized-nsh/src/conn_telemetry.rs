//! Connection telemetry: wire-level bytes per remote peer and per
//! protocol (ALPN), sampled on-device in near-real-time.
//!
//! The substrate is one Iroh endpoint whose protocols each ride their own
//! QUIC connection, so per-connection QUIC statistics are exactly the
//! per-protocol, per-peer numbers wanted. Iroh exposes no endpoint-wide
//! connection enumeration: whoever holds a `Connection` clone is the only
//! one who can poll it, so the tracker is a registry fed at our own
//! dial/accept sites, and each tracked entry holds a `Connection` clone
//! until the connection ends.
//!
//! Everything here is strictly on-device: counters are read from the
//! process's own connection handles and the endpoint's in-process socket
//! metrics; nothing here sends any byte anywhere. The numbers are wire
//! bytes (ciphertext and QUIC/UDP overhead), never plaintext content.
//!
//! # Publish
//!
//! A 1 s sampler polls every tracked connection, diffs its cumulative
//! byte counters into a one-interval rate, and publishes the refreshed
//! [`TelemetrySnapshot`] through a `tokio::sync::watch` channel; the UI
//! forwards the newest snapshot into a signal and renders from it. A
//! round where nothing changed is not republished.
//!
//! The debug check on every round keeps the tracker's totals at or below
//! the endpoint's socket counters: the tracked connections are a subset
//! of the endpoint's traffic, so a total that exceeded them would mean
//! attribution the endpoint never moved.

use std::collections::btree_map::Entry as Slot;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use iroh::endpoint::Connection;
use tokio::sync::watch;

/// How often the sampler polls each tracked connection and publishes the
/// refreshed readout.
pub const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);

/// How many one-interval samples a sparkline ring retains.
pub const SPARK_SAMPLES: usize = 60;

/// A tracked connection's registry key: the remote endpoint's id
/// (lowercase hex of its public key), the connection's ALPN, and the
/// per-connection stable id that keeps a re-dial from inheriting the
/// previous connection's close bookkeeping.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct ConnKey {
    /// The remote's Iroh endpoint id, lowercase hex. One peer holds one
    /// endpoint id until it rotates its endpoint secret.
    pub(crate) peer: String,
    /// The connection's ALPN, UTF-8 (each app protocol rides its own
    /// connection on its own ALPN).
    pub(crate) alpn: String,
    /// The connection's unique id within the endpoint.
    pub(crate) conn: usize,
}

/// One per-(endpoint, ALPN) readout row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AlpnTelemetry {
    /// Cumulative wire bytes sent since this connection was tracked.
    pub sent_bytes: u64,
    /// Cumulative wire bytes received since this connection was tracked.
    pub recv_bytes: u64,
    /// Sent bytes over the last completed sample interval.
    pub up_rate: u64,
    /// Received bytes over the last completed sample interval.
    pub down_rate: u64,
    /// The selected path's round-trip-time estimate. This is QUIC's
    /// continuously-updated estimate from real traffic, not an active echo
    /// ping: it goes stale on an idle connection.
    pub rtt: Option<Duration>,
    /// Round-trip time of a direct IP path, when one exists.
    pub direct_rtt: Option<Duration>,
    /// Round-trip time of the relay path, when one exists.
    pub relay_rtt: Option<Duration>,
    /// The congestion controller's sustainable-bandwidth estimate, bits/s.
    pub bandwidth_estimate: Option<u64>,
    /// Current congestion window, bytes.
    pub cwnd: Option<u64>,
    /// Largest UDP payload the path currently supports.
    pub current_mtu: Option<u16>,
    /// Bytes declared lost on this connection.
    pub lost_bytes: u64,
}

impl AlpnTelemetry {
    /// Fold a second row into the same protocol slot (two simultaneous
    /// connections under one ALPN while a re-dial hands over): byte
    /// counters and rates sum, and the pre-fold row carrying more traffic
    /// owns the path estimates.
    fn fold(&mut self, newer: AlpnTelemetry) {
        let newer_owns_estimates =
            (newer.sent_bytes + newer.recv_bytes) > (self.sent_bytes + self.recv_bytes);
        self.sent_bytes += newer.sent_bytes;
        self.recv_bytes += newer.recv_bytes;
        self.up_rate += newer.up_rate;
        self.down_rate += newer.down_rate;
        self.lost_bytes += newer.lost_bytes;
        if newer_owns_estimates {
            self.rtt = newer.rtt;
            self.direct_rtt = newer.direct_rtt;
            self.relay_rtt = newer.relay_rtt;
            self.bandwidth_estimate = newer.bandwidth_estimate;
            self.cwnd = newer.cwnd;
            self.current_mtu = newer.current_mtu;
        }
    }
}

/// A readout group's live rows plus its sparkline ring.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContactTelemetry {
    /// The per-protocol rows, keyed by ALPN (protocol order).
    pub by_alpn: BTreeMap<String, AlpnTelemetry>,
    /// The sparkline: up to [`SPARK_SAMPLES`] samples of (sent, received)
    /// bytes over one interval each, oldest first.
    pub ring: VecDeque<(u64, u64)>,
}

impl ContactTelemetry {
    /// Cumulative bytes sent across every row.
    #[must_use]
    pub fn total_sent(&self) -> u64 {
        self.by_alpn.values().map(|t| t.sent_bytes).sum()
    }

    /// Cumulative bytes received across every row.
    #[must_use]
    pub fn total_recv(&self) -> u64 {
        self.by_alpn.values().map(|t| t.recv_bytes).sum()
    }

    /// Sent bytes over the last sample interval across every row.
    #[must_use]
    pub fn total_up_rate(&self) -> u64 {
        self.by_alpn.values().map(|t| t.up_rate).sum()
    }

    /// Received bytes over the last sample interval across every row.
    #[must_use]
    pub fn total_down_rate(&self) -> u64 {
        self.by_alpn.values().map(|t| t.down_rate).sum()
    }

    /// The freshest round-trip-time estimate across the rows: the selected
    /// path's first, then a direct path's, then a relay path's.
    #[must_use]
    pub fn any_rtt(&self) -> Option<Duration> {
        self.by_alpn
            .values()
            .find_map(|t| t.rtt)
            .or_else(|| self.by_alpn.values().find_map(|t| t.direct_rtt))
            .or_else(|| self.by_alpn.values().find_map(|t| t.relay_rtt))
    }
}

/// The published readout. Rows whose far side is a known contact group by
/// the contact's identity; rows not yet attributed (a dialer whose card
/// exchange has not registered its identity, or a connection before the
/// exchange does) group by the remote endpoint id until they do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TelemetrySnapshot {
    /// Rows attributed to a known contact: the Keyhive identity (lowercase
    /// hex) → the per-ALPN rows and the sparkline ring.
    pub contacts: BTreeMap<String, ContactTelemetry>,
    /// Rows not attributed to any contact yet: the remote endpoint id
    /// (lowercase hex) → rows. Empty in the steady state.
    pub unknown: BTreeMap<String, ContactTelemetry>,
}

/// A tracked connection's sampler state — plain data, no connection
/// handle, so the state machine is testable without an endpoint.
#[derive(Clone, Debug)]
pub(crate) struct EntryState {
    pub(crate) key: ConnKey,
    /// The other side's Keyhive identity (lowercase hex), set when the
    /// registering site knows it, or later via
    /// [`ConnTracker::set_identity`].
    pub(crate) identity: Option<String>,
    /// Cumulative (sent, received) wire bytes at the previous round, or
    /// `None` until the first round completes: a baseline records totals
    /// without inventing a rate for an unknown-length interval.
    pub(crate) prev: Option<(u64, u64)>,
    /// This entry's sparkline: up to [`SPARK_SAMPLES`] rounds of (sent,
    /// received) bytes each.
    pub(crate) ring: VecDeque<(u64, u64)>,
    /// The row this entry publishes: refreshed by every round; the state
    /// published between rounds (an entry leaving the registry) reports
    /// its last-known values.
    pub(crate) row: AlpnTelemetry,
}

/// One tracked connection: the handle it is polled with, plus its
/// sampler state.
struct Tracked {
    connection: Connection,
    state: EntryState,
}

/// Which readout group an entry aggregates into.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum GroupKey {
    /// Attributed: the contact's identity, lowercase hex.
    Contact(String),
    /// Not yet attributed: the remote endpoint id, lowercase hex.
    Unknown(String),
}

/// The connection registry and its sampler.
///
/// Registrations come from the dial/accept sites; the sampler task (see
/// [`ConnTracker::run_sampler`]) polls, diffs, aggregates and publishes.
pub struct ConnTracker {
    entries: Mutex<HashMap<ConnKey, Tracked>>,
    tx: Mutex<watch::Sender<TelemetrySnapshot>>,
    /// The endpoint's socket-level byte counters, for the debug invariant.
    socket: Option<Arc<iroh::metrics::SocketMetrics>>,
}

impl std::fmt::Debug for ConnTracker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnTracker")
            .field("entries", &self.entries.lock().expect("poisoned").len())
            .finish_non_exhaustive()
    }
}

impl ConnTracker {
    /// A tracker publishing to a fresh watch channel. When `socket` is
    /// given (the endpoint's `metrics().socket`), every sample round is
    /// cross-checked against it in debug builds.
    pub(crate) fn new(socket: Option<Arc<iroh::metrics::SocketMetrics>>) -> Self {
        let (tx, _) = watch::channel(TelemetrySnapshot::default());
        Self {
            entries: Mutex::new(HashMap::new()),
            tx: Mutex::new(tx),
            socket,
        }
    }

    /// The live-readout channel: the UI forwards the newest snapshot into
    /// its signal from here.
    pub(crate) fn watch(&self) -> watch::Receiver<TelemetrySnapshot> {
        self.tx.lock().expect("poisoned").subscribe()
    }

    /// Track `connection` under its (remote endpoint id, `alpn`) key, with
    /// `identity` when the registering site already knows the other
    /// side's Keyhive identity (every subduction handshake verifies it; a
    /// contacts exchange learns it only after the card registration).
    /// Called from the dial/accept sites: safe from any task, never
    /// across an `.await`.
    pub(crate) fn register(
        self: &Arc<Self>,
        connection: Connection,
        alpn: &[u8],
        identity: Option<String>,
    ) {
        let key = ConnKey {
            peer: hex::encode(connection.remote_id().as_bytes()),
            alpn: String::from_utf8_lossy(alpn).to_string(),
            conn: connection.stable_id(),
        };
        if self
            .entries
            .lock()
            .expect("poisoned")
            .insert(
                key.clone(),
                Tracked {
                    connection: connection.clone(),
                    state: EntryState {
                        key: key.clone(),
                        identity,
                        prev: None,
                        ring: VecDeque::new(),
                        row: AlpnTelemetry::default(),
                    },
                },
            )
            .is_some()
        {
            tracing::debug!(conn = ?key, "telemetry: re-registered a live connection key");
        }
        // The registry's own clone keeps the connection alive until the
        // close record arrives, so the wait fires with the close reason —
        // and then this entry leaves the registry, not one poll later. The
        // key carries the stable id, so a re-dial's fresh entry is not
        // removed by the previous connection's close bookkeeping.
        let weak = Arc::downgrade(self);
        tokio::spawn(async move {
            let ended = connection.closed().await;
            if let Some(tracker) = weak.upgrade() {
                tracker.remove(&key);
                tracing::debug!(conn = ?key, %ended, "telemetry: entry ended");
            }
        });
    }

    /// Attribute every connection of `endpoint` (the remote's endpoint
    /// id, lowercase hex) with `identity` (the Keyhive identity,
    /// lowercase hex). Called after a contacts exchange registers the
    /// dialed side's card, so the peer's rows (sync + contacts ALPN) join
    /// the contact's readout.
    pub(crate) fn set_identity(&self, endpoint: &str, identity: &str) {
        let mut matched = 0usize;
        {
            let mut entries = self.entries.lock().expect("poisoned");
            for (key, tracked) in entries.iter_mut() {
                if key.peer == endpoint {
                    tracked.state.identity = Some(identity.to_string());
                    matched += 1;
                }
            }
        }
        if matched > 0 {
            self.publish_state();
        }
        tracing::debug!(
            endpoint,
            identity,
            rows = matched,
            "telemetry: rows attributed to a contact"
        );
    }

    /// Drop one entry and republish, so its row leaves the readout on the
    /// close record rather than a poll later.
    fn remove(&self, key: &ConnKey) {
        if self.entries.lock().expect("poisoned").remove(key).is_some() {
            self.publish_state();
        }
    }

    /// Publish the entries' current (unpolled) state.
    fn publish_state(&self) {
        self.publish(self.snapshot_current());
    }

    fn publish(&self, snapshot: TelemetrySnapshot) {
        let tx = self.tx.lock().expect("poisoned");
        tx.send_if_modified(|current| {
            if *current == snapshot {
                false
            } else {
                *current = snapshot;
                true
            }
        });
    }

    /// The sampler loop: one round per [`SAMPLE_INTERVAL`], publishing the
    /// refreshed readout. Runs on the sync runtime for the process
    /// lifetime, like the accept loop.
    pub(crate) async fn run_sampler(self: Arc<Self>) {
        let mut tick = tokio::time::interval(SAMPLE_INTERVAL);
        // The first tick fires immediately: a connection registered while
        // this task starts is sampled promptly, and its first round is a
        // rateless baseline.
        tick.tick().await;
        loop {
            tick.tick().await;
            let snapshot = {
                let mut entries = self.entries.lock().expect("poisoned");
                for tracked in entries.values_mut() {
                    let sample = poll(&tracked.connection);
                    advance_state(&mut tracked.state, &sample);
                }
                let states: Vec<EntryState> = entries
                    .values()
                    .map(|tracked| tracked.state.clone())
                    .collect();
                let snapshot = aggregate(&states);
                self.assert_below_socket(&snapshot);
                snapshot
            };
            self.publish(snapshot);
        }
    }

    /// The published shape of the entries' current (unpolled) state.
    fn snapshot_current(&self) -> TelemetrySnapshot {
        let entries = self.entries.lock().expect("poisoned");
        let states: Vec<EntryState> = entries
            .values()
            .map(|tracked| tracked.state.clone())
            .collect();
        aggregate(&states)
    }

    /// The debug invariant: every tracker total stays at or below the
    /// endpoint socket counters it accumulates from (the tracked
    /// connections are a subset of the endpoint's traffic, and the socket
    /// counters carry whole wire sizes while `udp_tx`/`udp_rx` count
    /// inside-datagram bytes). Debug builds only: a violation means a
    /// bookkeeping bug, not a traffic number.
    pub(crate) fn assert_below_socket(&self, snapshot: &TelemetrySnapshot) {
        let Some(socket) = &self.socket else {
            return;
        };
        let socket_sent = socket.send_ipv4.get() + socket.send_ipv6.get() + socket.send_relay.get();
        let socket_recv = socket.recv_data_ipv4.get()
            + socket.recv_data_ipv6.get()
            + socket.recv_data_relay.get()
            + socket.recv_data_custom.get();
        let mut tracked_sent = 0u64;
        let mut tracked_recv = 0u64;
        for rows in snapshot.contacts.values().chain(snapshot.unknown.values()) {
            tracked_sent += rows.total_sent();
            tracked_recv += rows.total_recv();
        }
        assert!(
            tracked_sent <= socket_sent && tracked_recv <= socket_recv,
            "connection telemetry exceeds the endpoint socket counters: \
             tracked {tracked_sent} sent / {tracked_recv} received, \
             socket {socket_sent} sent / {socket_recv} received",
        );
    }
}

/// One connection's poll result: the wire totals and the path estimates.
#[derive(Clone, Debug, Default)]
pub(crate) struct Sample {
    /// Cumulative bytes inside sent UDP datagrams, across every path
    /// (past paths included).
    pub(crate) sent: u64,
    /// Cumulative bytes inside received UDP datagrams.
    pub(crate) recv: u64,
    pub(crate) rtt: Option<Duration>,
    pub(crate) direct_rtt: Option<Duration>,
    pub(crate) relay_rtt: Option<Duration>,
    pub(crate) bandwidth_estimate: Option<u64>,
    pub(crate) cwnd: Option<u64>,
    pub(crate) current_mtu: Option<u16>,
    pub(crate) lost: u64,
}

impl Sample {
    pub(crate) fn into_row(self, up_rate: u64, down_rate: u64) -> AlpnTelemetry {
        AlpnTelemetry {
            sent_bytes: self.sent,
            recv_bytes: self.recv,
            up_rate,
            down_rate,
            rtt: self.rtt,
            direct_rtt: self.direct_rtt,
            relay_rtt: self.relay_rtt,
            bandwidth_estimate: self.bandwidth_estimate,
            cwnd: self.cwnd,
            current_mtu: self.current_mtu,
            lost_bytes: self.lost,
        }
    }
}

/// Poll one live connection for its current sample.
fn poll(connection: &Connection) -> Sample {
    let stats = connection.stats();
    let mut sample = Sample {
        sent: stats.udp_tx.bytes,
        recv: stats.udp_rx.bytes,
        lost: stats.lost_bytes,
        rtt: None,
        direct_rtt: None,
        relay_rtt: None,
        bandwidth_estimate: None,
        cwnd: None,
        current_mtu: None,
    };
    // The selected path's estimate is the connection's live latency; the
    // direct/relay split shows holepunching state.
    for path in connection.paths().iter() {
        let path_stats = path.stats();
        if path.is_selected() {
            sample.rtt = Some(path_stats.rtt);
            sample.bandwidth_estimate = path_stats.bandwidth_estimate;
            sample.cwnd = Some(path_stats.cwnd);
            sample.current_mtu = Some(path_stats.current_mtu);
        }
        if path.is_ip() && sample.direct_rtt.is_none() {
            sample.direct_rtt = Some(path_stats.rtt);
        }
        if path.is_relay() {
            sample.relay_rtt = Some(path_stats.rtt);
        }
    }
    sample
}

/// Fold one poll into an entry's sampler state: the rate is the counter
/// diff, the ring carries the round, and the published row refreshes.
pub(crate) fn advance_state(state: &mut EntryState, sample: &Sample) {
    let (up, down) = match state.prev {
        None => (0, 0),
        Some((prev_sent, prev_recv)) => (
            sample.sent.saturating_sub(prev_sent),
            sample.recv.saturating_sub(prev_recv),
        ),
    };
    state.prev = Some((sample.sent, sample.recv));
    push_ring(&mut state.ring, (up, down));
    state.row = sample.clone().into_row(up, down);
}

/// Record one round's (sent, received) bytes in a ring, capped at
/// [`SPARK_SAMPLES`].
pub(crate) fn push_ring(ring: &mut VecDeque<(u64, u64)>, sample: (u64, u64)) {
    ring.push_back(sample);
    while ring.len() > SPARK_SAMPLES {
        ring.pop_front();
    }
}

/// Aggregate entry states into the published readout: rows group by the
/// identity when attributed, otherwise by the remote endpoint id; a
/// group's sparkline ring sums its entries' rings aligned by their most
/// recent sample (an entry with a shorter ring contributes zeros for its
/// missing head).
fn aggregate(states: &[EntryState]) -> TelemetrySnapshot {
    let mut rows: BTreeMap<GroupKey, BTreeMap<String, AlpnTelemetry>> = BTreeMap::new();
    let mut rings: BTreeMap<GroupKey, Vec<&VecDeque<(u64, u64)>>> = BTreeMap::new();
    for state in states {
        let group = match &state.identity {
            Some(identity) => GroupKey::Contact(identity.clone()),
            None => GroupKey::Unknown(state.key.peer.clone()),
        };
        let slot = rows.entry(group.clone()).or_default();
        match slot.entry(state.key.alpn.clone()) {
            Slot::Vacant(vacant) => {
                vacant.insert(state.row.clone());
            }
            Slot::Occupied(mut occupied) => occupied.get_mut().fold(state.row.clone()),
        }
        rings.entry(group).or_default().push(&state.ring);
    }
    let mut snapshot = TelemetrySnapshot::default();
    for (group, by_alpn) in rows {
        let ring = sum_rings_tail_aligned(rings.remove(&group).unwrap_or_default());
        let telemetry = ContactTelemetry { by_alpn, ring };
        match group {
            GroupKey::Contact(id) => {
                snapshot.contacts.insert(id, telemetry);
            }
            GroupKey::Unknown(id) => {
                snapshot.unknown.insert(id, telemetry);
            }
        }
    }
    snapshot
}

/// Sum rings aligned by their most recent sample: the longest ring sets
/// the length; a shorter ring's missing head counts as (0, 0). The result
/// is oldest first, ready for the sparkline.
fn sum_rings_tail_aligned(rings: Vec<&VecDeque<(u64, u64)>>) -> VecDeque<(u64, u64)> {
    let longest = rings.iter().map(|ring| ring.len()).max().unwrap_or(0);
    let mut summed = VecDeque::with_capacity(longest);
    for offset in (0..longest).rev() {
        let sample = rings
            .iter()
            .filter_map(|ring| ring.iter().rev().nth(offset))
            .fold((0u64, 0u64), |sum, item| (sum.0 + item.0, sum.1 + item.1));
        summed.push_back(sample);
    }
    summed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(peer: &str, alpn: &str) -> ConnKey {
        ConnKey {
            peer: peer.to_string(),
            alpn: alpn.to_string(),
            conn: 0,
        }
    }

    fn row(sent: u64, recv: u64, up: u64, down: u64) -> AlpnTelemetry {
        AlpnTelemetry {
            sent_bytes: sent,
            recv_bytes: recv,
            up_rate: up,
            down_rate: down,
            ..AlpnTelemetry::default()
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn state(
        peer: &str,
        alpn: &str,
        identity: Option<&str>,
        sent: u64,
        recv: u64,
        up: u64,
        down: u64,
        ring: VecDeque<(u64, u64)>,
    ) -> EntryState {
        EntryState {
            key: key(peer, alpn),
            identity: identity.map(|id| id.to_string()),
            prev: Some((sent, recv)),
            ring,
            row: row(sent, recv, up, down),
        }
    }

    /// First round: totals recorded, no rate invented.
    #[test]
    fn first_round_is_a_rateless_baseline() {
        let mut state = EntryState {
            key: key("peer", "alpn"),
            identity: None,
            prev: None,
            ring: VecDeque::new(),
            row: AlpnTelemetry::default(),
        };
        advance_state(&mut state, &Sample::default());
        assert_eq!(state.prev, Some((0, 0)));
        assert_eq!(state.row, row(0, 0, 0, 0));
        assert_eq!(state.ring.len(), 1);
        assert_eq!(state.ring.front().copied(), Some((0, 0)));
    }

    /// Poll → diff: the rate is the counter difference, the rings carry
    /// every round, and the cap keeps the newest tail.
    #[test]
    fn rates_are_counter_diffs() {
        let sample = Sample {
            sent: 100,
            recv: 200,
            lost: 3,
            ..Sample::default()
        };
        let mut state = EntryState {
            key: key("peer", "alpn"),
            identity: None,
            prev: None,
            ring: VecDeque::new(),
            row: AlpnTelemetry::default(),
        };
        advance_state(&mut state, &Sample::default());
        advance_state(&mut state, &sample);
        assert_eq!(state.row.up_rate, 100);
        assert_eq!(state.row.down_rate, 200);
        assert_eq!(state.row.lost_bytes, 3);
        assert_eq!(state.ring.len(), 2);
        assert_eq!(state.ring.front().copied(), Some((0, 0)));
        assert_eq!(state.ring.back().copied(), Some((100, 200)));
    }

    /// The invariant holds for a snapshot whose totals sit below the
    /// socket counters.
    #[test]
    fn totals_below_socket_counters_pass() {
        let socket = iroh::metrics::SocketMetrics::default();
        socket.send_ipv4.inc_by(1000);
        socket.recv_data_ipv4.inc_by(1000);
        let tracker = ConnTracker::new(Some(Arc::new(socket)));
        let snapshot = TelemetrySnapshot {
            contacts: BTreeMap::from([(
                "contact".to_string(),
                ContactTelemetry {
                    by_alpn: BTreeMap::from([("alpn".to_string(), row(100, 50, 0, 0))]),
                    ring: VecDeque::new(),
                },
            )]),
            unknown: BTreeMap::new(),
        };
        tracker.assert_below_socket(&snapshot);
    }

    /// Rows group by identity when attributed, otherwise by endpoint id;
    /// duplicate-ALPN rows fold instead of overwrite.
    #[test]
    fn rows_group_by_identity_then_endpoint() {
        let snapshot = aggregate(&[
            state(
                "ep1",
                "subduction",
                Some("contact-a"),
                500,
                600,
                40,
                10,
                VecDeque::from([(40, 10)]),
            ),
            state(
                "ep1",
                "contacts",
                Some("contact-a"),
                300,
                200,
                10,
                0,
                VecDeque::from([(40, 10), (10, 0)]),
            ),
            state("ep2", "subduction", None, 100, 100, 5, 5, VecDeque::new()),
        ]);
        // Both attributed rows join one contact, including the contacts
        // row and the ring alignment.
        let contact_a = snapshot.contacts.get("contact-a").expect("contact row");
        assert_eq!(contact_a.by_alpn.len(), 2);
        let sync = contact_a.by_alpn.get("subduction").expect("sync row");
        assert_eq!(sync.up_rate, 40);
        assert_eq!(sync.sent_bytes, 500);
        assert_eq!(contact_a.total_up_rate(), 50, "the row sums both ALPNs");
        assert_eq!(
            contact_a.ring.iter().copied().collect::<Vec<_>>(),
            vec![(40, 10), (50, 10)],
            "rings align by their last sample; the shorter head pads zero"
        );
        // The unattributed row lands by endpoint id.
        let unknown = snapshot.unknown.get("ep2").expect("unknown row");
        assert_eq!(unknown.by_alpn.len(), 1);
        assert!(!snapshot.contacts.contains_key("ep2"));
    }

    /// A ring keeps the newest [`SPARK_SAMPLES`] rounds.
    #[test]
    fn ring_caps_at_60_samples() {
        let mut ring = VecDeque::new();
        for round in 0..(SPARK_SAMPLES + 10) {
            push_ring(&mut ring, (round as u64, 0));
        }
        assert_eq!(ring.len(), SPARK_SAMPLES);
        assert_eq!(ring.front().copied(), Some((10, 0)), "the head was dropped");
        assert_eq!(ring.back().copied(), Some(((SPARK_SAMPLES + 9) as u64, 0)));
    }

    /// Tail-aligned ring sums align by the newest sample: a short ring's
    /// position at the head sums with nothing (zeros), while the long
    /// ring's own samples stand.
    #[test]
    fn ring_sum_pads_missing_heads_with_zero() {
        let long = VecDeque::from([(1, 0), (2, 0), (3, 0)]);
        let short = VecDeque::from([(9, 9)]);
        let summed = sum_rings_tail_aligned(vec![&long, &short]);
        assert_eq!(
            summed.iter().copied().collect::<Vec<_>>(),
            vec![(1, 0), (2, 0), (12, 9)],
            "the short ring's only sample joins the newest slot; its head pads zero"
        );
        let empty: Vec<&VecDeque<(u64, u64)>> = Vec::new();
        assert!(sum_rings_tail_aligned(empty).is_empty());
    }

    /// An empty registry publishes an empty readout.
    #[test]
    fn empty_registry_publishes_empty_readout() {
        let tracker = ConnTracker::new(None);
        assert_eq!(tracker.snapshot_current(), TelemetrySnapshot::default());
    }
}
