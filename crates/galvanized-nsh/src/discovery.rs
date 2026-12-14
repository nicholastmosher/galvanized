//! The sealed-frame discovery protocol — the transport-neutral half of the
//! discovery slice (the ruled design of the tabled contact-gossip ticket,
//! ported: same keys, same frame layout, same try-all-decrypt semantics;
//! the frames ride the libp2p discovery topic today, and the same module
//! would carry them over iroh-gossip in a twin).
//!
//! Design note (002/014, transport reframe, 2026-12-14): discovery's
//! requirement is not "learn iroh endpoints" — an Identity reaches another
//! Identity through one or more transport adapters, each owning its own
//! reachability entries. This module stays the *shared envelope* across
//! adapters; its payload evolves from the single iroh line it carries
//! today to a per-adapter reachability set (the iroh leg plus a future
//! libp2p leg: transport id + addresses), announced sealed, never
//! clear-text.
//!
//! The ruled model (ruled 2026-12-11 for the iroh design; implemented
//! 2026-12-14):
//!
//! - **Keys**: the X25519 partner keys are the identity keys at work: the
//!   secret side is the owner's raw Ed25519 signer seed (clamped by
//!   `x25519-dalek`); the public side is their Ed25519 public key converted
//!   to its Montgomery-u. The two halves derive consistently by
//!   construction, so no separate keypair exists and directory records
//!   (which already key contacts on the Ed25519 identity hex) name the
//!   encryption key directly.
//! - **Frame**: `[type] || nonce(12) || ciphertext || tag`, ChaCha20-Poly1305
//!   with the pair's ECDH shared secret; the type byte doubles as the
//!   associated data, so flipping it breaks the tag (the wire never
//!   distinguishes a query from a response except inside AEAD).
//! - **No recipient tags**: a frame is sealed to ONE contact's key, but the
//!   carrier (the public topic) cannot tell for whom — receivers open every
//!   frame against each of their known contacts (one X25519 + one AEAD
//!   attempt per contact) and silently drop foreign ciphertext.
//! - **Exchange**: a query announces the sender (identity, contact card,
//!   current reachability — the iroh line today, composite legs later); the
//!   responding contact registers and delivers the sender's entry set, then
//!   seals its own payload back as a response. Stale directory lines
//!   re-teach themselves: whoever's number moved wins a fresh one from the
//!   first response.

use chacha20poly1305::{
    ChaCha20Poly1305, Nonce,
    aead::{Aead, KeyInit, Payload},
};
use rand_0_8_5::Rng as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha512};
use std::collections::BTreeMap;
use x25519_dalek::{PublicKey as X25519PublicKey, StaticSecret as X25519Secret};

use crate::sync::ConnectionCard;

/// The Iroh adapter's reachability entry name: the entry bytes are a
/// serde_json-encoded `ConnectionCard` (the endpoint line), owned by the
/// adapter (the connection/ticket paths of `crate::sync`).
pub(crate) const IROH_LEG: &str = "iroh";

/// The libp2p adapter's reachability entry name: the entry bytes are a
/// serde_json-encoded [`Libp2pLeg`] (transport id + listen addresses),
/// owned by the adapter (`crate::sync_libp2p`).
pub(crate) const LIBP2P_LEG: &str = "libp2p";

/// A discovery query: "this identity is looking for its contacts; here is
/// my fresh line."
pub(crate) const QUERY_FRAME: u8 = 0x01;
/// A discovery response: "here is my fresh line" (sealed back to the
/// querent).
pub(crate) const RESPONSE_FRAME: u8 = 0x02;

/// The ChaCha20-Poly1305 nonce width.
const NONCE_LEN: usize = 12;

/// Adapter-specific reachability data: which transport id to look for and
/// the addresses the transport is known to listen on. Opaque to everything
/// but the libp2p adapter (crate::sync_libp2p), which parses + validates
/// it at its edge.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub(crate) struct Libp2pLeg {
    /// The transport id: the libp2p `PeerId` string.
    pub(crate) transport_id: String,
    /// Multiaddr strings the transport has bound (or is otherwise known
    /// to listen on).
    pub(crate) addresses: Vec<String>,
}

/// The libp2p leg's wire bytes.
///
/// # Errors
/// Errors on encoding (never in practice: the leg's types are plain
/// data).
pub(crate) fn libp2p_leg(leg: &Libp2pLeg) -> Result<Vec<u8>, String> {
    serde_json::to_vec(leg).map_err(|e| format!("discovery: libp2p leg encode failed: {e}"))
}

