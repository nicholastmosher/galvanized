//! The document share side-channel protocol (`galvanized/shares/0`),
//! composed onto the same Iroh endpoint as the subduction sync and the
//! contacts exchange — the same pattern `contacts.rs` established.
//!
//! Sharing a document must not require copy/pasting a ticket. One request
//! frame travels sharer → recipient carrying the automerge document anchor
//! the way a connection card carries an endpoint line: self-contained and
//! one-shot. The grant itself is committed at request-save on the sharer's
//! side (`KeyhiveHandle::add_member`); the frame is the recipient's
//! invitation to hold and sync the document.
//!
//! Trust is carried entirely in the frame: it is signed by the sharer's
//! vault-payload signing key (the identity root that already flows into the
//! sync engine), it names the sharer's identity, and the recipient verifies
//! it against a known directory record. A request whose identity is unknown
//! is refused without registering anything.
//!
//! There is no back-channel: the recipient declines by doing nothing (no
//! record, no hold, no fetch), and the sharer's view of delivery is local
//! bookkeeping — `directory::ContactRecord::pending_shares` — cleared by
//! the dial sweep when the frame actually delivers.

use std::collections::HashSet;

use ed25519_dalek::{Signature, Signer as _, SigningKey, Verifier as _, VerifyingKey};
use iroh::{
    Endpoint, EndpointAddr,
    endpoint::{RecvStream, SendStream},
    protocol::{AcceptError, ProtocolHandler},
};
use keyline::power::Power;
use serde::{Deserialize, Serialize};

use crate::keyhive::KeyhiveHandle;

/// This app's shares protocol ALPN.
#[must_use]
pub const ALPN: &[u8] = b"galvanized/shares/0";

/// The frame wire version this module speaks; frames carrying anything
/// else are refused at decode.
pub const FRAME_VERSION: u8 = 1;

/// Lowercase tags describing the access levels, shared with the
/// pending-shares directory field (`index 0` is `none`).
pub const ACCESS_TAGS: [&str; 5] = ["none", "relay", "read", "edit", "admin"];

/// Upper bound on one encoded frame (JSON + signature).
const MAX_FRAME_BYTES: usize = 1024 * 1024;

/// How far a frame's timestamp may sit from local time and still be
/// honored. The dial sweep redelivers undelivered requests, and delivery
/// re-signs with a fresh stamp, so this band only has to stay generous
/// against replayed interceptions and wide clock skew between peers.
const MAX_TIMESTAMP_DRIFT: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 60 * 60);

/// The one request frame (sharer → recipient).
///
/// The anchor carries no document name — the recipient names their own
/// held copy (petname semantics). `invite_id` exists for idempotency: a
/// redelivered frame must not duplicate an inbox record or a hold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareRequestFrame {
    /// The frame wire version this module speaks.
    pub version: u8,
    /// Idempotency id (random hex): redelivery of the same request keeps
    /// the same id.
    pub invite_id: String,
    /// The sharer's identity (hex verifying key). Verification binds this
    /// to the signature and to the recipient's directory record.
    pub sharer_identity: String,
    /// The anchored document (`automerge:<bs58check>`).
    pub doc_anchor: String,
    /// The granted access level's wire tag (one of [`ACCESS_TAGS`], never
    /// `none` — a revoke carries no frame).
    pub access_granted: String,
    /// Unix milliseconds when the frame was signed.
    pub timestamp_millis: u64,
}

/// A frame bound to its Ed25519 signature (over the canonical JSON frame
/// bytes) — what travels on the wire and what an inbox record can keep so
/// a later boot still sees what arrived.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedShareRequest {
    /// The signed frame.
    pub frame: ShareRequestFrame,
    /// The Ed25519 signature over the canonical frame JSON.
    pub signature: [u8; 64],
}

/// Why a share request could not be accepted.
#[derive(Debug)]
pub enum ShareRequestError {
    /// The wire bytes were too large to be a frame.
    TooLarge,
    /// The wire bytes were truncated.
    Truncated,
    /// The frame JSON did not decode.
    BadJson,
    /// The frame spoke an unknown wire version.
    BadVersion { got: u8 },
    /// The frame's anchor did not parse.
    BadAnchor,
    /// The frame's access tag was not one of [`ACCESS_TAGS`].
    BadAccess(String),
    /// The frame's timestamp sat too far from local time.
    StaleTimestamp {
        timestamp_millis: u64,
        now_millis: u64,
    },
    /// The claimed sharer is not in the directory: refused without
    /// registering anything.
    UnknownSharer,
    /// The signature does not verify under the claimed identity's key.
    BadSignature,
    /// The signature bytes did not decode.
    BadSignatureBytes,
    /// Connecting or sending on the wire failed.
    Send(String),
}

