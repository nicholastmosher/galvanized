//! Keyhive identity and document management.
//!
//! Wraps the Ink & Switch [`keyhive_core`] stack in a simplified API for
//! Galvanized's NSH prototype. The [`KeyhiveHandle`] owns a `Keyhive`
//! instance with in-memory storage (prototype-grade; vault-backed later)
//! and exposes the basic identity operations: creating an identity,
//! exchanging contact cards, and creating documents.
//!
//! # Architecture
//!
//! The `Keyhive` type is heavily generic (8 type parameters). [`Hive`] is a
//! type alias that pins all of them to in-memory concrete types, matching
//! `subduction_keyhive`'s own `SendableRuntimeKeyhive`:
//!
//! | Parameter | Concrete type | Role |
//! |---|---|---|
//! | `F` | `Sendable` | Futures are `Send` (tokio-compatible) |
//! | `S` | `AppSigner` | The app's signing seam (MemorySigner today) |
//! | `T` | `ChangeId` | Content reference (sedimentree commit id) |
//! | `P` | `Vec<u8>` | Plaintext type |
//! | `C` | `MemoryCiphertextStore` | In-memory encrypted content store |
//! | `L` | `NoListener` | No event listener (prototype) |
//! | `R` | `OsRng` | System CSPRNG |
//! | `K` | `MemoryKeyline` | In-memory delegation/revocation store |
//!
//! `ChangeId` wraps a sedimentree commit id and encodes as length-prefixed
//! 32 bytes — byte-identical to the 32-byte automerge change hashes the
//! document layer uses.
//!
//! All operations are async. In NSH, call them from `spawn(async move { … })`
//! tasks (the engine thread enters a tokio runtime context, so `Sendable`
//! futures work).

use future_form::Sendable;
use keyhive_codec::traits::Decode as KcDecode;
use keyhive_content::store::memory::MemoryCiphertextStore;
use keyhive_core::archive::Archive;
use keyhive_core::{
    contact_card::ContactCard,
    content::heads::ContentHeads,
    keyhive::Keyhive,
    listener::no_listener::NoListener,
    principal::{document::id::DocumentId, individual::id::IndividualId, membered::id::MemberedId},
};
use keyhive_crypto::{identifier::Identifier, signer::memory::MemorySigner, verified::SignError};
use keyline::power::Power;
use keyline_memory::MemoryKeyline;
use rand_0_8_5::rngs::OsRng;
use subduction_keyhive::change_id::ChangeId;

/// The app's keyhive signer — the single swap point on the signing seam.
/// The material is vault-sourced already: the unlock path feeds the
/// vault-decrypted Ed25519 seed to [`KeyhiveHandle::restore`].
pub type AppSigner = keyhive_crypto::signer::memory::MemorySigner;

/// The concrete `Keyhive` type for the prototype.
pub type Hive = Keyhive<
    Sendable,
    AppSigner,
    ChangeId,
    Vec<u8>,
    MemoryCiphertextStore<ChangeId, Vec<u8>>,
    NoListener,
    OsRng,
    MemoryKeyline<ContentHeads<ChangeId>>,
>;

/// The Subduction storage policy over [`Hive`]: upstream
/// `subduction_keyhive` semantics (fetch ≥ `Relay`, put = requestor ≥
/// `Relay`, permissive connect).
pub type HivePolicy = subduction_keyhive::policy::SubductionKeyhive<
    Sendable,
    AppSigner,
    ChangeId,
    Vec<u8>,
    MemoryCiphertextStore<ChangeId, Vec<u8>>,
    NoListener,
    OsRng,
    MemoryKeyline<ContentHeads<ChangeId>>,
>;

/// A handle to a Keyhive instance with an active identity.
///
/// Created via [`KeyhiveHandle::create`], which generates a fresh Ed25519
/// identity. The handle is `Clone` (the underlying `Keyhive` is `Arc`-based),
/// so it can be cloned into NSH event-handler closures and `spawn` tasks.
#[derive(Clone)]
pub struct KeyhiveHandle {
    hive: Hive,
}

/// Why a contact card could not be received.
#[derive(Debug)]
pub enum ReceiveCardError {
    /// The hex string is invalid.
    InvalidHex,
    /// The bytes are not a valid signed contact card.
    InvalidCard,
    /// The keyhive rejected the card.
    ReceiveFailed(String),
}

