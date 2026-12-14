//! libp2p-backed transport seam for the peer-to-peer sync layer.
//!
//! Feature-gated: the default build runs the iroh transport in `crate::sync`
//! unchanged; enabling the `libp2p` feature additionally compiles this
//! module. The seam is a command-queue + event-drain split — one background
//! task owns the `Swarm`, callers hold a [`Handle`], issue commands, and
//! consume connection events through channels — so the transport stays
//! behind the seam and out of app code.
//!
//! The transport id: callers pass the persisted secret held in the vault
//! payload; the public half is this swarm's `PeerId` — the libp2p
//! transport's "phone number". Identity (Keyhive) and location (transports)
//! are separate keys, so this id is minted independently of the signer,
//! exactly like the iroh endpoint secret, and stays stable across restarts.
//!
//! The contacts protocol rides this transport: the twin of the iroh
//! `galvanized/contacts/0` exchange (`crate::contacts`) as one request-
//! response round trip — the dialer sends its contact card + endpoint line
//! ([`ExchangeRequest`]), the responder registers both in its hive and
//! answers with its own card + line ([`ExchangeResponse`]); a refused
//! exchange states its cause. The iroh path errors through the connection;
//! this wire says "no" explicitly. Framing (cbor) differs from the iroh
//! twin's u32 frames on purpose — same semantics, separate wire.

use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
    time::Duration,
};

use anyhow::{Result, anyhow};
use keyhive_core::contact_card::ContactCard;
use libp2p::{
    Multiaddr, PeerId, StreamProtocol, Swarm, SwarmBuilder,
    futures::StreamExt,
    identify,
    identity::Keypair,
    noise, ping,
    swarm::{NetworkBehaviour, SwarmEvent},
    tcp, yamux,
};
use libp2p_request_response as request_response;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot, watch};

use crate::sync::ConnectionCard;

/// Agent string the identify behaviour advertises for this experiment
/// transport.
const AGENT_VERSION: &str = "galvanized-nsh-libp2p/0.1.0";

/// The contacts exchange protocol under libp2p (the iroh twin's ALPN is
/// `galvanized/contacts/0`; bumped to `1` because the framing is cbor here
/// rather than the iroh path's u32-be frames).
const CONTACTS_PROTOCOL: StreamProtocol = StreamProtocol::new("/galvanized/contacts/1");

/// How long a contacts exchange may run before the caller's future stops
/// waiting. Covers queued-then-failed dials (their queued request never
/// times out on its own — it rides the next connection to that address).
const EXCHANGE_TIMEOUT: Duration = Duration::from_secs(30);

/// The dialer's half of a contacts exchange: their keyhive contact card
/// (prekey material) and their current endpoint line — the iroh "phone
/// number" the answering side re-aims its directory ticket onto.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ExchangeRequest {
    pub(crate) card: Vec<u8>,
    pub(crate) line: ConnectionCard,
}

/// The responder's half: an accepted exchange answers with its own card and
/// line; a refused exchange carries the human-readable cause.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) enum ExchangeResponse {
    Ok { card: Vec<u8>, line: ConnectionCard },
    Err(String),
}

/// The inbound-request handler (the iroh `CardResponder`'s
/// `handle_card_exchange` shape): a request payload in, a response payload
/// out. Failures come back as [`ExchangeResponse::Err`], never as a torn
/// connection.
pub(crate) type ExchangeResponder = Arc<
    dyn Fn(ExchangeRequest) -> std::pin::Pin<Box<dyn Future<Output = ExchangeResponse> + Send>>
        + Send
        + Sync,
>;

