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
//!
//! Discovery rides this transport too: `crate::discovery`'s sealed frames
//! broadcast on a gossipsub topic ([`DISCOVERY_TOPIC`]), with the mesh's
//! seeds chosen by the [`DiscoveryBootstrap`] strategy (the ruled
//! "make this strategy modular" seam). Frames from unknown keys stay dark —
//! the try-all-decrypt produces no signal an observer could read.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
    time::Duration,
};

use anyhow::{Result, anyhow};
use keyhive_core::contact_card::ContactCard;
use libp2p::{
    Multiaddr, PeerId, StreamProtocol, Swarm, SwarmBuilder,
    core::Endpoint,
    futures::StreamExt,
    gossipsub::{self, MessageAuthenticity},
    identify,
    identity::Keypair,
    mdns, noise, ping,
    swarm::{
        self, ConnectionDenied, ConnectionId, NetworkBehaviour, SwarmEvent, THandler,
        THandlerInEvent, THandlerOutEvent, ToSwarm,
    },
    tcp, yamux,
};
use libp2p_request_response as request_response;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot, watch};

use crate::discovery;
use crate::sync::ConnectionCard;

use libp2p::swarm::dummy as swarm_dummy;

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

/// The discovery topic (the ruled strategy (a): one deterministic public
/// topic; the frames it carries are opaque, sealed ciphertext).
const DISCOVERY_TOPIC: &str = "galvanized/discovery/1";

/// How long [`Handle::publish_discovery`] retries before giving up: the
/// gossipsub mesh needs at least one subscribed peer, which lands shortly
/// after the seeds connect.
const DISCOVERY_PUBLISH_TIMEOUT: Duration = Duration::from_secs(15);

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

/// The inbound discovery-frame handler: a sealed frame in, an optional reply
/// frame out. Frames from unknown keys fail the try-all-decrypt and produce
/// no reply at all — the topic shows nothing distinguishable.
pub(crate) type DiscoveryResponder = Arc<
    dyn Fn(Vec<u8>) -> std::pin::Pin<Box<dyn Future<Output = Option<Vec<u8>>> + Send>>
        + Send
        + Sync,
>;

/// The inbound protocol handlers of the parallel transport. Each protocol
/// slice adds its handler here instead of growing `spawn`'s parameter list.
#[derive(Clone)]
pub(crate) struct Handlers {
    /// The contacts exchange (request-response).
    pub(crate) contacts: ExchangeResponder,
    /// The sealed-frame discovery topic (gossipsub).
    pub(crate) discovery: DiscoveryResponder,
}

/// The discovery rendezvous seam (the ruled "make this strategy modular"):
/// computes the mesh seeds for the discovery topic. Sealed frames and the
/// topic never change across strategies — only whom we bring into the
/// mesh does.
pub(crate) trait DiscoveryBootstrap: Send {
    /// The addresses to connect so the topic's mesh can form. Seeds come
    /// from whatever source the strategy owns (known cards, mDNS
    /// neighbours, a rendezvous registry, the Kademlia routing table).
    fn seeds(&self) -> Vec<Multiaddr>;
}

/// The ruled starting strategy: seed the mesh with the addresses we
/// already know, so knowledge of "where peers are" carries forward.
#[derive(Clone, Default)]
pub(crate) struct KnownAddresses(pub(crate) Vec<Multiaddr>);

impl DiscoveryBootstrap for KnownAddresses {
    fn seeds(&self) -> Vec<Multiaddr> {
        self.0.clone()
    }
}

/// The discovery responder for the libp2p transport — the ruled design's
/// try-all-decrypt responder: opens every frame against the contacts the
/// `known` closure (the directory, live) reports, registers the sender's
/// card + delivers their iroh leg, and answers QUERY frames with this
/// side's response, sealed back to the sender, announcing the legs the
/// `our_legs` closure reports. Foreign ciphertext never opens and never
/// replies.
pub(crate) fn discovery_responder(
    signer_seed: [u8; 32],
    hive: crate::keyhive::Hive,
    our_legs: Arc<dyn Fn() -> std::collections::BTreeMap<String, Vec<u8>> + Send + Sync>,
    inbound_lines: mpsc::Sender<ConnectionCard>,
    known: Arc<dyn Fn() -> Vec<(String, [u8; 32])> + Send + Sync>,
) -> DiscoveryResponder {
    let our_identity = hex::encode(hive.id().as_bytes());
    Arc::new(move |frame: Vec<u8>| {
        let hive = hive.clone();
        let our_legs = our_legs.clone();
        let our_identity = our_identity.clone();
        let inbound_lines = inbound_lines.clone();
        let known = known.clone();
        Box::pin(async move {
            match frame.first() {
                Some(&discovery::QUERY_FRAME) => {
                    match discovery::open_for_known(&signer_seed, &known(), &frame) {
                        Some((sender_identity, payload)) => {
                            match discovery_query_round(
                                &hive,
                                &signer_seed,
                                &our_identity,
                                &our_legs(),
                                &inbound_lines,
                                &sender_identity,
                                payload,
                            )
                            .await
                            {
                                Ok(reply) => Some(reply),
                                Err(msg) => {
                                    tracing::warn!(
                                        error = %msg,
                                        "sync_libp2p: discovery response failed"
                                    );
                                    None
                                }
                            }
                        }
                        None => {
                            tracing::debug!(
                                "sync_libp2p: discovery frame opened nowhere (foreign or tampered)"
                            );
                            None
                        }
                    }
                }
                Some(&discovery::RESPONSE_FRAME) => {
                    // The querent's side: open against our known contacts,
                    // register + deliver the fresh line; no reply follows.
                    if let Some((_sender, payload)) =
                        discovery::open_for_known(&signer_seed, &known(), &frame)
                    {
                        deliver_discovered(&hive, &inbound_lines, &payload).await;
                    }
                    None
                }
                _ => {
                    tracing::debug!("sync_libp2p: discovery frame of unknown type ignored");
                    None
                }
            }
        })
    })
}