impl std::fmt::Display for ReceiveCardError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidHex => write!(f, "invalid hex string"),
            Self::InvalidCard => write!(f, "invalid contact card (signature verification failed)"),
            Self::ReceiveFailed(msg) => write!(f, "keyhive rejected the card: {msg}"),
        }
    }
}

/// Why restoring a keyhive from a vault snapshot failed.
#[derive(Debug, thiserror::Error)]
pub enum RestoreError {
    /// The archive bytes failed to decode as a keyhive `Archive`.
    #[error("archive bytes are not a valid keyhive archive")]
    BadArchive,
    /// keyhive rejected the archive or failed to rebuild CGKA state.
    #[error("archive restore failed: {0}")]
    Restore(String),
}

/// Why a document could not be created.
#[derive(Debug)]
pub struct CreateDocError(pub String);

impl std::fmt::Display for CreateDocError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "failed to create document: {}", self.0)
    }
}

/// Convert a hex-encoded 32-byte key to a Keyhive [`Identifier`].
fn hex_to_identifier(hex_str: &str) -> Result<Identifier, String> {
    let bytes = hex::decode(hex_str).map_err(|e| format!("invalid hex: {e}"))?;
    let key_bytes: [u8; 32] = bytes
        .as_slice()
        .try_into()
        .map_err(|_| "expected exactly 32 bytes".to_string())?;
    Identifier::from_bytes(key_bytes).map_err(|e| format!("invalid identifier: {e}"))
}

impl KeyhiveHandle {
    /// Create a new Keyhive with a fresh Ed25519 identity.
    ///
    /// Uses in-memory storage (prototype-grade). The identity is a random
    /// Ed25519 keypair; the verifying key is the Keyhive identity.
    pub async fn create() -> Result<(Self, [u8; 32]), SignError> {
        let signer = AppSigner::generate(&mut OsRng);
        let signer_bytes = signer.0.to_bytes();
        let hive = Keyhive::generate(
            signer,
            MemoryCiphertextStore::new(),
            NoListener,
            MemoryKeyline::new(),
            OsRng,
        )
        .await?;
        Ok((Self { hive }, signer_bytes))
    }

    /// Create a keyhive handle from durable keying material — the vault
    /// unlock path (ticket 008): the archive snapshot restores the
    /// certificate set, CGKA trees, content heads, and per-document content
    /// keys; the in-memory stores (ciphertext arrival buffer, keyline) are
    /// fresh and refill from SUK event replay.
    ///
    /// # Errors
    ///
    /// [`RestoreError::BadArchive`] when the snapshot bytes don't decode;
    /// [`RestoreError::Restore`] when keyhive refuses them or CGKA rebuild
    /// fails (the archive↔signer binding makes mismatched snapshots fail).
    pub async fn restore(
        signer_bytes: [u8; 32],
        archive_bytes: &[u8],
    ) -> Result<Self, RestoreError> {
        use keyhive_codec::traits::Decode as KcDecode;

        let signer = MemorySigner(ed25519_dalek::SigningKey::from_bytes(&signer_bytes));
        let archive =
            Archive::<ChangeId>::decode(archive_bytes).map_err(|_| RestoreError::BadArchive)?;
        let hive = Keyhive::try_from_archive(
            &archive,
            signer,
            MemoryCiphertextStore::new(),
            NoListener,
            MemoryKeyline::new(),
            std::sync::Arc::new(futures::lock::Mutex::new(OsRng)),
        )
        .await
        .map_err(|e| RestoreError::Restore(e.to_string()))?;
        Ok(Self { hive })
    }

    /// Export the current state as a keyhive archive snapshot — the bytes
    /// vaulted after membership changes, contact-card generation, and
    /// periodically (ticket 008 Q3).
    ///
    /// # Errors
    ///
    /// Errors when keyline cannot export its certificates.
    pub async fn archive_snapshot(&self) -> Result<Vec<u8>, String> {
        let archive = self.hive.into_archive().await.map_err(|e| e.to_string())?;
        Ok(core::mem::take(&mut *archive.encode_zeroizing()))
    }

    /// The active identity's [`IndividualId`].
    pub fn id(&self) -> IndividualId {
        self.hive.id()
    }

    /// The underlying Keyhive instance (for the sync policy).
    pub fn hive(&self) -> crate::keyhive::Hive {
        self.hive.clone()
    }