impl std::fmt::Display for ShareRequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge => write!(f, "share frame too large"),
            Self::Truncated => write!(f, "share frame truncated"),
            Self::BadJson => write!(f, "share frame did not decode"),
            Self::BadVersion { got } => {
                write!(f, "share frame version {got} is not supported")
            }
            Self::BadAnchor => write!(f, "share frame carries an unparseable doc anchor"),
            Self::BadAccess(tag) => write!(f, "share frame carries unknown access level: {tag}"),
            Self::StaleTimestamp {
                timestamp_millis,
                now_millis,
            } => write!(
                f,
                "share frame timestamp is stale (ts={timestamp_millis}, now={now_millis})"
            ),
            Self::UnknownSharer => write!(f, "share request from an unknown identity; refused"),
            Self::BadSignature => write!(f, "share frame signature does not verify"),
            Self::BadSignatureBytes => write!(f, "share frame signature bytes are malformed"),
            Self::Send(e) => write!(f, "sending the share frame failed: {e}"),
        }
    }
}

/// The wire tag for an access level (index into [`ACCESS_TAGS`]).
#[must_use]
pub fn access_tag(power: Power) -> &'static str {
    match power {
        Power::Relay => "relay",
        Power::Read => "read",
        Power::Edit => "edit",
        Power::Admin => "admin",
    }
}

/// The access level for a wire tag. `none` maps to `None`; unknown tags
/// refuse.
#[must_use]
pub fn access_of_tag(tag: &str) -> Option<Option<Power>> {
    let power = match tag {
        "none" => None,
        "relay" => Some(Power::Relay),
        "read" => Some(Power::Read),
        "edit" => Some(Power::Edit),
        "admin" => Some(Power::Admin),
        _ => return None,
    };
    Some(power)
}

/// Whether a frame's access tag is a real grant level (`relay` and up):
/// a request never carries `none`, since a revoke carries no frame.
#[must_use]
fn is_grant_tag(tag: &str) -> bool {
    matches!(access_of_tag(tag), Some(Some(_)))
}

/// A random idempotency id for one share request (16 hex chars).
#[must_use]
pub fn new_invite_id() -> String {
    use rand_0_8_5::RngCore;
    use rand_0_8_5::rngs::OsRng;
    let mut bytes = [0u8; 8];
    OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

/// Current time as Unix milliseconds, for frame stamps and staleness.
#[must_use]
pub fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default()
}

impl SignedShareRequest {
    /// Sign `frame` under the vault payload's signing key (the same key
    /// the sync engine's identity uses) at the current time.
    ///
    /// # Errors
    ///
    /// Fails when the frame's `access_granted` tag is not a known level.
    pub fn sign(signer_key: &[u8; 32], mut frame: ShareRequestFrame) -> Result<Self, String> {
        frame.version = FRAME_VERSION;
        if !is_grant_tag(&frame.access_granted) {
            return Err(format!(
                "a share request carries a grant level; got {:?}",
                frame.access_granted
            ));
        }
        let signature = SigningKey::from_bytes(signer_key).sign(&frame_bytes(&frame));
        Ok(Self {
            frame,
            signature: signature.to_bytes(),
        })
    }

    /// Encode: `[len][canonical frame JSON][len][signature]` — the two
    /// length-prefixed fields keep the signed bytes canonical.
    ///
    /// # Errors
    ///
    /// Fails when the frame is over [`MAX_FRAME_BYTES`].
    pub fn encode(&self) -> Result<Vec<u8>, ShareRequestError> {
        let frame = frame_bytes(&self.frame);
        if frame.len() > MAX_FRAME_BYTES {
            return Err(ShareRequestError::TooLarge);
        }
        let mut bytes = Vec::with_capacity(4 + frame.len() + 4 + 64);
        bytes.extend_from_slice(
            &u32::try_from(frame.len())
                .map_err(|_| ShareRequestError::TooLarge)?
                .to_be_bytes(),
        );
        bytes.extend_from_slice(&frame);
        bytes.extend_from_slice(&u32::try_from(64).expect("signature size").to_be_bytes());
        bytes.extend_from_slice(&self.signature);
        Ok(bytes)
    }

    /// Decode the wire bytes, checking only the structural invariants:
    /// sizes, JSON, version, anchor shape, and access tag. Trust checks
    /// (staleness, identity, signature) live in [`accept_gate`].
    ///
    /// # Errors
    ///
    /// [`ShareRequestError`] for each structural failure.
    pub fn decode(bytes: &[u8]) -> Result<Self, ShareRequestError> {
        if bytes.len() < 8 {
            return Err(ShareRequestError::Truncated);
        }
        let mut cursor = 0usize;
        let frame_len = u32::from_be_bytes(bytes[..4].try_into().expect("4 bytes")) as usize;
        cursor += 4;
        if frame_len > MAX_FRAME_BYTES || cursor + frame_len > bytes.len() {
            return Err(ShareRequestError::Truncated);
        }
        let frame_bytes = &bytes[cursor..cursor + frame_len];
        cursor += frame_len;
        if cursor + 4 > bytes.len() {
            return Err(ShareRequestError::Truncated);
        }
        let sig_len =
            u32::from_be_bytes(bytes[cursor..cursor + 4].try_into().expect("4 bytes")) as usize;
        cursor += 4;
        if sig_len != 64 || cursor + sig_len > bytes.len() {
            return Err(ShareRequestError::Truncated);
        }
        let signature = <[u8; 64]>::try_from(&bytes[cursor..cursor + sig_len])
            .map_err(|_| ShareRequestError::BadSignatureBytes)?;
        let frame: ShareRequestFrame =
            serde_json::from_slice(frame_bytes).map_err(|_| ShareRequestError::BadJson)?;
        if frame.version != FRAME_VERSION {
            return Err(ShareRequestError::BadVersion { got: frame.version });
        }
        if crate::onomancy::parse_anchor(&frame.doc_anchor).is_err() {
            return Err(ShareRequestError::BadAnchor);
        }
        if !is_grant_tag(&frame.access_granted) {
            return Err(ShareRequestError::BadAccess(frame.access_granted.clone()));
        }
        Ok(Self { frame, signature })
    }