/// The query responder's round: generate this side's card, seal the
/// response back to the (proven) sender announcing `our_legs`, then
/// register the sender's card and deliver their legs.
async fn discovery_query_round(
    hive: &crate::keyhive::Hive,
    signer_seed: &[u8; 32],
    our_identity: &str,
    our_legs: &std::collections::BTreeMap<String, Vec<u8>>,
    inbound_lines: &mpsc::Sender<ConnectionCard>,
    sender_identity: &str,
    payload: discovery::DiscoveryPayload,
) -> Result<Vec<u8>, String> {
    let our_card = hive
        .generate_contact_card()
        .await
        .map_err(|e| format!("generating our card failed: {e}"))?
        .to_bytes();
    let sender_ed = discovery::identity_bytes(sender_identity)
        .ok_or_else(|| "discovery: sender identity is not a usable key".to_string())?;
    let reply = discovery::seal_frame(
        discovery::RESPONSE_FRAME,
        signer_seed,
        &sender_ed,
        &discovery::DiscoveryPayload {
            sender: our_identity.to_owned(),
            card: our_card,
            legs: our_legs.clone(),
            timestamp: discovery::unix_secs(),
        },
    )?;
    deliver_discovered(hive, inbound_lines, &payload).await;
    Ok(reply)
}

/// Register the discovered sender's card and hand their endpoint line to
/// the app — the iroh leg of their announcement, onto the same peer-ticket
/// channel family the contacts exchange feeds, so the directory re-aim and
/// redial bookkeeping is shared across transports. Legs for transports
/// without an app-side consumer yet (the libp2p leg) stay visible in the
/// log.
async fn deliver_discovered(
    hive: &crate::keyhive::Hive,
    inbound_lines: &mpsc::Sender<ConnectionCard>,
    payload: &discovery::DiscoveryPayload,
) {
    if !payload.card.is_empty()
        && let Ok(card) = ContactCard::from_bytes(&payload.card)
    {
        match hive.receive_contact_card(&card).await {
            Ok(peer_id) => {
                tracing::info!(
                    peer_id = %peer_id,
                    "sync_libp2p: discovered contact's card registered"
                );
            }
            Err(e) => {
                tracing::warn!(
                    error = %e,
                    "sync_libp2p: registering the discovered card failed"
                );
            }
        }
    }
    match payload.legs.get(discovery::IROH_LEG) {
        Some(bytes) => match discovery::iroh_leg_line(bytes) {
            Some(line) => {
                if let Err(e) = inbound_lines.try_send(line) {
                    tracing::warn!(
                        error = %e,
                        "sync_libp2p: delivering the discovered line failed"
                    );
                }
            }
            None => {
                tracing::warn!("sync_libp2p: the discovered iroh leg did not decode");
            }
        },
        None => {
            tracing::debug!("sync_libp2p: the discovered announcement carries no iroh leg");
        }
    }
    if let Some(bytes) = payload.legs.get(discovery::LIBP2P_LEG)
        && let Some(leg) = discovery::libp2p_leg_from(bytes)
    {
        tracing::debug!(
            transport_id = %leg.transport_id,
            addresses = ?leg.addresses,
            "sync_libp2p: discovered libp2p leg (no app-side consumer yet)"
        );
    }
}

/// The libp2p-backed transport seam for the peer-to-peer sync layer.
/// The LAN seed holder: the conditional mDNS behaviour. `Swarm` behaviours
/// are fixed at construction, and the ruled opt-in posture forbids any
/// LAN presence while discovery is off — so `spawn` attaches the socket
/// only when the flag is already on at boot, and a mid-session toggle
/// takes the socket the next launch (the iroh mDNS `StopsNextLaunch`
/// precedent); the topic side joins/leaves live.
struct LanSeeds(Option<mdns::tokio::Behaviour>);

impl std::fmt::Debug for LanSeeds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LanSeeds")
            .field("attached", &self.0.is_some())
            .finish_non_exhaustive()
    }
}

impl NetworkBehaviour for LanSeeds {
    type ConnectionHandler = swarm_dummy::ConnectionHandler;
    type ToSwarm = mdns::Event;

    fn handle_pending_inbound_connection(
        &mut self,
        connection_id: ConnectionId,
        local_addr: &Multiaddr,
        remote_addr: &Multiaddr,
    ) -> Result<(), ConnectionDenied> {
        match &mut self.0 {
            Some(mdns) => {
                mdns.handle_pending_inbound_connection(connection_id, local_addr, remote_addr)
            }
            None => Ok(()),
        }
    }

    fn handle_established_inbound_connection(
        &mut self,
        connection_id: ConnectionId,
        peer: PeerId,
        local_addr: &Multiaddr,
        remote_addr: &Multiaddr,
    ) -> Result<THandler<Self>, ConnectionDenied> {
        match &mut self.0 {
            Some(mdns) => mdns.handle_established_inbound_connection(
                connection_id,
                peer,
                local_addr,
                remote_addr,
            ),
            None => Ok(swarm_dummy::ConnectionHandler),
        }
    }