    /// The identity as a hex string (32-byte verifying key → 64 hex chars).
    pub fn identity_hex(&self) -> String {
        hex::encode(self.hive.id().as_bytes())
    }

    /// Generate a contact card for this identity, as a hex string.
    ///
    /// The card can be shared out-of-band with other peers. They call
    /// [`receive_contact_card`](Self::receive_contact_card) to register
    /// this identity.
    pub async fn generate_contact_card(&self) -> Result<String, SignError> {
        let card = self.hive.generate_contact_card().await?;
        Ok(hex::encode(&card.to_bytes()))
    }

    /// Generate a contact card for this identity, as raw bytes.
    ///
    /// The `KH` frame expected by `KeyhiveProtocol::new`. Each generation
    /// rotates a prekey; share the produced bytes once per keyhive and keep
    /// them stable for the protocol's lifetime.
    pub async fn contact_card_bytes(&self) -> Result<Vec<u8>, SignError> {
        let card = self.hive.generate_contact_card().await?;
        Ok(card.to_bytes())
    }

    /// Receive a contact card (hex string) from a remote peer.
    ///
    /// Registers the remote identity and returns their `IndividualId` as hex.
    pub async fn receive_contact_card(&self, hex_str: &str) -> Result<String, ReceiveCardError> {
        let bytes = hex::decode(hex_str).map_err(|_| ReceiveCardError::InvalidHex)?;
        let card = ContactCard::from_bytes(&bytes).map_err(|_| ReceiveCardError::InvalidCard)?;
        let id = self
            .hive
            .receive_contact_card(&card)
            .await
            .map_err(|e| ReceiveCardError::ReceiveFailed(e.to_string()))?;
        Ok(hex::encode(id.as_bytes()))
    }

    /// Create a new document. Returns the [`DocumentId`] as hex.
    ///
    /// `seed_heads` are the initial content heads (Q3, two-phase seeding
    /// 007): the create-flow passes the anchor commit's id — the blake3 of
    /// the empty document's blob — so the revocation-watermark chain names
    /// a real transport commit from day one; real automerge change hashes
    /// are recorded via `set_content_heads` at each successful publish.
    ///
    /// # Errors
    ///
    /// Errors if the seed-head slice is empty (use the anchor commit id) or
    /// keyhive fails to mint the document.
    pub async fn create_document(&self, seed_heads: &[ChangeId]) -> Result<String, CreateDocError> {
        let initial_heads = nonempty::NonEmpty::from_vec(seed_heads.to_vec()).ok_or_else(|| {
            CreateDocError(
                "seed heads must contain at least one id (the anchor commit)".to_string(),
            )
        })?;
        let doc_id = self
            .hive
            .generate_doc(vec![], initial_heads)
            .await
            .map_err(|e| CreateDocError(e.to_string()))?;
        Ok(hex::encode(doc_id.as_bytes()))
    }