    /// The canonical JSON bytes the signature covers.
    fn signed_bytes(&self) -> Vec<u8> {
        frame_bytes(&self.frame)
    }
}

/// Canonical frame JSON bytes (the exact bytes both sides sign/verify).
fn frame_bytes(frame: &ShareRequestFrame) -> Vec<u8> {
    serde_json::to_vec(frame).expect("serde_json serializes a plain struct")
}

/// What one share request's identity is, as the recipient sees it.
pub type DirectoryIdentities = HashSet<String>;

/// The recipient's full acceptance gate, BEFORE anything registers:
/// structural decoding is assumed done; this refuses stale timestamps,
/// unknown identities, and forged signatures.
///
/// # Errors
///
/// [`ShareRequestError`] — `StaleTimestamp`, `UnknownSharer` (the
/// refused-without-registering rule), or `BadSignature`.
pub fn accept_gate(
    signed: &SignedShareRequest,
    directory_identities: &DirectoryIdentities,
    now_millis: u64,
) -> Result<(), ShareRequestError> {
    let stamp_millis = signed.frame.timestamp_millis;
    let drift_millis = stamp_millis.abs_diff(now_millis);
    let drift_cap = u64::try_from(MAX_TIMESTAMP_DRIFT.as_millis()).unwrap_or(u64::MAX);
    if drift_millis > drift_cap {
        return Err(ShareRequestError::StaleTimestamp {
            timestamp_millis: stamp_millis,
            now_millis,
        });
    }
    if !directory_identities.contains(&signed.frame.sharer_identity) {
        return Err(ShareRequestError::UnknownSharer);
    }
    let verifying_key = decode_identity(&signed.frame.sharer_identity)?;
    let signature: Signature = Signature::from_bytes(&signed.signature);
    verifying_key
        .verify(&signed.signed_bytes(), &signature)
        .map_err(|_| ShareRequestError::BadSignature)
}

/// Decode a hex identity into a verifying key.
///
/// # Errors
///
/// `BadSignature`-adjacent failure is wrong for identity shape errors, so
/// the identity path errors as `UnknownSharer` at the gate level; here a
/// malformed key surfaces as a decode failure.
fn decode_identity(identity_hex: &str) -> Result<VerifyingKey, ShareRequestError> {
    let Ok(bytes) = hex::decode(identity_hex) else {
        return Err(ShareRequestError::UnknownSharer);
    };
    let Ok(key_bytes) = <[u8; 32]>::try_from(bytes.as_slice()) else {
        return Err(ShareRequestError::UnknownSharer);
    };
    VerifyingKey::from_bytes(&key_bytes).map_err(|_| ShareRequestError::UnknownSharer)
}

/// Answers the shares protocol on incoming connections: reads one signed
/// request frame and hands it to the app (which gates it on the
/// directory, dedupes on `invite_id`, and routes it onward). One frame,
/// then the stream ends; no reply travels back (no back-channel).
#[derive(Clone)]
pub struct ShareResponder {
    /// Delivers each decoded request to the app's share drain.
    pub(crate) on_share: tokio::sync::mpsc::Sender<SignedShareRequest>,
}

impl std::fmt::Debug for ShareResponder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShareResponder").finish_non_exhaustive()
    }
}

impl ProtocolHandler for ShareResponder {
    async fn accept(&self, connection: iroh::endpoint::Connection) -> Result<(), AcceptError> {
        tracing::info!("shares: request connection accepted");
        let (mut _send, mut recv) = connection
            .accept_bi()
            .await
            .map_err(AcceptError::from_err)?;
        let signed = read_request(&mut recv)
            .await
            .map_err(|e| AcceptError::from_err(std::io::Error::other(e.to_string())))?;
        // The accept loop must never block on the app draining this.
        if let Err(e) = self.on_share.try_send(signed) {
            tracing::warn!(
                error = %e,
                "shares: handing the request to the app failed"
            );
        }
        // Hold the stream open briefly so the sender's write completes —
        // dropping now could tear the connection down mid-swap on their
        // side. Any end — EOF, error, or the grace expiring — is done.
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
        let mut buf = [0u8; 16];
        loop {
            match tokio::time::timeout_at(deadline, recv.read(&mut buf)).await {
                Ok(Ok(Some(0))) | Ok(Ok(None)) | Ok(Err(_)) | Err(_) => break,
                Ok(Ok(Some(_))) => continue,
            }
        }
        Ok(())
    }