/// The contacts responder for the libp2p transport — the twin of the iroh
/// `CardResponder`: registers the dialer's card in this hive, hands their
/// endpoint line to the app's inbound-line channel, and answers with this
/// hive's own card + line.
pub(crate) fn contacts_responder(
    hive: crate::keyhive::Hive,
    our_line: ConnectionCard,
    inbound_lines: mpsc::Sender<ConnectionCard>,
) -> ExchangeResponder {
    Arc::new(move |request: ExchangeRequest| {
        let hive = hive.clone();
        let our_line = our_line.clone();
        let inbound_lines = inbound_lines.clone();
        Box::pin(async move {
            match responder_round(&hive, &our_line, &inbound_lines, request).await {
                Ok(reply) => reply,
                Err(msg) => ExchangeResponse::Err(msg),
            }
        })
    })
}

async fn responder_round(
    hive: &crate::keyhive::Hive,
    our_line: &ConnectionCard,
    inbound_lines: &mpsc::Sender<ConnectionCard>,
    request: ExchangeRequest,
) -> Result<ExchangeResponse, String> {
    let card =
        ContactCard::from_bytes(&request.card).map_err(|_| "invalid contact card".to_string())?;
    let peer_id = hive
        .receive_contact_card(&card)
        .await
        .map_err(|e| format!("registering the dialer's card failed: {e}"))?;
    tracing::info!(peer_id = %peer_id, "sync_libp2p: dialer's card registered");

    // Hand the dialer's current endpoint line to the app — the same channel
    // family the iroh responder feeds, so the directory bookkeeping works
    // unchanged. The app must never block the protocol: try-send (drop on a
    // full buffer), not send.
    if let Err(e) = inbound_lines.try_send(request.line) {
        tracing::warn!(
            error = %e,
            "sync_libp2p: delivering the dialer's endpoint line failed"
        );
    }

    let card = hive
        .generate_contact_card()
        .await
        .map_err(|e| format!("generating our card failed: {e}"))?;
    Ok(ExchangeResponse::Ok {
        card: card.to_bytes(),
        line: our_line.clone(),
    })
}

#[derive(NetworkBehaviour)]
struct Behaviour {
    /// Liveness rounds over established connections.
    ping: ping::Behaviour,
    /// Peer metadata (agent version, supported protocols) after connect.
    identify: identify::Behaviour,
    /// The contacts exchange (cbor request-response).
    contacts: request_response::cbor::Behaviour<ExchangeRequest, ExchangeResponse>,
}

impl Behaviour {
    fn new(keypair: &Keypair) -> Self {
        Self {
            ping: ping::Behaviour::new(ping::Config::new()),
            identify: identify::Behaviour::new(identify::Config::new(
                AGENT_VERSION.to_owned(),
                keypair.public().clone(),
            )),
            contacts: request_response::cbor::Behaviour::new(
                [(CONTACTS_PROTOCOL, request_response::ProtocolSupport::Full)],
                request_response::Config::default(),
            ),
        }
    }
}

/// Commands the caller can issue to the driver task.
enum Command {
    /// Dial the target (no peer id known; the handshake verifies identity).
    Dial(Multiaddr),
    /// Run the contacts exchange with the peer at `addr`, dialing first when
    /// the peer was not yet connected.
    Exchange(
        Multiaddr,
        ExchangeRequest,
        oneshot::Sender<Result<ExchangeResponse, String>>,
    ),
}

/// A contacts exchange queued behind a dial: the address is not yet
/// connected, so the request goes out when the connection lands.
struct ExchangeJob {
    request: ExchangeRequest,
    reply: oneshot::Sender<Result<ExchangeResponse, String>>,
}

/// Port to the libp2p driver task.
///
/// The clone-able senders mean several callers can dial or exchange
/// concurrently, as with the iroh handle's channels.
#[derive(Clone)]
pub(crate) struct Handle {
    peer_id: PeerId,
    commands: mpsc::Sender<Command>,
    listen_addr: watch::Receiver<Option<Multiaddr>>,
}

impl Handle {
    /// This swarm's transport id (the public half of the persisted secret).
    pub(crate) fn peer_id(&self) -> PeerId {
        self.peer_id
    }

    /// The primary bound listen address, `None` until the listener binds.
    pub(crate) fn listen_addr(&self) -> Option<Multiaddr> {
        self.listen_addr.borrow().clone()
    }