    fn handle_pending_outbound_connection(
        &mut self,
        connection_id: ConnectionId,
        maybe_peer: Option<PeerId>,
        addresses: &[Multiaddr],
        effective_role: Endpoint,
    ) -> Result<Vec<Multiaddr>, ConnectionDenied> {
        match &mut self.0 {
            Some(mdns) => mdns.handle_pending_outbound_connection(
                connection_id,
                maybe_peer,
                addresses,
                effective_role,
            ),
            None => Ok(Vec::new()),
        }
    }

    fn handle_established_outbound_connection(
        &mut self,
        connection_id: ConnectionId,
        peer: PeerId,
        addr: &Multiaddr,
        role_override: Endpoint,
        port_use: libp2p::core::transport::PortUse,
    ) -> Result<THandler<Self>, ConnectionDenied> {
        match &mut self.0 {
            Some(mdns) => mdns.handle_established_outbound_connection(
                connection_id,
                peer,
                addr,
                role_override,
                port_use,
            ),
            None => Ok(swarm_dummy::ConnectionHandler),
        }
    }

    fn on_swarm_event(&mut self, event: swarm::FromSwarm) {
        if let Some(mdns) = &mut self.0 {
            mdns.on_swarm_event(event);
        }
    }

    fn on_connection_handler_event(
        &mut self,
        peer_id: PeerId,
        connection_id: ConnectionId,
        event: THandlerOutEvent<Self>,
    ) {
        if let Some(mdns) = &mut self.0 {
            mdns.on_connection_handler_event(peer_id, connection_id, event);
        } else {
            match event {}
        }
    }

    fn poll(
        &mut self,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<ToSwarm<Self::ToSwarm, THandlerInEvent<Self>>> {
        match &mut self.0 {
            Some(mdns) => match mdns.poll(cx) {
                std::task::Poll::Pending => std::task::Poll::Pending,
                // mDNS emits GenerateEvent only (verified against mdns
                // 0.46's source: its only `ToSwarm` outlets are polls
                // returning `GenerateEvent`), so the forwarding is complete
                // for the actions the behaviour can actually produce.
                std::task::Poll::Ready(ToSwarm::GenerateEvent(event)) => {
                    std::task::Poll::Ready(ToSwarm::GenerateEvent(event))
                }
                std::task::Poll::Ready(other) => {
                    tracing::warn!(
                        ?other,
                        "sync_libp2p: mDNS produced an unexpected swarm action"
                    );
                    std::task::Poll::Pending
                }
            },
            None => std::task::Poll::Pending,
        }
    }
}

#[derive(NetworkBehaviour)]
struct Behaviour {
    /// Liveness rounds over established connections.
    ping: ping::Behaviour,
    /// Peer metadata (agent version, supported protocols) after connect.
    identify: identify::Behaviour,
    /// The contacts exchange (cbor request-response).
    contacts: request_response::cbor::Behaviour<ExchangeRequest, ExchangeResponse>,
    /// The sealed-frame discovery topic (gossipsub).
    discovery: gossipsub::Behaviour,
    /// The LAN seed holder (conditional mDNS, 003/013 posture).
    lan_seeds: LanSeeds,
}

impl Behaviour {
    fn new(keypair: &Keypair, discovery: gossipsub::Behaviour, lan_seeds: LanSeeds) -> Self {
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
            discovery,
            lan_seeds,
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
    /// Bring the discovery topic's mesh up by connecting the bootstrap
    /// strategy's seeds (subscribes first: subscribe is what announces
    /// membership, so the flag gates it here too).
    JoinDiscovery(Box<dyn DiscoveryBootstrap>),
    /// Leave the discovery topic: nothing further is subscribed,
    /// announced, or opened.
    LeaveDiscovery,
    /// Publish a sealed discovery frame on the topic. Fails with
    /// "insufficient peers" until the mesh formed, which the caller
    /// retries on.
    PublishDiscovery(Vec<u8>, oneshot::Sender<Result<(), String>>),
}

/// Loop-owned behaviour actions handed back from off-loop handler tasks:
/// the loop is the only place the behaviours are mutable.
enum DriverAction {
    RespondContacts(
        request_response::ResponseChannel<ExchangeResponse>,
        ExchangeResponse,
    ),
    PublishDiscovery(Vec<u8>),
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

    /// Bring the discovery topic's mesh up with the bootstrap strategy's
    /// seeds. Frames travel once the mesh forms; publishing waits for it.
    pub(crate) async fn join_discovery(
        &self,
        bootstrap: Box<dyn DiscoveryBootstrap>,
    ) -> Result<()> {
        self.commands
            .send(Command::JoinDiscovery(bootstrap))
            .await
            .map_err(|e| anyhow!("sync_libp2p: driver task is gone: {e}"))
    }

    /// Leave the discovery topic (opt-out mid-session): the topic is
    /// unsubscribed and nothing further is announced or opened.
    pub(crate) async fn leave_discovery(&self) -> Result<()> {
        self.commands
            .send(Command::LeaveDiscovery)
            .await
            .map_err(|e| anyhow!("sync_libp2p: driver task is gone: {e}"))
    }

