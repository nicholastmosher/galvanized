//! The contacts protocol (`galvanized/contacts/0`), composed onto the same
//! Iroh endpoint as the subduction sync (ticket 003, port of the `yto`
//! arc's `suwl` commit).
//!
//! A ticket exchange consents two peers, but each keyhive also needs the
//! OTHER's **contact card** (the signed prekey operation) before it can
//! `add_member`-grant the peer. The ticket embeds only the Keyhive ID +
//! endpoint — so after a consented introduction, the dialer opens one
//! bi-stream under [`ALPN`], sends its keyhive contact card, and the
//! answering peer registers it and replies with its own. After this both
//! keyhives know both identities' prekey material; the exchange can also
//! succeed on any later dial, so failures are logged, never fatal.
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

/// This app's contacts protocol ALPN.
#[must_use]
pub const ALPN: &[u8] = b"galvanized/contacts/0";

/// Upper bound on one contact card frame: cards are hundreds of bytes.
const MAX_CARD_FRAME: usize = 1024 * 1024;

/// Answers the contacts protocol on incoming connections: reads the
/// dialer's contact card, registers it in this keyhive, and replies with
/// this keyhive's own card.
#[derive(Clone)]
pub(crate) struct CardResponder {
    /// The keyhive cards are generated from and registered into.
    #[allow(dead_code)] // wired into the accept loop with the ALPN routing
    pub(crate) hive: crate::keyhive::Hive,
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
        let peer_id = self
            .hive
            .receive_contact_card(&dialer_card)
            .await
            .map_err(|e| format!("registering the dialer's card failed: {e}"))?;
        tracing::info!(peer_id = %peer_id, "contacts: dialer's card registered");

        let card = self
            .hive
            .generate_contact_card()
            .await
            .map_err(|e| format!("generating our card failed: {e}"))?;
        write_card(&mut send, &card).await?;
        tracing::info!("contacts: our card sent");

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

/// Exchanges contact cards with the peer at `addr`: sends this keyhive's
/// card and processes the peer's reply, so this keyhive learns the peer's
/// prekey material and can grant the peer on documents.
pub(crate) async fn exchange(
    endpoint: &Endpoint,
    addr: &EndpointAddr,
    hive: &crate::keyhive::Hive,
) -> Result<(), String> {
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

    let reply = read_card(&mut recv).await?;
    let peer_id = hive
        .receive_contact_card(&reply)
        .await
        .map_err(|e| format!("registering the peer's card failed: {e}"))?;
    tracing::info!(peer_id = %peer_id, "contacts: peer's card registered");
    Ok(())
}

/// Read one length-prefixed frame and decode it as a contact card.
async fn read_card(recv: &mut RecvStream) -> Result<ContactCard, String> {
    let mut len_bytes = [0u8; 4];
    read_exact(recv, &mut len_bytes).await?;
    let len = u32::from_be_bytes(len_bytes) as usize;
    if len > MAX_CARD_FRAME {
        return Err(format!("contact card frame too large: {len}"));
    }
    let mut bytes = vec![0u8; len];
    read_exact(recv, &mut bytes).await?;
    ContactCard::from_bytes(&bytes).map_err(|_| "invalid contact card".to_string())
}

/// Write one length-prefixed frame with a contact card's bytes.
async fn write_card(send: &mut SendStream, card: &ContactCard) -> Result<(), String> {
    let bytes = card.to_bytes();
    let len = u32::try_from(bytes.len()).map_err(|_| "contact card too large".to_string())?;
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