    /// Queue a dial. The driver applies it on its next loop turn; dial
    /// failures are logged, not surfaced, so the queue never backpressures
    /// the UI on unreachable peers.
    pub(crate) async fn dial(&self, addr: Multiaddr) -> Result<()> {
        self.commands
            .send(Command::Dial(addr))
            .await
            .map_err(|e| anyhow!("sync_libp2p: driver task is gone: {e}"))
    }

    /// Run the contacts exchange with the peer at `addr` (the low-level
    /// twin of `crate::contacts::exchange`'s round trip, without the
    /// card-registration tail). Dial failures, protocol refusals and
    /// timeouts all land as the `Err` string — the caller logs, never
    /// hard-fails, per the exchange's "failures are never fatal" posture.
    pub(crate) async fn exchange(
        &self,
        addr: Multiaddr,
        request: ExchangeRequest,
    ) -> Result<ExchangeResponse, String> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.commands
            .send(Command::Exchange(addr, request, reply_tx))
            .await
            .map_err(|e| format!("sync_libp2p: driver task is gone: {e}"))?;
        reply_rx
            .await
            .map_err(|_| "sync_libp2p: driver dropped the exchange".to_string())?
    }
}

/// Spawn the libp2p driver bound to loopback, reporting connections through
/// the given channels and answering the contacts exchange with
/// `contacts_responder`. The seed is the vault payload's transport id: the
/// same seed binds the same `PeerId` across restarts.
pub(crate) async fn spawn(
    transport_id_seed: [u8; 32],
    contacts_responder: ExchangeResponder,
    on_connected: mpsc::Sender<PeerId>,
    on_disconnected: mpsc::Sender<PeerId>,
) -> Result<Handle> {
    let keypair = Keypair::ed25519_from_bytes(transport_id_seed)
        .map_err(|e| anyhow!("sync_libp2p: transport id seed rejected: {e}"))?;
    let peer_id = PeerId::from(keypair.public());
    let mut swarm = build_swarm(keypair)?;
    swarm
        .listen_on("/ip4/127.0.0.1/tcp/0".parse::<Multiaddr>()?)
        .map_err(|e| anyhow!("sync_libp2p: listen failed: {e}"))?;

    let (commands, mut command_rx) = mpsc::channel::<Command>(16);
    let (internal_tx, mut internal_rx) = mpsc::channel::<(
        request_response::ResponseChannel<ExchangeResponse>,
        ExchangeResponse,
    )>(32);
    let (listen_addr_tx, listen_addr_rx) = watch::channel(None);

    tokio::spawn(async move {
        // Contacts exchanges queued behind a dial: keyed by the dialed
        // address, dispatched on the connection-established event. A job
        // outliving its dial rides the next connection to that address
        // (the caller's timeout is the backstop).
        let mut exchanges_by_addr: HashMap<Multiaddr, VecDeque<ExchangeJob>> = HashMap::new();
        // Outbound contacts requests waiting for their response.
        let mut outbound_pending: HashMap<
            request_response::OutboundRequestId,
            oneshot::Sender<Result<ExchangeResponse, String>>,
        > = HashMap::new();
        // Live address → peer mappings, both directions, so exchanges
        // reuse the connection instead of re-dialing (the swarm refuses a
        // re-dial to an already-connected address).
        let mut address_book: HashMap<Multiaddr, PeerId> = HashMap::new();

        loop {
            tokio::select! {
                event = swarm.select_next_some() => {
                    match event {
                        SwarmEvent::NewListenAddr { address, .. } => {
                            listen_addr_tx.send_replace(Some(address));
                        }
                        SwarmEvent::ConnectionEstablished { peer_id, endpoint, .. } => {
                            tracing::info!(peer = %peer_id, "sync_libp2p: peer connected");
                            address_book
                                .insert(endpoint.get_remote_address().clone(), peer_id);
                            if endpoint.is_dialer()
                                && let Some(jobs) =
                                    exchanges_by_addr.remove(endpoint.get_remote_address())
                            {
                                for job in jobs {
                                    let request_id = swarm
                                        .behaviour_mut()
                                        .contacts
                                        .send_request(&peer_id, job.request);
                                    outbound_pending.insert(request_id, job.reply);
                                }
                            }
                            if on_connected.send(peer_id).await.is_err() {
                                tracing::warn!("sync_libp2p: connected channel closed");
                            }
                        }
                        SwarmEvent::ConnectionClosed {
                            peer_id,
                            endpoint,
                            num_established: 0,
                            ..
                        } => {
                            tracing::info!(peer = %peer_id, "sync_libp2p: peer disconnected");
                            address_book.remove(endpoint.get_remote_address());
                            if on_disconnected.send(peer_id).await.is_err() {
                                tracing::warn!("sync_libp2p: disconnected channel closed");
                            }
                        }
                        SwarmEvent::Behaviour(BehaviourEvent::Ping(event)) => {
                            tracing::trace!(peer = %event.peer, result = ?event.result,
                                "sync_libp2p: ping round");
                        }
                        SwarmEvent::Behaviour(BehaviourEvent::Identify(event)) => {
                            tracing::debug!(?event, "sync_libp2p: identify");
                        }
                        SwarmEvent::Behaviour(BehaviourEvent::Contacts(
                            request_response::Event::Message {
                                message: request_response::Message::Request { request, channel, .. },
                                ..
                            },
                        )) => {
                            // Run the responder off the loop; the answer goes
                            // back through the internal channel so the loop
                            // (which owns the behaviour) sends it.
                            let responder = contacts_responder.clone();
                            let internal_tx = internal_tx.clone();
                            tokio::spawn(async move {
                                let response = responder(request).await;
                                if internal_tx.send((channel, response)).await.is_err() {
                                    tracing::warn!(
                                        "sync_libp2p: driver ended before the contacts reply"
                                    );
                                }
                            });
                        }
                        SwarmEvent::Behaviour(BehaviourEvent::Contacts(
                            request_response::Event::Message {
                                message: request_response::Message::Response { request_id, response },
                                ..
                            },
                        )) => {
                            if let Some(reply) = outbound_pending.remove(&request_id) {
                                if reply.send(Ok(response)).is_err() {
                                    tracing::warn!(
                                        "sync_libp2p: the exchange caller is gone"
                                    );
                                }
                            }
                        }
                        SwarmEvent::Behaviour(BehaviourEvent::Contacts(
                            request_response::Event::OutboundFailure { request_id, error, .. },
                        )) => {
                            if let Some(reply) = outbound_pending.remove(&request_id) {
                                if reply.send(Err(error.to_string())).is_err() {
                                    tracing::warn!(
                                        "sync_libp2p: the exchange caller is gone"
                                    );
                                }
                            }
                        }
                        SwarmEvent::Behaviour(BehaviourEvent::Contacts(
                            request_response::Event::InboundFailure { error, .. },
                        )) => {
                            tracing::warn!(?error, "sync_libp2p: inbound contacts failure");
                        }
                        SwarmEvent::Behaviour(BehaviourEvent::Contacts(
                            request_response::Event::ResponseSent { .. },
                        )) => {
                            tracing::debug!("sync_libp2p: contacts reply flushed");
                        }
                        event => {
                            tracing::trace!(?event, "sync_libp2p: swarm event");
                        }
                    }
                }
                Some(command) = command_rx.recv() => {
                    match command {
                        Command::Dial(addr) => {
                            if let Err(e) = swarm.dial(addr.clone()) {
                                tracing::warn!(%addr, error = %e, "sync_libp2p: dial failed");
                            }
                        }
                        Command::Exchange(addr, request, reply) => {
                            match address_book.get(&addr) {
                                // The peer is live: reuse instead of redial
                                // (the swarm refuses a re-dial to a known
                                // connection).
                                Some(peer_id) => {
                                    let request_id = swarm
                                        .behaviour_mut()
                                        .contacts
                                        .send_request(peer_id, request);
                                    outbound_pending.insert(request_id, reply);
                                }
                                None => match swarm.dial(addr.clone()) {
                                    Ok(()) => {
                                        exchanges_by_addr
                                            .entry(addr)
                                            .or_default()
                                            .push_back(ExchangeJob { request, reply });
                                    }
                                    Err(e) => {
                                        tracing::warn!(
                                            %addr, error = %e, "sync_libp2p: exchange dial failed"
                                        );
                                        if reply
                                            .send(Err(format!("libp2p dial failed: {e}")))
                                            .is_err()
                                        {
                                            tracing::warn!(
                                                "sync_libp2p: the exchange caller is gone"
                                            );
                                        }
                                    }
                                },
                            }
                        }
                    }
                }
                Some((channel, response)) = internal_rx.recv() => {
                    if let Err(response) = swarm
                        .behaviour_mut()
                        .contacts
                        .send_response(channel, response)
                    {
                        // The channel closed before the reply: the requestor
                        // is gone (its own timeout or disconnect).
                        tracing::warn!(
                            "sync_libp2p: contacts reply undeliverable; requestor gone"
                        );
                        let _ = response;
                    }
                }
            }
        }
    });

    Ok(Handle {
        peer_id,
        commands,
        listen_addr: listen_addr_rx,
    })
}