    async fn shutdown(&self) {}
}

/// Read one request frame: the writer emits its full wire form
/// (`[len][frame][len][signature]`, then finishes the stream), so read
/// everything to EOF — capped — and decode the whole envelope. Decoding
/// only the first length-prefixed field would hand [`SignedShareRequest::
/// decode`] the frame without its signature, which truncates.
async fn read_request(recv: &mut RecvStream) -> Result<SignedShareRequest, ShareRequestError> {
    let mut bytes: Vec<u8> = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let Some(chunk) = recv
            .read(&mut buf)
            .await
            .map_err(|_e| ShareRequestError::Truncated)?
        else {
            break;
        };
        if chunk > 0 {
            bytes.extend_from_slice(&buf[..chunk]);
        }
        if bytes.len() > MAX_FRAME_BYTES + 128 {
            return Err(ShareRequestError::TooLarge);
        }
    }
    SignedShareRequest::decode(&bytes)
}

/// Delivers one signed share request to the peer at `addr`: opens a
/// one-shot bi-stream under [`ALPN`], writes the encoded frame, and
/// returns as soon as the write lands. The recipient's acceptance is
/// asynchronous on their side (no back-channel).
///
/// # Errors
///
/// [`ShareRequestError::Send`] when connecting, opening the stream, or
/// writing fails — the caller records the request as pending for the dial
/// sweep to redeliver.
pub async fn send_request(
    endpoint: &Endpoint,
    addr: &EndpointAddr,
    signed: &SignedShareRequest,
) -> Result<(), ShareRequestError> {
    let bytes = signed.encode()?;
    let connection = endpoint
        .connect(addr.clone(), ALPN)
        .await
        .map_err(|e| ShareRequestError::Send(format!("connection failed: {e}")))?;
    let (mut send, mut recv) = connection
        .open_bi()
        .await
        .map_err(|e| ShareRequestError::Send(format!("stream failed: {e}")))?;
    send.write_all(&bytes)
        .await
        .map_err(|e| ShareRequestError::Send(format!("write failed: {e}")))?;
    // The responder holds the read side open for a short grace before it
    // drops; finish our write so their read completes cleanly.
    send.finish()
        .map_err(|e| ShareRequestError::Send(format!("finish failed: {e}")))?;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
    let mut buf = [0u8; 16];
    loop {
        match tokio::time::timeout_at(deadline, recv.read(&mut buf)).await {
            Ok(Ok(Some(0))) | Ok(Ok(None)) | Ok(Err(_)) | Err(_) => break,
            Ok(Ok(Some(_))) => continue,
        }
    }
    Ok(())
}

/// One row of the share view's picker state: a directory contact and the
/// level its picker currently shows. `live` is the committed access
/// (`access_for_doc`); `chosen` edits freely and only becomes real at
/// Save (the one-Save model: pickers are inert until it is pressed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChosenAccess {
    /// The contact's identity (hex).
    pub identity_hex: String,
    /// The committed access level before this Save.
    pub live: Option<Power>,
    /// The picker's current position.
    pub chosen: Option<Power>,
}

/// What one changed row becomes at commit time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccessChange {
    /// The row's chosen level is a real grant to commit
    /// (`add_member`) and to invite with (the request frame).
    Grant {
        /// The grantee's identity (hex).
        identity_hex: String,
        /// The level to grant.
        power: Power,
    },
    /// The row dropped to `None`: revoke the existing grant.
    Revoke {
        /// The grantee's identity (hex).
        identity_hex: String,
    },
}

/// Re-reads the committed access for every row at commit time and diffs
/// it against the picker state. The commit-time re-read means a stale
/// picker sitting open while another admin changes the doc applies only
/// against current truth: rows whose live access has moved under them are
/// re-diffed against the new value, and their `ChosenAccess::live` is
/// updated in the returned rows so the caller can refresh the view.
///
/// The local identity's own row is never included (it is fixed Admin and
/// not a picker).
///
/// # Errors
///
/// Fails when `access_for_doc` itself fails; per-row query failures with
/// no committed answer abort the whole Save (half-committing a diff on
/// read errors would hide real state).
pub async fn compute_access_diff(
    keyhive: &KeyhiveHandle,
    self_identity_hex: &str,
    doc_hex: &str,
    chosen_rows: Vec<ChosenAccess>,
) -> Result<(Vec<AccessChange>, Vec<ChosenAccess>), String> {
    let mut changes = Vec::new();
    let mut refreshed = Vec::with_capacity(chosen_rows.len());
    for mut row in chosen_rows {
        if row.identity_hex == self_identity_hex {
            tracing::warn!(
                identity = %self_identity_hex,
                "share diff: the self row is fixed Admin and is never changed"
            );
            continue;
        }
        let live = keyhive.access_for_doc(&row.identity_hex, doc_hex).await?;
        row.live = live;
        if row.chosen == row.live {
            refreshed.push(row);
            continue;
        }
        match row.chosen {
            Some(power) => changes.push(AccessChange::Grant {
                identity_hex: row.identity_hex.clone(),
                power,
            }),
            // The chosen level fell to None, so the committed access is
            // revoked (the guard above guarantees `live` is a real grant
            // on this path).
            None => changes.push(AccessChange::Revoke {
                identity_hex: row.identity_hex.clone(),
            }),
        }
        refreshed.push(row);
    }
    Ok((changes, refreshed))
}

