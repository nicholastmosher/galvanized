//! The contacts protocol (`galvanized/contacts/0`), composed onto the same
//! Iroh endpoint as the subduction sync (ticket 003, port of the `yto`
//! arc's `suwl` commit).
//!
//! The contacts protocol (`galvanized/contacts/0`), composed onto the same
//! Iroh endpoint as the subduction sync (ticket 003, port of the `yto`
//! arc's `suwl` commit).
//!
//! A ticket exchange consents two peers, but each keyhive also needs the
//! OTHER's **contact card** (the signed prekey operation) before it can
//! `add_member`-grant the peer. The ticket embeds only the Keyhive ID +
//! endpoint — so after a consented introduction, the dialer opens one
//! bi-stream under [`ALPN`], sends its keyhive contact card **and its
//! endpoint line** (`ConnectionCard`: this endpoint's current "phone
//! number", ticket 003 item C), and the answering peer registers both and
//! replies with its own card and line. After this both keyhives know both
//! identities' prekey material AND both sides hold each other's current
//! endpoint line — so a peer who rotated their number re-teaches it to
//! every contact on their first dial, and the answering side of a fresh
//! introduction can warm-redial too. The exchange can also succeed on any
//! later dial, so failures are logged, never fatal.
//!
//! The address-book state itself is NOT here: this tree keeps contacts in
//! the synced directory document (ticket 008 Q5-a). This module is the
//! transport-side machinery only.

use iroh::{
    Endpoint, EndpointAddr,
    endpoint::{RecvStream, SendStream},
    protocol::{AcceptError, ProtocolHandler},
};
use keyhive_core::contact_card::ContactCard;

use crate::sync::ConnectionCard;

/// This app's contacts protocol ALPN.
#[must_use]
pub const ALPN: &[u8] = b"galvanized/contacts/0";

/// Upper bound on one frame (contact card or endpoint line): cards are
/// hundreds of bytes.
const MAX_CARD_FRAME: usize = 1024 * 1024;

/// Answers the contacts protocol on incoming connections: reads the
/// dialer's contact card + endpoint line, registers the card in this
/// keyhive, delivers the line to the app (which records it against known
/// contacts), and replies with this keyhive's own card and line.
#[derive(Clone)]
pub(crate) struct CardResponder {
    /// The endpoint whose current address rides our reply: the dialer
    /// learns our phone number here (ticket 003 item C).
    pub(crate) endpoint: Endpoint,
    /// The keyhive cards are generated from and registered into.
    pub(crate) hive: crate::keyhive::Hive,
    /// Delivers the dialer's endpoint line to the app's address book.
    pub(crate) peer_tickets: tokio::sync::mpsc::Sender<ConnectionCard>,
}

impl std::fmt::Debug for CardResponder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CardResponder").finish_non_exhaustive()
    }
}

impl ProtocolHandler for CardResponder {
    async fn accept(&self, connection: iroh::endpoint::Connection) -> Result<(), AcceptError> {
        tracing::info!("contacts: card exchange accepted");
        let (send, recv) = connection
            .accept_bi()
            .await
            .map_err(AcceptError::from_err)?;
        self.handle_card_exchange(send, recv)
            .await
            .map_err(|e| AcceptError::from_err(std::io::Error::other(e.to_string())))
    }

    async fn shutdown(&self) {}
}

impl CardResponder {
    /// One card-exchange round trip on an accepted bi-stream.
    async fn handle_card_exchange(
        &self,
        mut send: SendStream,
        mut recv: RecvStream,
    ) -> Result<(), String> {
        let dialer_card = read_card(&mut recv).await?;
        let dialer_line = read_line(&mut recv).await?;
        let peer_id = self
            .hive
            .receive_contact_card(&dialer_card)
            .await
            .map_err(|e| format!("registering the dialer's card failed: {e}"))?;
        tracing::info!(peer_id = %peer_id, "contacts: dialer's card registered");

        // Hand the dialer's current endpoint line to the app. The accept
        // loop must never block on the app draining this, so try (drop on
        // a full buffer rather than stall the protocol).
        if let Err(e) = self.peer_tickets.try_send(dialer_line) {
            tracing::warn!(
                error = %e,
                "contacts: delivering the dialer's endpoint line failed"
            );
        }

        let card = self
            .hive
            .generate_contact_card()
            .await
            .map_err(|e| format!("generating our card failed: {e}"))?;
        write_card(&mut send, &card).await?;
        tracing::info!("contacts: our card sent");

        let our_line = ConnectionCard {
            keyhive_id: hex::encode(self.hive.id().as_bytes()),
            endpoints: vec![crate::sync::endpoint_addr_of(&self.endpoint)],
        };
        write_line(&mut send, &our_line).await?;
        tracing::info!("contacts: our endpoint line sent");

        // Hold the connection open until the dialer has read our reply:
        // dropping now would tear the stream down mid-read on their
        // side. Any end — EOF, error, or the 2s grace expiring — means
        // the exchange is done.
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
        let mut buf = [0u8; 64];
        loop {
            match tokio::time::timeout_at(deadline, recv.read(&mut buf)).await {
                Ok(Ok(Some(0))) | Ok(Ok(None)) | Ok(Err(_)) | Err(_) => break,
                Ok(Ok(Some(_))) => continue,
            }
        }
        Ok(())
    }
}