/// The libp2p twin of the iroh contacts exchange (`crate::contacts::exchange`):
/// sends this hive's card + our line, registers the peer's reply card, and
/// returns the peer's current line — which the caller re-aims its stored
/// ticket onto.
///
/// # Errors
/// Errors as the protocol's human-readable failure (the wire's refusal
/// cause, a dial failure, or the exchange timeout); callers log, never
/// hard-fail, per the exchange's posture.
pub(crate) async fn exchange_contacts(
    handle: &Handle,
    addr: &Multiaddr,
    hive: &crate::keyhive::Hive,
    our_line: &ConnectionCard,
) -> Result<ConnectionCard, String> {
    tracing::info!("sync_libp2p: exchanging cards");
    let card = hive
        .generate_contact_card()
        .await
        .map_err(|e| format!("generating our card failed: {e}"))?;
    let reply = tokio::time::timeout(
        EXCHANGE_TIMEOUT,
        handle.exchange(
            addr.clone(),
            ExchangeRequest {
                card: card.to_bytes(),
                line: our_line.clone(),
            },
        ),
    )
    .await
    .map_err(|_| "the contacts exchange timed out".to_string())
    .and_then(|inner| inner)?;
    match reply {
        ExchangeResponse::Ok { card, line } => {
            let peer_card = ContactCard::from_bytes(&card)
                .map_err(|_| "invalid contact card reply".to_string())?;
            let peer_id = hive
                .receive_contact_card(&peer_card)
                .await
                .map_err(|e| format!("registering the peer's card failed: {e}"))?;
            tracing::info!(peer_id = %peer_id, "sync_libp2p: peer's card registered");
            Ok(line)
        }
        ExchangeResponse::Err(msg) => Err(msg),
    }
}