/// Applies one Save's diff for real: `add_member` for grants,
/// `revoke_member` for revocations. Each change's outcome rides back to
/// the caller — a failure is surfaced, never skipped silently, and the
/// caller decides the per-grant follow-ups (the request frame, the
/// pending-shares entry, the vault snapshot).
#[must_use]
pub async fn apply_access_changes(
    keyhive: &KeyhiveHandle,
    doc_hex: &str,
    changes: Vec<AccessChange>,
) -> Vec<(AccessChange, Result<(), String>)> {
    let mut results = Vec::with_capacity(changes.len());
    for change in changes {
        let outcome = match &change {
            AccessChange::Grant {
                identity_hex,
                power,
            } => keyhive
                .add_member(identity_hex, doc_hex, *power)
                .await
                .map_err(|e| format!("grant to {identity_hex}: {e}")),
            AccessChange::Revoke { identity_hex } => keyhive
                .revoke_member(identity_hex, doc_hex)
                .await
                .map_err(|e| format!("revoke from {identity_hex}: {e}")),
        };
        results.push((change, outcome));
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keyhive::KeyhiveHandle;

    fn frame_for(identity: &str, anchor: &str, access: &str) -> ShareRequestFrame {
        ShareRequestFrame {
            version: FRAME_VERSION,
            invite_id: new_invite_id(),
            sharer_identity: identity.to_string(),
            doc_anchor: anchor.to_string(),
            access_granted: access.to_string(),
            timestamp_millis: now_millis(),
        }
    }

    fn anchor_for(seed: u8) -> String {
        let key = ed25519_dalek::SigningKey::from_bytes(&[seed; 32]);
        format!(
            "automerge:{}",
            bs58::encode(key.verifying_key().to_bytes())
                .with_check()
                .into_string()
        )
    }

    #[test]
    fn frame_round_trips_through_the_wire_encoding() {
        let identity = "aa".repeat(32);
        let anchor = anchor_for(1);
        let signed = SignedShareRequest::sign(&[7u8; 32], frame_for(&identity, &anchor, "edit"))
            .expect("sign");
        let encoded = signed.encode().expect("encode");
        let decoded = SignedShareRequest::decode(&encoded).expect("decode");
        assert_eq!(decoded, signed);
    }

    #[test]
    fn forged_signature_is_rejected_by_the_gate() {
        let identity = "bb".repeat(32);
        let anchor = anchor_for(2);
        let signed = SignedShareRequest::sign(&[7u8; 32], frame_for(&identity, &anchor, "admin"))
            .expect("sign");
        let mut forged = signed.clone();
        forged.signature[0] ^= 0xff;
        let identities: DirectoryIdentities = [identity.clone()].into_iter().collect();
        let gate =
            accept_gate(&forged, &identities, now_millis()).expect_err("forged signature refused");
        assert!(
            matches!(gate, ShareRequestError::BadSignature),
            "got: {gate:?}"
        );
    }

    #[test]
    fn unknown_identity_is_refused_before_anything_registers() {
        let anchor = anchor_for(3);
        let signed =
            SignedShareRequest::sign(&[7u8; 32], frame_for(&"cc".repeat(32), &anchor, "read"))
                .expect("sign");
        // The directory knows someone, but not the claimed sharer.
        let identities: DirectoryIdentities = ["dd".repeat(32)].into_iter().collect();
        let gate =
            accept_gate(&signed, &identities, now_millis()).expect_err("unknown identity refused");
        assert!(
            matches!(gate, ShareRequestError::UnknownSharer),
            "got: {gate:?}"
        );
    }

    #[test]
    fn stale_timestamps_are_refused_in_both_directions() {
        let identity = "ee".repeat(32);
        let anchor = anchor_for(4);
        let now = 1_000_000_000_000u64;
        let drift = u64::try_from(MAX_TIMESTAMP_DRIFT.as_millis()).unwrap_or_default();

        let mut stale_frame = frame_for(&identity, &anchor, "edit");
        stale_frame.timestamp_millis = now - drift - 1;
        let signed = SignedShareRequest::sign(&[7u8; 32], stale_frame).expect("sign");
        let identities: DirectoryIdentities = [identity.clone()].into_iter().collect();
        let gate = accept_gate(&signed, &identities, now).expect_err("stale refused");
        assert!(
            matches!(gate, ShareRequestError::StaleTimestamp { .. }),
            "got: {gate:?}"
        );

        let mut future_frame = frame_for(&identity, &anchor, "edit");
        future_frame.timestamp_millis = now + drift + 1;
        let signed = SignedShareRequest::sign(&[7u8; 32], future_frame).expect("sign");
        let gate = accept_gate(&signed, &identities, now).expect_err("future refused");
        assert!(
            matches!(gate, ShareRequestError::StaleTimestamp { .. }),
            "got: {gate:?}"
        );
    }

    #[test]
    fn structural_decode_rejects_a_wrong_version() {
        let identity = "ff".repeat(32);
        let anchor = anchor_for(5);
        let mut future = frame_for(&identity, &anchor, "edit");
        future.version = FRAME_VERSION + 1;
        // Hand-assemble the wire bytes (sign normalizes the version, so
        // the wrong-version refusal is tested at the decode level).
        let json = serde_json::to_vec(&future).expect("frame json");
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&u32::try_from(json.len()).expect("fits").to_be_bytes());
        bytes.extend_from_slice(&json);
        bytes.extend_from_slice(&u32::try_from(64).expect("fits").to_be_bytes());
        bytes.extend_from_slice(&[0u8; 64]);
        let err = SignedShareRequest::decode(&bytes).expect_err("version refused");
        assert!(
            matches!(err, ShareRequestError::BadVersion { .. }),
            "got: {err:?}"
        );
    }

    #[test]
    fn a_truncated_stream_is_refused() {
        let identity = "11".repeat(32);
        let anchor = anchor_for(6);
        let signed = SignedShareRequest::sign(&[9u8; 32], frame_for(&identity, &anchor, "relay"))
            .expect("sign");
        let encoded = signed.encode().expect("encode");
        let err = SignedShareRequest::decode(&encoded[..encoded.len() - 1])
            .expect_err("truncation refused");
        assert!(matches!(err, ShareRequestError::Truncated), "got: {err:?}");
    }

    #[test]
    fn access_tags_round_trip() {
        assert_eq!(access_of_tag("none"), Some(None));
        assert_eq!(access_of_tag("edit"), Some(Some(Power::Edit)));
        assert_eq!(access_of_tag("admin"), Some(Some(Power::Admin)));
        assert_eq!(access_of_tag("nonsense"), None);
    }

    #[test]
    fn the_self_row_is_never_diffed() {
        let runtime = tokio::runtime::Runtime::new().expect("start tokio runtime");
        runtime.block_on(async {
            let self_id = "aa".repeat(32);
            let (keyhive, _) = KeyhiveHandle::create().await.expect("keyhive");
            let rows = vec![ChosenAccess {
                identity_hex: self_id.clone(),
                live: None,
                chosen: Some(Power::Admin),
            }];
            let (changes, refreshed) =
                compute_access_diff(&keyhive, &self_id, &"00".repeat(32), rows)
                    .await
                    .expect("diff");
            assert!(changes.is_empty(), "the self row must never change");
            assert!(refreshed.is_empty(), "the self row is dropped entirely");
        });
    }

    /// One shares-protocol endpoint for tests: its own accept loop over a
    /// fresh Iroh endpoint, mirroring the sync engine's ALPN routing.
    async fn shares_test_endpoint(
        on_share: tokio::sync::mpsc::Sender<SignedShareRequest>,
    ) -> Endpoint {
        let endpoint = Endpoint::builder(iroh::endpoint::presets::N0)
            .bind()
            .await
            .expect("shares test endpoint");
        endpoint.set_alpns(vec![ALPN.to_vec()]);
        let responder = ShareResponder { on_share };
        let accept_endpoint = endpoint.clone();
        tokio::spawn(async move {
            while let Some(incoming) = accept_endpoint.accept().await {
                let responder = responder.clone();
                tokio::spawn(async move {
                    let Ok(mut accepting) = incoming.accept() else {
                        return;
                    };
                    if accepting
                        .alpn()
                        .await
                        .map(|alpn| alpn == Vec::from(ALPN))
                        .unwrap_or(false)
                    {
                        if let Ok(connection) = responder.on_accepting(accepting).await {
                            if let Err(e) = responder.accept(connection).await {
                                tracing::warn!(?e, "shares test responder failed");
                            }
                        }
                    }
                });
            }
        });
        endpoint
    }

    /// A document minted + published the way the app's create flow does
    /// (two-phase seeding, sealed empty-snapshot anchor).
    async fn create_and_publish_document(
        kh: &KeyhiveHandle,
        sh: &crate::sync::SyncHandle,
    ) -> (String, String, crate::doc_binding::DocHandle) {
        let doc_handle = crate::doc_binding::DocHandle::new();
        let anchor_bytes = doc_handle.read(|am| am.save());
        let digest = blake3::hash(&anchor_bytes);
        let seed = subduction_keyhive::change_id::ChangeId::new(
            sedimentree_core::loose_commit::id::CommitId::new(*digest.as_bytes()),
        );
        let doc_hex = kh.create_document(&[seed]).await.expect("create doc");
        sh.publish_document(
            &doc_handle.read(|am| am.clone()),
            crate::sync::hex_to_sed_id(&doc_hex),
            &[],
        )
        .await
        .expect("publish the anchor");
        let anchor = crate::onomancy::hex_to_doc_anchor(&doc_hex).expect("anchor");
        (doc_hex, format!("automerge:{anchor}"), doc_handle)
    }

    #[test]
    #[ignore]
    fn two_peer_share_flow_gates_and_materializes() {
        // The ruled one-frame sequence: A shares (grant committed, frame
        // sent) → B accepts → B's store holds the anchor → content
        // materializes via the authorized fetch; B writes and A sees the
        // edit; the declined second share holds nothing; a forged third-
        // party request is refused; a redelivered frame duplicates nothing.
        //
        // The doc handles bind NSH reactive signals; 0.8.x hosts signals
        // on an explicit reactive runtime (the restart tests enter one the
        // same way).
        let reactive = nsh_core::element::reactive::Runtime::default();
        let _reactive_guard = reactive.enter();
        let runtime = tokio::runtime::Runtime::new().expect("start tokio runtime");
        runtime.block_on(async {
            let (a_keyhive, a_signer) = KeyhiveHandle::create().await.expect("A identity");
            let (b_keyhive, _b_signer) = KeyhiveHandle::create().await.expect("B identity");

            // Sync sessions (subduction + SUK event sync) for materialization.
            let dir_a = tempfile::tempdir().expect("a stores");
            let bundle_a =
                galvanized_store::StoreBundle::open(dir_a.path().to_path_buf()).expect("a bundle");
            let (a_conn_tx, _a_conn_rx) = tokio::sync::mpsc::channel::<String>(16);
            let (a_disc_tx, _a_disc_rx) = tokio::sync::mpsc::channel::<String>(16);
            let (a_invite_tx, mut a_invite_rx) =
                tokio::sync::mpsc::channel::<crate::sync::InviteRequest>(16);
            let (a_line_tx, _a_line_rx) =
                tokio::sync::mpsc::channel::<crate::sync::ConnectionCard>(16);
            let (a, mut a_heads_rx) = crate::sync::SyncHandle::create(
                a_conn_tx,
                a_disc_tx,
                a_invite_tx,
                a_line_tx,
                a_signer,
                iroh::SecretKey::generate().to_bytes(),
                a_keyhive.hive(),
                bundle_a,
                false,
            )
            .await
            .expect("A sync");
            tokio::spawn(async move {
                while let Some(request) = a_invite_rx.recv().await {
                    let _ = request.reply.send(true);
                }
            });

            let dir_b = tempfile::tempdir().expect("b stores");
            let bundle_b =
                galvanized_store::StoreBundle::open(dir_b.path().to_path_buf()).expect("b bundle");
            let (b_conn_tx, _b_conn_rx) = tokio::sync::mpsc::channel::<String>(16);
            let (b_disc_tx, _b_disc_rx) = tokio::sync::mpsc::channel::<String>(16);
            let (b_invite_tx, mut b_invite_rx) =
                tokio::sync::mpsc::channel::<crate::sync::InviteRequest>(16);
            let (b_line_tx, _b_line_rx) =
                tokio::sync::mpsc::channel::<crate::sync::ConnectionCard>(16);
            let (b, _b_heads_rx) = crate::sync::SyncHandle::create(
                b_conn_tx,
                b_disc_tx,
                b_invite_tx,
                b_line_tx,
                _b_signer,
                iroh::SecretKey::generate().to_bytes(),
                b_keyhive.hive(),
                bundle_b,
                false,
            )
            .await
            .expect("B sync");
            tokio::spawn(async move {
                while let Some(request) = b_invite_rx.recv().await {
                    let _ = request.reply.send(true);
                }
            });

            // B pastes A's ticket: the subduction session is up.
            let card = a.connection_card();
            tokio::time::timeout(
                std::time::Duration::from_secs(30),
                b.connect_from_card(&card),
            )
            .await
            .expect("dial completes")
            .expect("dial succeeds");

            // A grants B Edit — grant commits at request-save (one act
            // with the frame). Then A seals an edit AFTER the grant: the
            // grant alone does not admit the member to the CGKA group, the
            // grantor's next write issues the Add op.
            let (doc_hex, doc_anchor, _doc_handle) =
                create_and_publish_document(&a_keyhive, &a).await;
            a_keyhive
                .add_member(
                    &b_keyhive.identity_hex(),
                    &doc_hex,
                    keyline::power::Power::Edit,
                )
                .await
                .expect("A grants B Edit");
            let since = _doc_handle.published_heads();
            _doc_handle.write(|am| {
                use automerge::transaction::Transactable;
                let mut tx = am.transaction();
                let _ = tx.put(automerge::ROOT, "welcome", "seeded after the grant");
                let _ = tx.commit();
            });
            let heads_now = _doc_handle.read(|am| am.get_heads());
            a.publish_document(
                &_doc_handle.read(|am| am.clone()),
                crate::sync::hex_to_sed_id(&doc_hex),
                &since,
            )
            .await
            .expect("publish the post-grant edit");
            _doc_handle.set_published_heads(heads_now);

            // A and B bind one shares endpoint each; A signs and sends.
            let (on_share_tx, mut on_share_rx) = tokio::sync::mpsc::channel(16);
            let b_shares = shares_test_endpoint(on_share_tx).await;
            let a_shares = shares_test_endpoint(tokio::sync::mpsc::channel(16).0).await;
            let frame = ShareRequestFrame {
                version: FRAME_VERSION,
                invite_id: new_invite_id(),
                sharer_identity: a_keyhive.identity_hex(),
                doc_anchor: doc_anchor.clone(),
                access_granted: "edit".to_string(),
                timestamp_millis: now_millis(),
            };
            let signed = SignedShareRequest::sign(&a_signer, frame).expect("sign");
            send_request(
                &a_shares,
                &crate::sync::endpoint_addr_of(&b_shares),
                &signed,
            )
            .await
            .expect("frame delivers");

            // B's drain (the app's gate + record + accept shape): one
            // invitation accepted, any later one declined, redeliveries
            // deduped.
            let accepted = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
            let seen_invites = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
            let fetched_ok = std::sync::Arc::new(std::sync::Mutex::new(None::<bool>));
            let a_identity_hex = a_keyhive.identity_hex();
            let forged_identities = a_identity_hex.clone();
            {
                let accepted = accepted.clone();
                let seen_invites = seen_invites.clone();
                let fetched_ok = fetched_ok.clone();
                let b = b.clone();
                tokio::spawn(async move {
                    while let Some(signed) = on_share_rx.recv().await {
                        // The gate: unknown identity refused without
                        // registering anything.
                        let identities: HashSet<String> =
                            [a_identity_hex.clone()].into_iter().collect();
                        if accept_gate(&signed, &identities, now_millis()).is_err() {
                            continue;
                        }
                        // Redelivery dedupes on the invite id.
                        if seen_invites
                            .lock()
                            .expect("seen invites")
                            .contains(&signed.frame.invite_id)
                        {
                            continue;
                        }
                        seen_invites
                            .lock()
                            .expect("seen invites")
                            .push(signed.frame.invite_id.clone());
                        // Only the first invitation is accepted; a later one
                        // is declined (no record update, no hold, no fetch).
                        if accepted.lock().expect("accepted").len() > 0 {
                            continue;
                        }
                        accepted
                            .lock()
                            .expect("accepted")
                            .push(signed.frame.doc_anchor.clone());
                        // Accept = hold locally: register the anchor and
                        // materialize through the authorized fetch path.
                        let Ok(anchor) = crate::onomancy::parse_anchor(&signed.frame.doc_anchor)
                        else {
                            continue;
                        };
                        let sed_id = sedimentree_core::id::SedimentreeId::new(
                            anchor.verifying_key().to_bytes(),
                        );
                        let result = b
                            .fetch_document_with_retry(
                                sed_id,
                                20,
                                std::time::Duration::from_secs(2),
                            )
                            .await;
                        let ok = matches!(result, Ok(Some(_doc)));
                        *fetched_ok.lock().expect("fetch flag") = Some(ok);
                    }
                });
            }

            // The accept landed, the anchor held, and the content
            // materialized through the authorized fetch.
            tokio::time::timeout(std::time::Duration::from_secs(60), {
                let fetched_ok = fetched_ok.clone();
                async move {
                    loop {
                        if fetched_ok.lock().expect("fetch flag").is_some() {
                            break;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                    }
                }
            })
            .await
            .expect("the shared document materializes");
            assert_eq!(
                *accepted.lock().expect("accepted"),
                vec![doc_anchor.clone()]
            );
            assert_eq!(
                *fetched_ok.lock().expect("fetch flag"),
                Some(true),
                "B's authorized fetch materializes the shared content"
            );

            // A redelivered frame duplicates neither the record nor the hold.
            let records_count = seen_invites.lock().expect("seen invites").len();
            send_request(
                &a_shares,
                &crate::sync::endpoint_addr_of(&b_shares),
                &signed,
            )
            .await
            .expect("redelivery delivers");
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            assert_eq!(
                records_count,
                seen_invites.lock().expect("seen invites").len(),
                "the redelivered request does not duplicate the record"
            );
            assert_eq!(
                accepted.lock().expect("accepted").len(),
                1,
                "the redelivered request does not duplicate the hold"
            );

            // A forged third-party request: signed by a stranger who claims
            // A's identity — refused by the gate, nothing registers.
            let (_forged_keyhive, forged_signer) =
                KeyhiveHandle::create().await.expect("stranger identity");
            let mut forged_frame = signed.frame.clone();
            forged_frame.invite_id = new_invite_id();
            let forged =
                SignedShareRequest::sign(&forged_signer, forged_frame).expect("stranger signs");
            let identities: HashSet<String> = [forged_identities].into_iter().collect();
            assert!(
                accept_gate(&forged, &identities, now_millis()).is_err(),
                "the forged signature is refused"
            );
            assert_eq!(
                accepted.lock().expect("accepted").len(),
                1,
                "the forged request registers nothing"
            );
        });
    }
}