    /// Publish a sealed discovery frame on the topic. The mesh needs at
    /// least one subscribed peer before gossipsub accepts a send, so this
    /// retries until the frame takes — bounded; the caller's own timeout
    /// is the backstop.
    pub(crate) async fn publish_discovery(&self, frame: Vec<u8>) -> Result<(), String> {
        const RETRY: Duration = Duration::from_millis(100);
        let deadline = tokio::time::Instant::now() + DISCOVERY_PUBLISH_TIMEOUT;
        loop {
            let (reply_tx, reply_rx) = oneshot::channel();
            self.commands
                .send(Command::PublishDiscovery(frame.clone(), reply_tx))
                .await
                .map_err(|e| format!("sync_libp2p: driver task is gone: {e}"))?;
            match reply_rx
                .await
                .map_err(|_| "sync_libp2p: driver dropped the publish".to_string())?
            {
                Ok(()) => return Ok(()),
                Err(msg) => {
                    if tokio::time::Instant::now() >= deadline {
                        return Err(msg);
                    }
                    tokio::time::sleep(RETRY).await;
                }
            }
        }
    }
}

/// Spawn the libp2p driver bound to loopback, reporting connections through
/// the given channels and answering the inbound protocols with `handlers`.
/// The seed is the vault payload's transport id: the same seed binds the
/// same `PeerId` across restarts.
pub(crate) async fn spawn(
    transport_id_seed: [u8; 32],
    handlers: Handlers,
    lan_seeds: bool,
    on_connected: mpsc::Sender<PeerId>,
    on_disconnected: mpsc::Sender<PeerId>,
) -> Result<Handle> {
    let keypair = Keypair::ed25519_from_bytes(transport_id_seed)
        .map_err(|e| anyhow!("sync_libp2p: transport id seed rejected: {e}"))?;
    let peer_id = PeerId::from(keypair.public());
    let mut swarm = build_swarm(keypair, lan_seeds)?;
    swarm
        .listen_on("/ip4/127.0.0.1/tcp/0".parse::<Multiaddr>()?)
        .map_err(|e| anyhow!("sync_libp2p: listen failed: {e}"))?;
    // Subscribe-behind-the-flag (ruled posture: toggled off means zero
    // broadcasts — including control traffic): the sweep decides when the
    // topic is entered; `JoinDiscovery` subscribes + seeds the mesh.

    let (commands, mut command_rx) = mpsc::channel::<Command>(16);
    let (internal_tx, mut internal_rx) = mpsc::channel::<DriverAction>(32);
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
        // The driver's view of the discovery topic (join/leave set it; the
        // LAN seed dials only matter while it is up).
        let mut discovery_subscribed = false;
        // LAN addresses already attempted as mesh seeds (until they expire
        // from mDNS or drop, then re-attempting is correct again).
        let mut lan_dialed: HashSet<Multiaddr> = HashSet::new();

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
                            lan_dialed.remove(endpoint.get_remote_address());
                            if on_disconnected.send(peer_id).await.is_err() {
                                tracing::warn!("sync_libp2p: disconnected channel closed");
                            }
                        }
                        SwarmEvent::Behaviour(BehaviourEvent::LanSeeds(mdns::Event::Discovered(
                            peers,
                        ))) => {
                            // LAN seeds (003/013 posture): they only matter
                            // once the discovery topic is joined; discovered
                            // addresses become mesh dials — once each, until
                            // they expire or the connection drops.
                            if discovery_subscribed {
                                for (peer_id, addr) in peers {
                                    if address_book.contains_key(&addr)
                                        || lan_dialed.contains(&addr)
                                    {
                                        continue;
                                    }
                                    tracing::debug!(
                                        peer = %peer_id,
                                        seed = %addr,
                                        "sync_libp2p: lan seed discovered"
                                    );
                                    lan_dialed.insert(addr.clone());
                                    if let Err(e) = swarm.dial(addr.clone()) {
                                        tracing::warn!(
                                            seed = %addr,
                                            error = %e,
                                            "sync_libp2p: lan seed dial failed"
                                        );
                                    }
                                }
                            }
                        }
                        SwarmEvent::Behaviour(BehaviourEvent::LanSeeds(mdns::Event::Expired(
                            peers,
                        ))) => {
                            for (_peer_id, addr) in peers {
                                lan_dialed.remove(&addr);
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
                            let responder = handlers.contacts.clone();
                            let internal_tx = internal_tx.clone();
                            tokio::spawn(async move {
                                let response = responder(request).await;
                                if internal_tx
                                    .send(DriverAction::RespondContacts(channel, response))
                                    .await
                                    .is_err()
                                {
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
                        SwarmEvent::Behaviour(BehaviourEvent::Discovery(
                            gossipsub::Event::Message { message, .. },
                        )) if message.topic.as_str() == DISCOVERY_TOPIC => {
                            let responder = handlers.discovery.clone();
                            let internal_tx = internal_tx.clone();
                            tokio::spawn(async move {
                                if let Some(reply) = responder(message.data).await
                                    && internal_tx
                                        .send(DriverAction::PublishDiscovery(reply))
                                        .await
                                        .is_err()
                                {
                                    tracing::warn!(
                                        "sync_libp2p: driver ended before the discovery reply"
                                    );
                                }
                            });
                        }
                        SwarmEvent::Behaviour(BehaviourEvent::Discovery(
                            gossipsub::Event::Subscribed { peer_id, .. },
                        )) => {
                            tracing::debug!(
                                peer = %peer_id,
                                "sync_libp2p: peer joined the discovery topic"
                            );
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
                        Command::JoinDiscovery(bootstrap) => {
                            match swarm
                                .behaviour_mut()
                                .discovery
                                .subscribe(&gossipsub::IdentTopic::new(DISCOVERY_TOPIC))
                            {
                                Ok(_) => discovery_subscribed = true,
                                Err(e) => {
                                    tracing::warn!(
                                        error = %e,
                                        "sync_libp2p: discovery topic subscribe failed"
                                    );
                                }
                            }
                            for seed in bootstrap.seeds() {
                                if let Err(e) = swarm.dial(seed.clone()) {
                                    tracing::warn!(
                                        seed = %seed,
                                        error = %e,
                                        "sync_libp2p: discovery seed dial failed"
                                    );
                                }
                            }
                        }
                        Command::LeaveDiscovery => {
                            if let Err(e) = swarm
                                .behaviour_mut()
                                .discovery
                                .unsubscribe(&gossipsub::IdentTopic::new(DISCOVERY_TOPIC))
                            {
                                tracing::warn!(
                                    error = %e,
                                    "sync_libp2p: discovery topic unsubscribe failed"
                                );
                            }
                            discovery_subscribed = false;
                        }
                        Command::PublishDiscovery(frame, reply) => {
                            let published = swarm
                                .behaviour_mut()
                                .discovery
                                .publish(gossipsub::IdentTopic::new(DISCOVERY_TOPIC), frame)
                                .map(|_| ())
                                .map_err(|e| e.to_string());
                            if reply.send(published).is_err() {
                                tracing::warn!("sync_libp2p: the publish caller is gone");
                            }
                        }
                    }
                }
                Some(action) = internal_rx.recv() => {
                    match action {
                        DriverAction::RespondContacts(channel, response) => {
                            if let Err(response) = swarm
                                .behaviour_mut()
                                .contacts
                                .send_response(channel, response)
                            {
                                // The channel closed before the reply: the
                                // requestor is gone (its own timeout or
                                // disconnect).
                                tracing::warn!(
                                    "sync_libp2p: contacts reply undeliverable; requestor gone"
                                );
                                let _ = response;
                            }
                        }
                        DriverAction::PublishDiscovery(frame) => {
                            if let Err(e) = swarm.behaviour_mut().discovery.publish(
                                gossipsub::IdentTopic::new(DISCOVERY_TOPIC),
                                frame,
                            ) {
                                tracing::warn!(
                                    error = %e,
                                    "sync_libp2p: discovery response publish failed"
                                );
                            }
                        }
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

/// The libp2p `PeerId` a transport-id seed binds — the libp2p leg's
/// transport id, so boot can announce the leg without holding the handle.
pub(crate) fn transport_id_of_seed(seed: [u8; 32]) -> Option<PeerId> {
    Keypair::ed25519_from_bytes(seed)
        .ok()
        .map(|keypair| PeerId::from(keypair.public()))
}

fn build_swarm(keypair: Keypair, lan_seeds: bool) -> Result<Swarm<Behaviour>> {
    // The discovery topic's messages carry the swarm's transport id as their
    // author (Signed): the mesh sees which location sent which sealed frame —
    // a location id by the ruled model, never the Keyhive identity.
    let discovery = gossipsub::Behaviour::new(
        MessageAuthenticity::Signed(keypair.clone()),
        gossipsub::ConfigBuilder::default()
            .build()
            .map_err(|e| anyhow!("sync_libp2p: gossipsub config: {e}"))?,
    )
    .map_err(|e| anyhow!("sync_libp2p: gossipsub behaviour: {e}"))?;
    // LAN seed acquisition (003/013 posture): the mDNS socket attaches only
    // when the opt-in flag is already on at boot; a mid-session toggle takes
    // the socket the next launch (behaviours are fixed at construction)
    // while the topic side joins/leaves live. Attach failure fails the
    // spawn, which the boot logs and continues on iroh from.
    let local_peer_id = PeerId::from(keypair.public());
    let lan_mdns = if lan_seeds {
        Some(
            mdns::tokio::Behaviour::new(mdns::Config::default(), local_peer_id)
                .map_err(|e| anyhow!("sync_libp2p: mDNS attach failed: {e}"))?,
        )
    } else {
        None
    };
    Ok(SwarmBuilder::with_existing_identity(keypair)
        .with_tokio()
        .with_tcp(
            tcp::Config::default().nodelay(true),
            noise::Config::new,
            yamux::Config::default,
        )?
        .with_behaviour(|keypair| Behaviour::new(keypair, discovery, LanSeeds(lan_mdns)))?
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

        let a = spawn(
            [1u8; 32],
            Handlers {
                contacts: echo_responder(),
                discovery: noop_discovery(),
            },
            false,
            a_up_tx,
            a_down_tx,
        )
        .await
        .expect("sync_libp2p: spawn a");
        let b = spawn(
            [2u8; 32],
            Handlers {
                contacts: echo_responder(),
                discovery: noop_discovery(),
            },
            false,
            b_up_tx,
            b_down_tx,
        )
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

    /// A contacts responder that refuses everything, for plumbing tests
    /// that dial without a full card exchange.
    fn refusing_contacts() -> ExchangeResponder {
        Arc::new(|request| {
            Box::pin(async move {
                ExchangeResponse::Err(format!("no contacts exchange in this test: {request:?}"))
            })
        })
    }

    /// A discovery responder that opens nothing, for plumbing tests.
    fn noop_discovery() -> DiscoveryResponder {
        Arc::new(|_frame| Box::pin(async { None }))
    }

    /// The identity hex of an Ed25519 signer seed — the value directory
    /// records hold as `identity_hex`, and the X25519 conversion input.
    fn identity_hex(signer_seed: [u8; 32]) -> String {
        hex::encode(
            ed25519_dalek::SigningKey::from_bytes(&signer_seed)
                .verifying_key()
                .as_bytes(),
        )
    }

    async fn spawn_with(seed: [u8; 32]) -> Handle {
        let (up_tx, _up_rx) = mpsc::channel(16);
        let (down_tx, _down_rx) = mpsc::channel(16);
        spawn(
            seed,
            Handlers {
                contacts: echo_responder(),
                discovery: noop_discovery(),
            },
            false,
            up_tx,
            down_tx,
        )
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
            Handlers {
                contacts: contacts_responder(a_keyhive.hive(), line_a.clone(), a_lines_tx),
                discovery: noop_discovery(),
            },
            false,
            a_up_tx,
            a_down_tx,
        )
        .await
        .expect("sync_libp2p: spawn a");
        let b = spawn(
            [2u8; 32],
            Handlers {
                contacts: contacts_responder(b_keyhive.hive(), line_b, b_lines_tx),
                discovery: noop_discovery(),
            },
            false,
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
                        discovery: false,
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

    /// A discovery pair: hive-backed responders, A knowing B's identity and
    /// B knowing A's, sharing the inbound-line channels.
    #[allow(clippy::type_complexity)]
    async fn discovery_peers() -> (
        Handle,
        Multiaddr,
        crate::keyhive::KeyhiveHandle,
        crate::keyhive::KeyhiveHandle,
        mpsc::Receiver<ConnectionCard>,
        mpsc::Receiver<ConnectionCard>,
        [u8; 32],
        [u8; 32],
    ) {
        let (a_keyhive, a_signer) = crate::keyhive::KeyhiveHandle::create()
            .await
            .map_err(|e| anyhow!("identity-1 mint failed: {e}"))
            .unwrap();
        let (b_keyhive, b_signer) = crate::keyhive::KeyhiveHandle::create()
            .await
            .map_err(|e| anyhow!("identity-2 mint failed: {e}"))
            .unwrap();
        let a_id = identity_hex(a_signer);
        let b_id = identity_hex(b_signer);
        // The ruled key mapping: the keyhive identity IS the signer's
        // Ed25519 public key — the sealed-frame conversion input.
        assert_eq!(a_id, hex::encode(a_keyhive.hive().id().as_bytes()));
        assert_eq!(b_id, hex::encode(b_keyhive.hive().id().as_bytes()));

        let (a_lines_tx, a_lines_rx) = mpsc::channel(16);
        let (b_lines_tx, b_lines_rx) = mpsc::channel(16);
        let line_a = line_for(&a_keyhive.hive());
        let line_b = line_for(&b_keyhive.hive());

        // Live-looking contact resolvers: A's directory holds B, B's holds
        // A. The value is the contact's Ed25519 public (the X25519 input).
        let known_a: Arc<dyn Fn() -> Vec<(String, [u8; 32])> + Send + Sync> =
            Arc::new(move || vec![(b_id.clone(), discovery::identity_bytes(&b_id).unwrap())]);
        let known_b: Arc<dyn Fn() -> Vec<(String, [u8; 32])> + Send + Sync> =
            Arc::new(move || vec![(a_id.clone(), discovery::identity_bytes(&a_id).unwrap())]);
        // Each side announces its own composite legs (the iroh leg here).
        let legs_a: Arc<dyn Fn() -> std::collections::BTreeMap<String, Vec<u8>> + Send + Sync> =
            Arc::new({
                let line_a = line_a.clone();
                move || {
                    std::collections::BTreeMap::from([(
                        discovery::IROH_LEG.to_owned(),
                        discovery::iroh_leg(&line_a).unwrap(),
                    )])
                }
            });
        let legs_b: Arc<dyn Fn() -> std::collections::BTreeMap<String, Vec<u8>> + Send + Sync> =
            Arc::new({
                let line_b = line_b.clone();
                move || {
                    std::collections::BTreeMap::from([(
                        discovery::IROH_LEG.to_owned(),
                        discovery::iroh_leg(&line_b).unwrap(),
                    )])
                }
            });
        let (a_up_tx, _a_up_rx) = mpsc::channel(16);
        let (a_down_tx, _a_down_rx) = mpsc::channel(16);
        let (b_up_tx, _b_up_rx) = mpsc::channel(16);
        let (b_down_tx, _b_down_rx) = mpsc::channel(16);
        let a = spawn(
            [1u8; 32],
            Handlers {
                contacts: refusing_contacts(),
                discovery: discovery_responder(
                    a_signer,
                    a_keyhive.hive(),
                    legs_a,
                    a_lines_tx,
                    known_a,
                ),
            },
            false,
            a_up_tx,
            a_down_tx,
        )
        .await
        .expect("sync_libp2p: spawn a");
        let b = spawn(
            [2u8; 32],
            Handlers {
                contacts: refusing_contacts(),
                discovery: discovery_responder(
                    b_signer,
                    b_keyhive.hive(),
                    legs_b,
                    b_lines_tx,
                    known_b,
                ),
            },
            false,
            b_up_tx,
            b_down_tx,
        )
        .await
        .expect("sync_libp2p: spawn b");
        let b_addr = wait_for_listen(&b).await;
        a.join_discovery(Box::new(KnownAddresses(vec![b_addr.clone()])))
            .await
            .expect("sync_libp2p: join discovery (a)");
        b.join_discovery(Box::new(KnownAddresses(Vec::new())))
            .await
            .expect("sync_libp2p: join discovery (b)");
        (
            a, b_addr, a_keyhive, b_keyhive, a_lines_rx, b_lines_rx, a_signer, b_signer,
        )
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn discovery_re_teaches_a_stale_line() {
        let _ = tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
            .try_init();
        let (a, _b_addr, a_keyhive, _b_keyhive, mut a_lines_rx, mut b_lines_rx, a_signer, b_signer) =
            discovery_peers().await;
        let line_a = line_for(&a_keyhive.hive());
        let line_a_id = line_a.keyhive_id.clone();
        let line_b_id = line_for(&_b_keyhive.hive()).keyhive_id;
        let b_identity = identity_hex(b_signer);
        let known: [(String, [u8; 32]); 1] = [(
            b_identity.clone(),
            discovery::identity_bytes(&b_identity).unwrap(),
        )];
        // The sender's composite legs: the iroh leg (the test's line) only —
        // the libp2p leg travels in the app boot's announcements.
        let our_legs = std::collections::BTreeMap::from([(
            discovery::IROH_LEG.to_owned(),
            discovery::iroh_leg(&line_a).unwrap(),
        )]);

        // The ruled cadence's query for B, sealed to B's identity key.
        let frames = discovery::queries(
            &a_keyhive.hive(),
            &a_signer,
            &identity_hex(a_signer),
            &our_legs,
            &known,
        )
        .await
        .expect("discovery: query build");
        let frame = frames
            .into_iter()
            .next()
            .expect("discovery: one known contact, one frame")
            .expect("seal b's query");
        a.publish_discovery(frame)
            .await
            .expect("sync_libp2p: publish once the mesh formed");

        // B's responder opened the query: A's fresh line lands on B's
        // directory channel, and B's sealed response lands on A's — the
        // stale line re-taught in both directions, from the composite's
        // iroh legs.
        let b_learned = tokio::time::timeout(EXCHANGE_TIMEOUT, b_lines_rx.recv())
            .await
            .expect("sync_libp2p: b never received a's line")
            .expect("channel open");
        assert_eq!(b_learned.keyhive_id, line_a_id, "b learned a's fresh line");
        let a_learned = tokio::time::timeout(EXCHANGE_TIMEOUT, a_lines_rx.recv())
            .await
            .expect("sync_libp2p: a never received b's line")
            .expect("channel open");
        assert_eq!(
            a_learned.keyhive_id, line_b_id,
            "a learned b's fresh line (re-taught)"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn foreign_and_tampered_discovery_frames_stay_dark() {
        let (a, _b_addr, a_keyhive, _b_keyhive, mut a_lines_rx, mut b_lines_rx, a_signer, b_signer) =
            discovery_peers().await;
        let b_ed = discovery::identity_bytes(&identity_hex(b_signer)).unwrap();
        let empty_legs = std::collections::BTreeMap::new();

        // A foreign identity's query, sealed with its own seed: B's
        // try-all-decrypt opens it against no known contact — dark.
        let carol: [u8; 32] = [42u8; 32];
        let foreign = discovery::seal_frame(
            discovery::QUERY_FRAME,
            &carol,
            &b_ed,
            &discovery::DiscoveryPayload {
                sender: identity_hex(carol),
                card: Vec::new(),
                legs: empty_legs.clone(),
                timestamp: discovery::unix_secs(),
            },
        )
        .expect("seal the foreign frame");
        a.publish_discovery(foreign)
            .await
            .expect("sync_libp2p: publish the foreign frame");

        // A tampered valid query (the type byte flipped) is also dark: the
        // flip breaks the AEAD because the type byte is the associated
        // data.
        let mut tampered = discovery::seal_frame(
            discovery::QUERY_FRAME,
            &a_signer,
            &b_ed,
            &discovery::DiscoveryPayload {
                sender: identity_hex(a_signer),
                card: Vec::new(),
                legs: std::collections::BTreeMap::from([(
                    discovery::IROH_LEG.to_owned(),
                    discovery::iroh_leg(&line_for(&a_keyhive.hive())).unwrap(),
                )]),
                timestamp: discovery::unix_secs(),
            },
        )
        .expect("seal the valid frame");
        tampered[0] = discovery::RESPONSE_FRAME;
        a.publish_discovery(tampered)
            .await
            .expect("sync_libp2p: publish the tampered frame");

        // Neither frame reaches the directory channels.
        assert!(
            tokio::time::timeout(Duration::from_millis(400), b_lines_rx.recv())
                .await
                .is_err(),
            "a foreign or tampered query must stay dark"
        );
        assert!(
            tokio::time::timeout(Duration::from_millis(400), a_lines_rx.recv())
                .await
                .is_err(),
            "a foreign or tampered response must stay dark"
        );
    }

    /// Run explicitly on a machine on a real network with multicast
    /// (the iroh LAN test's twin):
    /// `cargo test -p galvanized-nsh discovery_lan -- --ignored --nocapture`.
    ///
    /// No explicit seeds or dials: both transports spawn with LAN seeding
    /// on, join the topic with empty strategies, and the mDNS-discovered
    /// addresses are what forms the mesh — after which the sealed query and
    /// response flow exactly as the headless test proves.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs real multicast on the LAN; run explicitly with --ignored"]
    async fn discovery_lan_mdns_seeds_the_mesh() {
        let _ = tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
            .try_init();
        let (a_keyhive, a_signer) = crate::keyhive::KeyhiveHandle::create()
            .await
            .map_err(|e| anyhow!("identity-1 mint failed: {e}"))
            .unwrap();
        let (b_keyhive, b_signer) = crate::keyhive::KeyhiveHandle::create()
            .await
            .map_err(|e| anyhow!("identity-2 mint failed: {e}"))
            .unwrap();
        let a_id = identity_hex(a_signer);
        let b_id = identity_hex(b_signer);
        let line_a = line_for(&a_keyhive.hive());
        let line_b = line_for(&b_keyhive.hive());

        let (a_lines_tx, mut a_lines_rx) = mpsc::channel(16);
        let (b_lines_tx, mut b_lines_rx) = mpsc::channel(16);
        let (a_up_tx, mut a_up_rx) = mpsc::channel(16);
        let (a_down_tx, _a_down_rx) = mpsc::channel(16);
        let (b_up_tx, mut b_up_rx) = mpsc::channel(16);
        let (b_down_tx, _b_down_rx) = mpsc::channel(16);

        let known_a: Arc<dyn Fn() -> Vec<(String, [u8; 32])> + Send + Sync> = Arc::new({
            let b_id = b_id.clone();
            let b_id_for_entry = b_id.clone();
            move || {
                vec![(
                    b_id_for_entry.clone(),
                    discovery::identity_bytes(&b_id).unwrap(),
                )]
            }
        });
        let known_b: Arc<dyn Fn() -> Vec<(String, [u8; 32])> + Send + Sync> = Arc::new({
            let a_id = a_id.clone();
            let a_id_for_entry = a_id.clone();
            move || {
                vec![(
                    a_id_for_entry.clone(),
                    discovery::identity_bytes(&a_id).unwrap(),
                )]
            }
        });
        let legs_a: Arc<dyn Fn() -> std::collections::BTreeMap<String, Vec<u8>> + Send + Sync> =
            Arc::new({
                let line_a = line_a.clone();
                move || {
                    std::collections::BTreeMap::from([(
                        discovery::IROH_LEG.to_owned(),
                        discovery::iroh_leg(&line_a).unwrap(),
                    )])
                }
            });
        let legs_b: Arc<dyn Fn() -> std::collections::BTreeMap<String, Vec<u8>> + Send + Sync> =
            Arc::new({
                let line_b = line_b.clone();
                move || {
                    std::collections::BTreeMap::from([(
                        discovery::IROH_LEG.to_owned(),
                        discovery::iroh_leg(&line_b).unwrap(),
                    )])
                }
            });

        let a = spawn(
            [1u8; 32],
            Handlers {
                contacts: refusing_contacts(),
                discovery: discovery_responder(
                    a_signer,
                    a_keyhive.hive(),
                    legs_a,
                    a_lines_tx,
                    known_a,
                ),
            },
            true,
            a_up_tx,
            a_down_tx,
        )
        .await
        .expect("sync_libp2p: spawn a");
        let b = spawn(
            [2u8; 32],
            Handlers {
                contacts: refusing_contacts(),
                discovery: discovery_responder(
                    b_signer,
                    b_keyhive.hive(),
                    legs_b,
                    b_lines_tx,
                    known_b,
                ),
            },
            true,
            b_up_tx,
            b_down_tx,
        )
        .await
        .expect("sync_libp2p: spawn b");

        // Both join with empty strategies: mDNS is the seed source.
        a.join_discovery(Box::new(KnownAddresses(Vec::new())))
            .await
            .expect("sync_libp2p: join discovery (a)");
        b.join_discovery(Box::new(KnownAddresses(Vec::new())))
            .await
            .expect("sync_libp2p: join discovery (b)");

        // The mesh forms through the mDNS-discovered addresses; both sides
        // see the connection.
        let a_sees = tokio::time::timeout(Duration::from_secs(60), a_up_rx.recv())
            .await
            .expect("sync_libp2p: a never saw the lan seed connect")
            .expect("channel open");
        let b_sees = tokio::time::timeout(Duration::from_secs(60), b_up_rx.recv())
            .await
            .expect("sync_libp2p: b never saw the lan seed connect")
            .expect("channel open");
        assert_eq!(a_sees, b.peer_id());
        assert_eq!(b_sees, a.peer_id());

        // The sealed exchange flows over the seeded mesh: A's line reaches
        // B, and B's response line comes back.
        let our_legs = std::collections::BTreeMap::from([(
            discovery::IROH_LEG.to_owned(),
            discovery::iroh_leg(&line_a).unwrap(),
        )]);
        let known: [(String, [u8; 32]); 1] =
            [(b_id.clone(), discovery::identity_bytes(&b_id).unwrap())];
        let frames = discovery::queries(
            &a_keyhive.hive(),
            &a_signer,
            &identity_hex(a_signer),
            &our_legs,
            &known,
        )
        .await
        .expect("discovery: query build");
        let frame = frames
            .into_iter()
            .next()
            .expect("discovery: one known contact, one frame")
            .expect("seal b's query");
        a.publish_discovery(frame)
            .await
            .expect("sync_libp2p: publish over the lan-seeded mesh");
        let b_learned = tokio::time::timeout(EXCHANGE_TIMEOUT, b_lines_rx.recv())
            .await
            .expect("sync_libp2p: b never received a's line")
            .expect("channel open");
        assert_eq!(b_learned.keyhive_id, a_id, "b learned a's fresh line");
        let a_learned = tokio::time::timeout(EXCHANGE_TIMEOUT, a_lines_rx.recv())
            .await
            .expect("sync_libp2p: a never received b's line")
            .expect("channel open");
        assert_eq!(a_learned.keyhive_id, b_id, "a learned b's fresh line");
    }
}