/// Resolve the transport id this launch binds — the iroh twin of
/// `crate::resolve_endpoint_secret` (ticket 013, ruled 2026-12-13): a queued
/// rotation promotes here (clearing `libp2p_next`), a first boot mints a
/// fresh, independently generated key and records it — the transport id is
/// never derived from the Keyhive identity — otherwise the stored id binds
/// unchanged. The bool reports whether the session payload changed, so the
/// caller re-seals the row (`store_snapshot`) and makes the change durable.
pub(crate) fn resolve_libp2p_secret(
    session: &mut galvanized_vault::UnlockedVault,
) -> ([u8; 32], bool) {
    let mut changed = false;
    let secret = match session.libp2p_next() {
        Some(queued) => {
            session.record_libp2p_secret(queued);
            changed = true;
            queued
        }
        None => match session.libp2p_secret() {
            Some(current) => current,
            None => {
                let mut fresh = [0u8; 32];
                rand_0_8_5::Rng::fill(&mut rand_0_8_5::rngs::OsRng, &mut fresh);
                session.record_libp2p_secret(fresh);
                changed = true;
                fresh
            }
        },
    };
    (secret, changed)
}

fn build_swarm(keypair: Keypair) -> Result<Swarm<Behaviour>> {
    Ok(SwarmBuilder::with_existing_identity(keypair)
        .with_tokio()
        .with_tcp(
            tcp::Config::default().nodelay(true),
            noise::Config::new,
            yamux::Config::default,
        )?
        .with_behaviour(|keypair| Behaviour::new(keypair))?
        // The builder's default idle timeout is ZERO: an idle connection
        // (no active substreams — exactly the state after a done contacts
        // exchange) shuts down immediately, racing the requestor's response
        // read. Keep established peers usable between exchanges.
        .with_swarm_config(|config| config.with_idle_connection_timeout(Duration::from_secs(60)))
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn wait_for_listen(handle: &Handle) -> Multiaddr {
        const LISTEN_TIMEOUT_SECS: u64 = 10;
        tokio::time::timeout(Duration::from_secs(LISTEN_TIMEOUT_SECS), async move {
            loop {
                if let Some(addr) = handle.listen_addr() {
                    return addr;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("sync_libp2p: listen address never bound")
    }

    /// A responder that echoes the dialer's exchange back: the plumbing
    /// tests only need the request to round-trip.
    fn echo_responder() -> ExchangeResponder {
        Arc::new(|request| {
            Box::pin(async move {
                ExchangeResponse::Ok {
                    card: request.card,
                    line: request.line,
                }
            })
        })
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn two_peer_loopback_connect_reports_on_both_sides() {
        const CONNECT_TIMEOUT_SECS: u64 = 30;

        let (a_up_tx, mut a_up_rx) = mpsc::channel(16);
        let (a_down_tx, _a_down_rx) = mpsc::channel(16);
        let (b_up_tx, mut b_up_rx) = mpsc::channel(16);
        let (b_down_tx, _b_down_rx) = mpsc::channel(16);

        let a = spawn([1u8; 32], echo_responder(), a_up_tx, a_down_tx)
            .await
            .expect("sync_libp2p: spawn a");
        let b = spawn([2u8; 32], echo_responder(), b_up_tx, b_down_tx)
            .await
            .expect("sync_libp2p: spawn b");

        let b_addr = wait_for_listen(&b).await;
        a.dial(b_addr).await.expect("sync_libp2p: dial b");

        let a_sees =
            tokio::time::timeout(Duration::from_secs(CONNECT_TIMEOUT_SECS), a_up_rx.recv())
                .await
                .expect("sync_libp2p: a never saw the connection")
                .expect("channel open");
        assert_eq!(a_sees, b.peer_id());

        let b_sees =
            tokio::time::timeout(Duration::from_secs(CONNECT_TIMEOUT_SECS), b_up_rx.recv())
                .await
                .expect("sync_libp2p: b never saw the connection")
                .expect("channel open");
        assert_eq!(b_sees, a.peer_id());
    }

    async fn spawn_with(seed: [u8; 32]) -> Handle {
        let (up_tx, _up_rx) = mpsc::channel(16);
        let (down_tx, _down_rx) = mpsc::channel(16);
        spawn(seed, echo_responder(), up_tx, down_tx)
            .await
            .expect("sync_libp2p: spawn")
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn transport_id_seed_determines_peer_id() {
        // The ruled identity model: the transport id is a persisted,
        // independently minted secret; the same seed binds the same PeerId
        // across restarts, and a different seed is a different phone
        // number — never derived from the Keyhive identity.
        let a = spawn_with([7u8; 32]).await;
        let b = spawn_with([7u8; 32]).await;
        let c = spawn_with([9u8; 32]).await;
        assert_eq!(a.peer_id(), b.peer_id(), "same seed, same transport id");
        assert_ne!(a.peer_id(), c.peer_id(), "different seed, different id");
    }

    fn line_for(hive: &crate::keyhive::Hive) -> ConnectionCard {
        ConnectionCard {
            keyhive_id: hex::encode(hive.id().as_bytes()),
            endpoints: Vec::new(),
        }
    }

    /// Two freshly minted identities booted as hive-backed contacts peers
    /// (A dials; B answers). Returns the handles, B's listen-wait-ready
    /// state is resolved inside, and the inbound-line receiver on B.
    async fn contacts_peers() -> (
        Handle,
        Handle,
        Multiaddr,
        crate::keyhive::KeyhiveHandle,
        crate::keyhive::KeyhiveHandle,
        mpsc::Receiver<ConnectionCard>,
    ) {
        let (a_keyhive, _a_signer) = crate::keyhive::KeyhiveHandle::create()
            .await
            .map_err(|e| anyhow!("identity-1 mint failed: {e}"))
            .unwrap();
        let (b_keyhive, _b_signer) = crate::keyhive::KeyhiveHandle::create()
            .await
            .map_err(|e| anyhow!("identity-2 mint failed: {e}"))
            .unwrap();

        let (a_lines_tx, _a_lines_rx) = mpsc::channel(16);
        let (b_lines_tx, b_lines_rx) = mpsc::channel(16);
        let line_a = line_for(&a_keyhive.hive());
        let line_b = line_for(&b_keyhive.hive());

        let (a_up_tx, _a_up_rx) = mpsc::channel(16);
        let (a_down_tx, _a_down_rx) = mpsc::channel(16);
        let (b_up_tx, _b_up_rx) = mpsc::channel(16);
        let (b_down_tx, _b_down_rx) = mpsc::channel(16);
        let a = spawn(
            [1u8; 32],
            contacts_responder(a_keyhive.hive(), line_a.clone(), a_lines_tx),
            a_up_tx,
            a_down_tx,
        )
        .await
        .expect("sync_libp2p: spawn a");
        let b = spawn(
            [2u8; 32],
            contacts_responder(b_keyhive.hive(), line_b, b_lines_tx),
            b_up_tx,
            b_down_tx,
        )
        .await
        .expect("sync_libp2p: spawn b");
        let b_addr = wait_for_listen(&b).await;
        (a, b, b_addr, a_keyhive, b_keyhive, b_lines_rx)
    }

    async fn contacts_exchange_over_loopback_once(
        a: &Handle,
        b_addr: &Multiaddr,
        a_keyhive: &crate::keyhive::KeyhiveHandle,
        line_a: &ConnectionCard,
        b_lines_rx: &mut mpsc::Receiver<ConnectionCard>,
        line_a_id: &str,
        line_b_id: &str,
        label: &str,
    ) {
        let peer_line = tokio::time::timeout(
            EXCHANGE_TIMEOUT,
            exchange_contacts(a, b_addr, &a_keyhive.hive(), line_a),
        )
        .await
        .expect("sync_libp2p: the exchange timed out")
        .unwrap_or_else(|e| panic!("sync_libp2p: the exchange failed ({label}): {e}"));
        assert_eq!(
            peer_line.keyhive_id, line_b_id,
            "b's line came back ({label})"
        );

        let b_learned = tokio::time::timeout(EXCHANGE_TIMEOUT, b_lines_rx.recv())
            .await
            .expect("sync_libp2p: b never received a's line")
            .expect("channel open");
        assert_eq!(
            b_learned.keyhive_id, line_a_id,
            "b registered a's line ({label})"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn contacts_exchange_over_loopback() {
        // Wire-level diagnostics: RUST_LOG=trace shows the substream
        // negotiation and both sides' event streams.
        let _ = tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
            .try_init();
        // The real protocol end to end: two freshly minted identities, two
        // hive-backed responders, dialer A ↔ responder B. Both hives learn
        // both cards; the dialer's line lands on the responder's inbound
        // channel; the peer's line rides the reply back for re-aiming.
        let (a, _b, b_addr, a_keyhive, _b_keyhive, mut b_lines_rx) = contacts_peers().await;
        let line_a = line_for(&a_keyhive.hive());
        let line_a_id = line_a.keyhive_id.clone();
        let line_b_id = line_for(&_b_keyhive.hive()).keyhive_id;

        contacts_exchange_over_loopback_once(
            &a,
            &b_addr,
            &a_keyhive,
            &line_a,
            &mut b_lines_rx,
            &line_a_id,
            &line_b_id,
            "first",
        )
        .await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn second_exchange_reuses_the_live_connection() {
        // Two exchanges in a row: after the first round trip the connection
        // stays up (the idle horizon), and the driver reuses it — the
        // swarm refuses a re-dial to a connected address, so the address
        // book is what makes the second round trip work.
        let (a, _b, b_addr, a_keyhive, b_keyhive, mut b_lines_rx) = contacts_peers().await;
        let line_a = line_for(&a_keyhive.hive());
        let line_a_id = line_a.keyhive_id.clone();
        let line_b_id = line_for(&b_keyhive.hive()).keyhive_id;

        contacts_exchange_over_loopback_once(
            &a,
            &b_addr,
            &a_keyhive,
            &line_a,
            &mut b_lines_rx,
            &line_a_id,
            &line_b_id,
            "first",
        )
        .await;
        contacts_exchange_over_loopback_once(
            &a,
            &b_addr,
            &a_keyhive,
            &line_a,
            &mut b_lines_rx,
            &line_a_id,
            &line_b_id,
            "second",
        )
        .await;
    }

    #[tokio::test]
    async fn transport_id_mints_promotes_and_binds_unchanged() {
        // The boot lifecycle of the ruled transport id: mint on first use,
        // bind the stored id unchanged on later boots, and promote a queued
        // rotation — the same shape as the endpoint secret's lifecycle.
        async fn unlocked_session(
            path: &std::path::Path,
            id: &str,
        ) -> galvanized_vault::UnlockedVault {
            let vault = galvanized_vault::Vault::open(path).await.unwrap();
            vault
                .unlock(id, "correct horse battery staple")
                .await
                .unwrap()
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vaults.sqlite");
        let vault = galvanized_vault::Vault::open(&path).await.unwrap();
        for id in ["identity-1", "identity-2"] {
            vault
                .create(
                    id,
                    "correct horse battery staple",
                    &galvanized_vault::VaultPayload {
                        signer_key: [7u8; 32],
                        archive: b"archive".to_vec(),
                        namestore_doc: None,
                        directory_doc: None,
                        endpoint_secret: None,
                        endpoint_next: None,
                        libp2p_secret: None,
                        libp2p_next: None,
                        lan_discovery: false,
                    },
                )
                .await
                .unwrap();
        }

        let mut session = unlocked_session(&path, "identity-1").await;
        let (first_seed, first_changed) = super::resolve_libp2p_secret(&mut session);
        assert!(first_changed);
        assert_eq!(session.libp2p_secret(), Some(first_seed));

        let mut other = unlocked_session(&path, "identity-2").await;
        let (other_seed, other_changed) = super::resolve_libp2p_secret(&mut other);
        assert!(other_changed);
        assert_ne!(first_seed, other_seed, "mints are independently generated");

        let (bound, changed) = super::resolve_libp2p_secret(&mut session);
        assert_eq!(bound, first_seed, "the stored id binds unchanged");
        assert!(!changed);

        session.request_libp2p_rotation([5u8; 32]);
        let (promoted, promoted_changed) = super::resolve_libp2p_secret(&mut session);
        assert_eq!(promoted, [5u8; 32]);
        assert!(promoted_changed);
        assert_eq!(session.libp2p_next(), None);
    }
}