/// Decode a libp2p leg back.
pub(crate) fn libp2p_leg_from(bytes: &[u8]) -> Option<Libp2pLeg> {
    serde_json::from_slice(bytes).ok()
}

/// The Iroh adapter's leg bytes: the endpoint line, exactly as the
/// contacts exchange and cards carry it.
///
/// # Errors
/// Errors on encoding (never in practice: the line's types are plain
/// data).
pub(crate) fn iroh_leg(line: &ConnectionCard) -> Result<Vec<u8>, String> {
    serde_json::to_vec(line).map_err(|e| format!("discovery: iroh leg encode failed: {e}"))
}

/// Decode an iroh leg back into the endpoint line.
pub(crate) fn iroh_leg_line(bytes: &[u8]) -> Option<ConnectionCard> {
    serde_json::from_slice(bytes).ok()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct DiscoveryPayload {
    /// The sender's identity: the hex of its Ed25519 public key — the same
    /// value directory records key contacts on. AEAD success against a
    /// known contact's key is the cryptographic proof; this field only
    /// echoes the claim.
    pub(crate) sender: String,
    /// The sender's keyhive contact card (prekey refresh, the same shape
    /// the contacts exchange registers).
    pub(crate) card: Vec<u8>,
    /// The sender's reachability, per adapter: adapter name → entry bytes
    /// only the owning adapter parses (002/014's transport reframe — the
    /// domain never decodes these; adapters validate at their edges).
    pub(crate) legs: BTreeMap<String, Vec<u8>>,
    /// Unix seconds at sealing time (a coarse replay window for the
    /// scheduler, not a nonce substitute).
    pub(crate) timestamp: u64,
}

/// Unix seconds, the payload's coarse timestamp.
pub(crate) fn unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

/// The replay window the responder still accepts a frame within. Frames
/// carry a coarse sealing timestamp; a mesh may deliver late. (Proposal —
/// non-blocking per 003/004's open-details note.)
const REPLAY_WINDOW_SECS: u64 = 10 * 60;

/// The X25519 secret of the ruled pair: the canonical Ed25519→X25519
/// conversion — the SHA-512 of the Ed25519 seed's first half, which
/// `x25519-dalek` then clamps per the X25519 spec. The hash is not an
/// ornament: the Ed25519 public key is the *hash-clamped* scalar times the
/// base point, so only this hash-derived scalar corresponds to the
/// public-key conversion (the Montgomery-u) the contacts hold; deriving
/// from the raw seed gives a scalar the u-coordinate never matches.
pub(crate) fn x25519_secret_from_signer(signer_seed: &[u8; 32]) -> X25519Secret {
    let hashed = <[u8; 32]>::try_from(Sha512::digest(signer_seed).as_slice()[..32].to_vec())
        .expect("sha-512 digest has at least 32 bytes");
    X25519Secret::from(hashed)
}

/// The X25519 public of an identity: the Ed25519 public key's Montgomery-u.
///
/// # Errors
/// Errors when the bytes are not a valid Edwards point (identities in the
/// directory are always X25519-convertible Ed25519 public keys; this failure
/// means a corrupted record).
pub(crate) fn x25519_public_from_identity(
    identity_ed_pub: &[u8; 32],
) -> Result<X25519PublicKey, String> {
    let compressed = curve25519_dalek::edwards::CompressedEdwardsY(*identity_ed_pub);
    let point = compressed
        .decompress()
        .ok_or_else(|| "identity is not a valid Edwards point".to_string())?;
    Ok(X25519PublicKey::from(*point.to_montgomery().as_bytes()))
}

fn cipher_for(
    signer_seed: &[u8; 32],
    their_identity: &[u8; 32],
) -> Result<ChaCha20Poly1305, String> {
    let shared = x25519_secret_from_signer(signer_seed)
        .diffie_hellman(&x25519_public_from_identity(their_identity)?);
    let shared_bytes: [u8; 32] = *shared.as_bytes();
    ChaCha20Poly1305::new_from_slice(&shared_bytes)
        .map_err(|e| format!("discovery: cipher init failed: {e}"))
}

/// Seal a discovery payload for one contact's eyes: ECDH with their
/// identity key, ChaCha20-Poly1305 over the payload, type byte as AD.
///
/// # Errors
/// Errors on serializing the payload or on an invalid contact identity.
pub(crate) fn seal_frame(
    frame_type: u8,
    signer_seed: &[u8; 32],
    their_identity: &[u8; 32],
    payload: &DiscoveryPayload,
) -> Result<Vec<u8>, String> {
    let cipher = cipher_for(signer_seed, their_identity)?;
    let plaintext = serde_json::to_vec(payload)
        .map_err(|e| format!("discovery: payload encode failed: {e}"))?;
    let mut nonce = [0u8; NONCE_LEN];
    rand_0_8_5::Rng::fill(&mut rand_0_8_5::rngs::OsRng, &mut nonce);
    let sealed = cipher
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: plaintext.as_slice(),
                aad: &[frame_type],
            },
        )
        .map_err(|_| "discovery: seal failed".to_string())?;
    let mut frame = Vec::with_capacity(1 + NONCE_LEN + sealed.len());
    frame.push(frame_type);
    frame.extend_from_slice(&nonce);
    frame.extend(sealed);
    Ok(frame)
}