/// Exchanges cards with the peer at `addr`: sends this keyhive's card and
/// this endpoint's current line, registers the peer's reply card so this
/// keyhive learns their prekey material, and returns the peer's current
/// line — which the caller re-aims its stored ticket onto (a peer who
/// rotated teaches their new number on this dial).
pub(crate) async fn exchange(
    endpoint: &Endpoint,
    addr: &EndpointAddr,
    hive: &crate::keyhive::Hive,
    our_line: &ConnectionCard,
) -> Result<ConnectionCard, String> {
    tracing::info!("contacts: exchanging cards");
    let connection = endpoint
        .connect(addr.clone(), ALPN)
        .await
        .map_err(|e| format!("contacts protocol connection failed: {e}"))?;
    let (send, recv) = connection
        .open_bi()
        .await
        .map_err(|e| format!("contacts protocol stream failed: {e}"))?;

    let mut send = send;
    let mut recv = recv;
    let card = hive
        .generate_contact_card()
        .await
        .map_err(|e| format!("generating our card failed: {e}"))?;
    write_card(&mut send, &card).await?;
    write_line(&mut send, our_line).await?;

    let reply = read_card(&mut recv).await?;
    let peer_id = hive
        .receive_contact_card(&reply)
        .await
        .map_err(|e| format!("registering the peer's card failed: {e}"))?;
    tracing::info!(peer_id = %peer_id, "contacts: peer's card registered");
    let peer_line = read_line(&mut recv).await?;
    Ok(peer_line)
}

/// Read one length-prefixed frame and decode it as a contact card.
async fn read_card(recv: &mut RecvStream) -> Result<ContactCard, String> {
    let bytes = read_frame(recv).await?;
    ContactCard::from_bytes(&bytes).map_err(|_| "invalid contact card".to_string())
}

/// Read one length-prefixed frame and decode it as an endpoint line.
async fn read_line(recv: &mut RecvStream) -> Result<ConnectionCard, String> {
    let bytes = read_frame(recv).await?;
    serde_json::from_slice(&bytes).map_err(|_| "invalid endpoint line".to_string())
}

/// Read one length-prefixed frame of at most [`MAX_CARD_FRAME`] bytes.
async fn read_frame(recv: &mut RecvStream) -> Result<Vec<u8>, String> {
    let mut len_bytes = [0u8; 4];
    read_exact(recv, &mut len_bytes).await?;
    let len = u32::from_be_bytes(len_bytes) as usize;
    if len > MAX_CARD_FRAME {
        return Err(format!("exchange frame too large: {len}"));
    }
    let mut bytes = vec![0u8; len];
    read_exact(recv, &mut bytes).await?;
    Ok(bytes)
}

/// Write one length-prefixed frame with a contact card's bytes.
async fn write_card(send: &mut SendStream, card: &ContactCard) -> Result<(), String> {
    write_frame(send, card.to_bytes()).await
}

/// Write one length-prefixed frame with an endpoint line's JSON bytes.
async fn write_line(send: &mut SendStream, line: &ConnectionCard) -> Result<(), String> {
    let bytes = serde_json::to_vec(line).map_err(|e| format!("encoding the line failed: {e}"))?;
    write_frame(send, bytes).await
}

/// Write one length-prefixed frame with the given bytes.
async fn write_frame(send: &mut SendStream, bytes: Vec<u8>) -> Result<(), String> {
    let len = u32::try_from(bytes.len()).map_err(|_| "exchange frame too large".to_string())?;
    send.write_all(&len.to_be_bytes())
        .await
        .map_err(|e| e.to_string())?;
    send.write_all(&bytes).await.map_err(|e| e.to_string())?;
    Ok(())
}

/// Fill `buf` from `recv`, which reads in chunks.
async fn read_exact(recv: &mut RecvStream, buf: &mut [u8]) -> Result<(), String> {
    let mut done = 0;
    while done < buf.len() {
        let Some(chunk) = recv
            .read(&mut buf[done..])
            .await
            .map_err(|e| format!("reading card frame failed: {e}"))?
        else {
            return Err("card frame ended early".to_string());
        };
        done += chunk;
    }
    Ok(())
}
