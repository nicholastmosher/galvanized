//! libp2p-backed transport seam for the peer-to-peer sync layer.
//!
//! Feature-gated: the default build runs the iroh transport in `crate::sync`
//! unchanged; enabling the `libp2p` feature additionally compiles this
//! module. The seam is a command-queue + event-drain split — one background
//! task owns the `Swarm`, callers hold a [`Handle`], issue dial commands,
//! and consume connection events through channels — so the transport stays
//! behind the seam and out of app code.
//!
//! The transport id: callers pass the persisted secret held in the vault
//! payload; the public half is this swarm's `PeerId` — the libp2p
//! transport's "phone number". Identity (Keyhive) and location (transports)
//! are separate keys, so this id is minted independently of the signer,
//! exactly like the iroh endpoint secret, and stays stable across restarts.
//!
//! This skeleton proves the runtime plumbing: the tokio transport, ping +
//! identify behaviours, and the channel bridge. Discovery is
//! dial-the-address; LAN (mDNS) and the sync/contacts protocols land in
//! later slices.

use std::time::Duration;

use anyhow::{Result, anyhow};
use libp2p::{
    Multiaddr, PeerId, Swarm, SwarmBuilder,
    futures::StreamExt,
    identify,
    identity::Keypair,
    noise, ping,
    swarm::{NetworkBehaviour, SwarmEvent},
    tcp, yamux,
};
use tokio::sync::{mpsc, watch};

/// Agent string the identify behaviour advertises for this experiment
/// transport.
const AGENT_VERSION: &str = "galvanized-nsh-libp2p/0.1.0";

#[derive(NetworkBehaviour)]
struct Behaviour {
    /// Liveness rounds over established connections.
    ping: ping::Behaviour,
    /// Peer metadata (agent version, supported protocols) after connect.
    identify: identify::Behaviour,
}

impl Behaviour {
    fn new(keypair: &Keypair) -> Self {
        Self {
            ping: ping::Behaviour::new(ping::Config::new()),
            identify: identify::Behaviour::new(identify::Config::new(
                AGENT_VERSION.to_owned(),
                keypair.public().clone(),
            )),
        }
    }
}

/// Commands the caller can issue to the driver task.
enum Command {
    /// Dial the target (no peer id known; the handshake verifies identity).
    Dial(Multiaddr),
}

/// Port to the libp2p driver task.
///
/// The clone-able senders mean several callers can dial concurrently, as
/// with the iroh handle's channels.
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
}

/// Spawn the libp2p driver bound to loopback, reporting connections through
/// the given channels. The seed is the vault payload's transport id: the
/// same seed binds the same `PeerId` across restarts.
pub(crate) async fn spawn(
    transport_id_seed: [u8; 32],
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
    let (listen_addr_tx, listen_addr_rx) = watch::channel(None);

    tokio::spawn(async move {
        loop {
            tokio::select! {
                event = swarm.select_next_some() => {
                    match event {
                        SwarmEvent::NewListenAddr { address, .. } => {
                            listen_addr_tx.send_replace(Some(address));
                        }
                        SwarmEvent::ConnectionEstablished { peer_id, .. } => {
                            tracing::info!(peer = %peer_id, "sync_libp2p: peer connected");
                            if on_connected.send(peer_id).await.is_err() {
                                tracing::warn!("sync_libp2p: connected channel closed");
                            }
                        }
                        SwarmEvent::ConnectionClosed {
                            peer_id,
                            num_established: 0,
                            ..
                        } => {
                            tracing::info!(peer = %peer_id, "sync_libp2p: peer disconnected");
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

fn build_swarm(keypair: Keypair) -> Result<Swarm<Behaviour>> {
    Ok(SwarmBuilder::with_existing_identity(keypair)
        .with_tokio()
        .with_tcp(
            tcp::Config::default().nodelay(true),
            noise::Config::new,
            yamux::Config::default,
        )?
        .with_behaviour(|keypair| Behaviour::new(keypair))?
        .build())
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

    #[tokio::test(flavor = "multi_thread")]
    async fn two_peer_loopback_connect_reports_on_both_sides() {
        const CONNECT_TIMEOUT_SECS: u64 = 30;

        let (a_up_tx, mut a_up_rx) = mpsc::channel(16);
        let (a_down_tx, _a_down_rx) = mpsc::channel(16);
        let (b_up_tx, mut b_up_rx) = mpsc::channel(16);
        let (b_down_tx, _b_down_rx) = mpsc::channel(16);

        let a = spawn([1u8; 32], a_up_tx, a_down_tx)
            .await
            .expect("sync_libp2p: spawn a");
        let b = spawn([2u8; 32], b_up_tx, b_down_tx)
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
        spawn(seed, up_tx, down_tx)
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