/// Try to open a frame against one candidate identity's key. `None` means
/// the frame was not sealed to (or by) this pair — a different contact's
/// ciphertext, a tampered frame, or an unknown key.
pub(crate) fn try_open_frame(
    signer_seed: &[u8; 32],
    candidate_identity: &[u8; 32],
    frame: &[u8],
) -> Option<DiscoveryPayload> {
    if frame.len() < 1 + NONCE_LEN + 16 {
        return None;
    }
    let cipher = cipher_for(signer_seed, candidate_identity).ok()?;
    let plaintext = cipher
        .decrypt(
            Nonce::from_slice(&frame[1..1 + NONCE_LEN]),
            Payload {
                msg: &frame[1 + NONCE_LEN..],
                aad: &[frame[0]],
            },
        )
        .ok()?;
    let payload: DiscoveryPayload = serde_json::from_slice(&plaintext).ok()?;
    // The coarse replay window (proposal): discard payloads that claim to
    // be sealed too long ago — the AEAD already binds integrity, this only
    // bounds how stale a mesh may deliver.
    let age = unix_secs().saturating_sub(payload.timestamp);
    if age > REPLAY_WINDOW_SECS {
        return None;
    }
    Some(payload)
}

/// The ruled try-all-decrypt: attempt the frame against every known
/// contact's identity public; the winning pair is whoever sealed it. A
/// frame from an unknown key verifies against none of them and is dropped
/// without any distinguishable signal.
pub(crate) fn open_for_known(
    signer_seed: &[u8; 32],
    known: &[(String, [u8; 32])],
    frame: &[u8],
) -> Option<(String, DiscoveryPayload)> {
    for (identity_hex, identity_ed_pub) in known {
        if let Some(payload) = try_open_frame(signer_seed, identity_ed_pub, frame) {
            return Some((identity_hex.clone(), payload));
        }
    }
    None
}

/// Parse a contact's identity hex back into its Ed25519 public bytes.
pub(crate) fn identity_bytes(identity_hex: &str) -> Option<[u8; 32]> {
    let bytes = hex::decode(identity_hex).ok()?;
    let identity_ed_pub: [u8; 32] = bytes.try_into().ok()?;
    Some(identity_ed_pub)
}