    /// Grant access to a document for a known identity.
    ///
    /// `member_hex` is the identity to add (hex-encoded verifying key,
    /// obtained from receiving their contact card). `doc_hex` is the
    /// document ID (from `create_document`). `power` is the access level.
    pub async fn add_member(
        &self,
        member_hex: &str,
        doc_hex: &str,
        power: Power,
    ) -> Result<(), String> {
        let member = hex_to_identifier(member_hex)?;
        let doc = DocumentId::from(hex_to_identifier(doc_hex)?);
        self.hive
            .add_member(member, MemberedId::DocumentId(doc), power)
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Revoke a member's access to a document.
    pub async fn revoke_member(&self, member_hex: &str, doc_hex: &str) -> Result<(), String> {
        let member = hex_to_identifier(member_hex)?;
        let doc = DocumentId::from(hex_to_identifier(doc_hex)?);
        self.hive
            .revoke_member(member, true, MemberedId::DocumentId(doc))
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Query the access level a member has for a document.
    pub async fn access_for_doc(
        &self,
        member_hex: &str,
        doc_hex: &str,
    ) -> Result<Option<Power>, String> {
        let member = hex_to_identifier(member_hex)?;
        let doc = DocumentId::from(hex_to_identifier(doc_hex)?);
        self.hive
            .access_for_doc(member, doc)
            .await
            .map_err(|e| e.to_string())
    }

    /// Revoke `member_hex`'s access on every document in `doc_hexes` where
    /// the member holds any access. Returns the per-document failures —
    /// surfaced by the caller, never skipped silently (the Remove Contact
    /// rule: revoking continues to removal so a half-revoked peer never
    /// hides).
    pub async fn revoke_member_everywhere(
        &self,
        member_hex: &str,
        doc_hexes: Vec<String>,
    ) -> Vec<(String, String)> {
        let mut failures = Vec::new();
        for doc_hex in doc_hexes {
            match self.access_for_doc(member_hex, &doc_hex).await {
                Ok(Some(_)) => {
                    if let Err(e) = self.revoke_member(member_hex, &doc_hex).await {
                        failures.push((doc_hex, e));
                    }
                }
                Ok(None) => {}
                Err(e) => failures.push((doc_hex, e)),
            }
        }
        failures
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use automerge::Automerge;
    use automerge::transaction::Transactable;
    use sedimentree_core::loose_commit::id::CommitId;

    /// One automerge edit on `doc`; returns the new change hash.
    fn edit(doc: &mut Automerge, key: &str, value: &str) -> automerge::ChangeHash {
        let mut tx = doc.transaction();
        let _ = tx.put(automerge::ROOT, key, value);
        let (hash, _) = tx.commit();
        hash.expect("a put always produces a change")
    }

    #[test]
    fn create_generates_identity() {
        // Run in a tokio runtime since Keyhive::generate is async and uses
        // async-lock primitives that need a runtime.
        let runtime = tokio::runtime::Runtime::new().expect("start tokio runtime");
        runtime.block_on(async {
            let (handle, _) = KeyhiveHandle::create().await.expect("create keyhive");
            let id = handle.identity_hex();
            assert_eq!(id.len(), 64, "identity hex is 64 chars (32 bytes)");
            // The identity should be non-zero.
            assert!(id != "00".repeat(32));
        });
    }

    #[test]
    fn contact_card_round_trip() {
        let runtime = tokio::runtime::Runtime::new().expect("start tokio runtime");
        runtime.block_on(async {
            // Alice creates a keyhive and a contact card.
            let (alice, _) = KeyhiveHandle::create().await.expect("alice keyhive");
            let alice_card = alice
                .generate_contact_card()
                .await
                .expect("alice contact card");

            // Bob creates a keyhive and receives Alice's card.
            let (bob, _) = KeyhiveHandle::create().await.expect("bob keyhive");
            let alice_id_on_bob = bob
                .receive_contact_card(&alice_card)
                .await
                .expect("bob receives alice's card");

            // The identity Bob sees should match Alice's identity.
            assert_eq!(alice_id_on_bob, alice.identity_hex());
        });
    }

    #[test]
    fn create_document_returns_doc_id() {
        let runtime = tokio::runtime::Runtime::new().expect("start tokio runtime");
        runtime.block_on(async {
            let (handle, _) = KeyhiveHandle::create().await.expect("create keyhive");
            // A realistic seed: the anchor commit id of a fresh document.
            let seed = ChangeId::new(CommitId::new([7u8; 32]));
            let doc_id = handle
                .create_document(&[seed])
                .await
                .expect("create document");
            assert_eq!(doc_id.len(), 64, "doc id hex is 64 chars (32 bytes)");
        });
    }

    /// Registers a member on a keyhive (the card exchange's effect, as the
    /// contacts protocol performs it) and returns their identity hex.
    async fn register_member(owner: &KeyhiveHandle, member: &KeyhiveHandle) -> String {
        let card = member
            .generate_contact_card()
            .await
            .expect("member contact card");
        owner
            .receive_contact_card(&card)
            .await
            .expect("owner registers the member");
        member.identity_hex()
    }

    #[test]
    fn the_share_diff_matches_committed_access_and_applies() {
        // One Save's commit-time re-read and diff against a real hive:
        // an Edit member bumped to Admin, a fresh member granted Read, a
        // picker dropped to None turning into a revoke.
        let runtime = tokio::runtime::Runtime::new().expect("start tokio runtime");
        runtime.block_on(async {
            let (owner, _) = KeyhiveHandle::create().await.expect("owner keyhive");
            let (alice, _) = KeyhiveHandle::create().await.expect("alice keyhive");
            let (brooke, _) = KeyhiveHandle::create().await.expect("brooke keyhive");
            let alice_hex = register_member(&owner, &alice).await;
            let brooke_hex = register_member(&owner, &brooke).await;
            let seed = ChangeId::new(CommitId::new([5u8; 32]));
            let doc_hex = owner.create_document(&[seed]).await.expect("doc");
            owner
                .add_member(&alice_hex, &doc_hex, keyline::power::Power::Edit)
                .await
                .expect("initial grant");

            let chosen = vec![
                crate::shares::ChosenAccess {
                    identity_hex: alice_hex.clone(),
                    live: Some(keyline::power::Power::Edit),
                    chosen: Some(keyline::power::Power::Admin),
                },
                crate::shares::ChosenAccess {
                    identity_hex: brooke_hex.clone(),
                    live: None,
                    chosen: Some(keyline::power::Power::Read),
                },
            ];
            let (changes, refreshed) =
                crate::shares::compute_access_diff(&owner, &owner.identity_hex(), &doc_hex, chosen)
                    .await
                    .expect("diff reads");
            assert_eq!(
                changes,
                vec![
                    crate::shares::AccessChange::Grant {
                        identity_hex: alice_hex.clone(),
                        power: keyline::power::Power::Admin,
                    },
                    crate::shares::AccessChange::Grant {
                        identity_hex: brooke_hex.clone(),
                        power: keyline::power::Power::Read,
                    },
                ]
            );
            assert_eq!(
                refreshed
                    .iter()
                    .find(|row| row.identity_hex == brooke_hex)
                    .expect("brooke row")
                    .live,
                None,
                "the commit-time re-read carries live truth"
            );

            for (change, outcome) in
                crate::shares::apply_access_changes(&owner, &doc_hex, changes.clone()).await
            {
                outcome.expect("every change applies");
                assert!(matches!(change, crate::shares::AccessChange::Grant { .. }));
            }
            assert_eq!(
                owner
                    .access_for_doc(&alice_hex, &doc_hex)
                    .await
                    .expect("query"),
                Some(keyline::power::Power::Admin),
            );
            assert_eq!(
                owner
                    .access_for_doc(&brooke_hex, &doc_hex)
                    .await
                    .expect("query"),
                Some(keyline::power::Power::Read),
            );

            // The revoked picker: dropping Alice to None at commit time is
            // a revoke (and the query confirms the removal).
            let chosen = vec![crate::shares::ChosenAccess {
                identity_hex: alice_hex.clone(),
                live: Some(keyline::power::Power::Admin),
                chosen: None,
            }];
            let (changes, _) =
                crate::shares::compute_access_diff(&owner, &owner.identity_hex(), &doc_hex, chosen)
                    .await
                    .expect("diff reads");
            assert_eq!(
                changes,
                vec![crate::shares::AccessChange::Revoke {
                    identity_hex: alice_hex.clone(),
                }]
            );
            for (_, outcome) in crate::shares::apply_access_changes(&owner, &doc_hex, changes).await
            {
                outcome.expect("revoke applies");
            }
            assert_eq!(
                owner
                    .access_for_doc(&alice_hex, &doc_hex)
                    .await
                    .expect("query"),
                None,
                "the revoked member's access is gone"
            );
        });
    }

    /// Pull every event the owner holds that concerns `who`, in the same
    /// role the SUK protocol's event sync plays (ticket 005).
    async fn deliver_events(owner: &KeyhiveHandle, who: &KeyhiveHandle) {
        let reader_id = Identifier::from_bytes(
            hex::decode(who.identity_hex())
                .expect("valid hex")
                .as_slice()
                .try_into()
                .expect("32 bytes"),
        )
        .expect("identity is an identifier");
        let events: Vec<_> = owner
            .hive()
            .static_events_for_agent(reader_id)
            .await
            .expect("event query")
            .into_values()
            .collect();
        who.hive().ingest_unsorted_static_events(events).await;
    }

    #[test]
    fn e2ee_seal_travels_via_events_and_reader_decrypts() {
        // The upstream shape (`late_reader_decrypts_after_membership_churn`):
        // seal before and after membership churn; the reader learns the
        // group through SUK events (invitation + envelope ancestors) and
        // decrypts BOTH eras; a Relay learns ops but cannot decrypt.
        let runtime = tokio::runtime::Runtime::new().expect("start tokio runtime");
        runtime.block_on(async {
            let (owner, _) = KeyhiveHandle::create().await.expect("owner");
            let (reader, _) = KeyhiveHandle::create().await.expect("reader");
            let (relay, _) = KeyhiveHandle::create().await.expect("relay");

            // A real automerge change whose hash seeds the document.
            let mut doc = Automerge::new();
            let h1 = edit(&mut doc, "body", "v1");
            let seed = ChangeId::new(CommitId::new(h1.0));
            let doc_hex = owner.create_document(&[seed]).await.expect("create");
            let doc_id = DocumentId::from(
                Identifier::from_bytes(
                    hex::decode(&doc_hex)
                        .expect("hex")
                        .as_slice()
                        .try_into()
                        .expect("32 bytes"),
                )
                .expect("doc id"),
            );

            // Cards before grants (prekey + key proof must be held).
            owner
                .receive_contact_card(&reader.generate_contact_card().await.expect("card"))
                .await
                .expect("reader known");
            owner
                .receive_contact_card(&relay.generate_contact_card().await.expect("card"))
                .await
                .expect("relay known");
            owner
                .add_member(
                    &reader.identity_hex(),
                    &doc_hex,
                    keyline::power::Power::Read,
                )
                .await
                .expect("reader grant");
            owner
                .add_member(
                    &relay.identity_hex(),
                    &doc_hex,
                    keyline::power::Power::Relay,
                )
                .await
                .expect("relay grant");

            // Seal v1 (pre-membership-churn era).
            let sealed_v1 = {
                let hive = owner.hive();
                hive.try_encrypt_content(
                    doc_id,
                    &ChangeId::new(CommitId::new(h1.0)),
                    &[],
                    b"v1 plaintext",
                )
                .await
                .expect("seal v1")
            };

            // Seal v2 AFTER membership churn: the write issues the CGKA
            // Add/rotation ops whose invitation lets the reader reach v1.
            let h2 = edit(&mut doc, "body", "v2");
            let sealed_v2 = {
                let hive = owner.hive();
                hive.try_encrypt_content(
                    doc_id,
                    &ChangeId::new(CommitId::new(h2.0)),
                    &[ChangeId::new(CommitId::new(h1.0))],
                    b"v2 plaintext",
                )
                .await
                .expect("seal v2")
            };

            // Deliver the owner's events for the reader and the relay (SUK).
            deliver_events(&owner, &reader).await;
            deliver_events(&owner, &relay).await;

            // The reader decrypts the newest block and walks back to v1.
            let opened_v2 = {
                let hive = reader.hive();
                hive.try_decrypt_content(doc_id, sealed_v2.encrypted_content())
                    .await
                    .expect("reader decrypts v2")
            };
            assert_eq!(opened_v2.plaintext, b"v2 plaintext");
            let opened_v1 = {
                let hive = reader.hive();
                hive.try_decrypt_content(doc_id, sealed_v1.encrypted_content())
                    .await
                    .expect("reader decrypts v1")
            };
            assert_eq!(opened_v1.plaintext, b"v1 plaintext");

            // The relay holds ops but no content keys.
            let relay_try = {
                let hive = relay.hive();
                hive.try_decrypt_content(doc_id, sealed_v2.encrypted_content())
                    .await
            };
            assert!(relay_try.is_err(), "a Relay member cannot decrypt");

            // Revocation window: revoke the reader, then seal v3. The reader
            // loses the future; pre-revocation content stays decryptable
            // (the Q5-ruled upstream posture).
            owner
                .revoke_member(&reader.identity_hex(), &doc_hex)
                .await
                .expect("revoke");
            let h3 = edit(&mut doc, "body", "v3");
            let sealed_v3 = {
                let hive = owner.hive();
                hive.try_encrypt_content(
                    doc_id,
                    &ChangeId::new(CommitId::new(h3.0)),
                    &[ChangeId::new(CommitId::new(h2.0))],
                    b"v3 plaintext",
                )
                .await
                .expect("seal v3")
            };
            deliver_events(&owner, &reader).await;
            let read_v3 = {
                let hive = reader.hive();
                hive.try_decrypt_content(doc_id, sealed_v3.encrypted_content())
                    .await
            };
            assert!(
                read_v3.is_err(),
                "revoked member cannot decrypt new content"
            );
            let read_v2_again = {
                let hive = reader.hive();
                hive.try_decrypt_content(doc_id, sealed_v2.encrypted_content())
                    .await
            };
            assert!(
                read_v2_again.is_ok(),
                "pre-revocation content stays decryptable (upstream posture)"
            );
        });
    }
}