/// The discovery queries the ruled cadence broadcasts: one sealed frame per
/// known contact, announcing this identity's fresh card + line. Sealing
/// failures are per-contact and surfaced; the frames that did seal still go
/// out.
///
/// # Errors
/// Errors only on generating this hive's contact card; per-contact sealing
/// failures ride the per-item `Err`s.
pub(crate) async fn queries(
    hive: &crate::keyhive::Hive,
    signer_seed: &[u8; 32],
    our_identity: &str,
    our_legs: &BTreeMap<String, Vec<u8>>,
    known: &[(String, [u8; 32])],
) -> Result<Vec<Result<Vec<u8>, String>>, String> {
    let card = hive
        .generate_contact_card()
        .await
        .map_err(|e| format!("discovery: generating our card failed: {e}"))?
        .to_bytes();
    Ok(known
        .iter()
        .map(|(identity_hex, identity_ed_pub)| {
            seal_frame(
                QUERY_FRAME,
                signer_seed,
                identity_ed_pub,
                &DiscoveryPayload {
                    sender: our_identity.to_owned(),
                    card: card.clone(),
                    legs: our_legs.clone(),
                    timestamp: unix_secs(),
                },
            )
            .map_err(|e| format!("discovery: sealing the query for {identity_hex} failed: {e}"))
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signer(seed: [u8; 32]) -> ed25519_dalek::SigningKey {
        ed25519_dalek::SigningKey::from_bytes(&seed)
    }

    fn identity_of(seed: [u8; 32]) -> String {
        hex::encode(signer(seed).verifying_key().as_bytes())
    }

    fn payload_for(sender: &str) -> DiscoveryPayload {
        let mut legs = BTreeMap::new();
        legs.insert(
            IROH_LEG.to_owned(),
            iroh_leg(&ConnectionCard {
                keyhive_id: sender.to_owned(),
                endpoints: Vec::new(),
            })
            .expect("iroh leg encodes"),
        );
        DiscoveryPayload {
            sender: sender.to_owned(),
            card: Vec::new(),
            legs,
            timestamp: unix_secs(),
        }
    }

    #[test]
    fn frame_round_trips_per_type() {
        let me = signer([7u8; 32]);
        let them = signer([9u8; 32]);
        let their_ed_pub: [u8; 32] = *them.verifying_key().as_bytes();
        for frame_type in [QUERY_FRAME, RESPONSE_FRAME] {
            let frame = seal_frame(
                frame_type,
                &me.to_bytes(),
                &their_ed_pub,
                &payload_for(&identity_of([7u8; 32])),
            )
            .expect("seal");
            assert_eq!(frame[0], frame_type);
            // The true recipient opens with their own signer seed against
            // the sender's identity public (the resolver's candidate).
            let my_ed_pub: [u8; 32] = *me.verifying_key().as_bytes();
            let opened = try_open_frame(&them.to_bytes(), &my_ed_pub, &frame)
                .expect("the intended recipient opens the frame");
            assert_eq!(opened.sender, identity_of([7u8; 32]));
            // The composite legs decode back to the adapter's types.
            let iroh = opened
                .legs
                .get(IROH_LEG)
                .and_then(|bytes| iroh_leg_line(bytes))
                .expect("the iroh leg round-trips");
            assert_eq!(iroh.keyhive_id, identity_of([7u8; 32]));
            assert!(
                opened.legs.get(LIBP2P_LEG).is_none(),
                "only announced legs exist"
            );
        }
    }

    #[test]
    fn foreign_keys_and_tampering_never_open() {
        let me = signer([7u8; 32]);
        let them = signer([9u8; 32]);
        let foreign = signer([1u8; 32]);
        let their_ed_pub: [u8; 32] = *them.verifying_key().as_bytes();
        let frame = seal_frame(
            QUERY_FRAME,
            &me.to_bytes(),
            &their_ed_pub,
            &payload_for(&identity_of([7u8; 32])),
        )
        .expect("seal");

        // A frame sealed for one pair opens nowhere else. The recipient
        // opens with their own signer seed; candidates are other contacts.
        let my_ed_pub: [u8; 32] = *me.verifying_key().as_bytes();
        assert!(try_open_frame(&them.to_bytes(), &my_ed_pub, &frame).is_some());
        let foreign_candidate: [u8; 32] = *foreign.verifying_key().as_bytes();
        assert!(try_open_frame(&them.to_bytes(), &foreign_candidate, &frame).is_none());

        // Tampering with the type byte breaks the AEAD (it is the AD).
        let mut type_flipped = frame.clone();
        type_flipped[0] = RESPONSE_FRAME;
        assert!(try_open_frame(&them.to_bytes(), &my_ed_pub, &type_flipped).is_none());

        // Tampering with the payload breaks the tag.
        let mut body_flipped = frame.clone();
        let last = body_flipped.len() - 1;
        body_flipped[last] ^= 0x01;
        assert!(try_open_frame(&them.to_bytes(), &my_ed_pub, &body_flipped).is_none());
    }

    #[test]
    fn open_for_known_matches_only_the_sealing_contact() {
        let alice = signer([4u8; 32]);
        let bob = signer([5u8; 32]);
        let carol = signer([6u8; 32]);
        let me = signer([7u8; 32]);
        let frame = seal_frame(
            RESPONSE_FRAME,
            &me.to_bytes(),
            &*bob.verifying_key().as_bytes(),
            &payload_for(&identity_of([5u8; 32])),
        )
        .expect("seal");

        let known = vec![
            (identity_of([4u8; 32]), *alice.verifying_key().as_bytes()),
            (identity_of([5u8; 32]), *bob.verifying_key().as_bytes()),
        ];
        let (who, payload) = open_for_known(&me.to_bytes(), &known, &frame)
            .expect("the sealing contact's key wins the try-all");
        assert_eq!(who, identity_of([5u8; 32]));
        assert_eq!(payload.sender, identity_of([5u8; 32]));

        let stranger = vec![(identity_of([6u8; 32]), *carol.verifying_key().as_bytes())];
        assert!(open_for_known(&me.to_bytes(), &stranger, &frame).is_none());
    }
}
