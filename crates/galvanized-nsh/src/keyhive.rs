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
//! | `S` | `MemorySigner` | Ed25519 in-memory signing key |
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
use keyhive_content::store::memory::MemoryCiphertextStore;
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
use sedimentree_core::loose_commit::id::CommitId;
use subduction_keyhive::change_id::ChangeId;

/// The concrete `Keyhive` type for the prototype.
pub type Hive = Keyhive<
    Sendable,
    MemorySigner,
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
    MemorySigner,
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
        let signer = MemorySigner::generate(&mut OsRng);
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
    /// For the prototype, the document starts with a single dummy content
    /// head (an all-zero commit id). In a real implementation, this would be
    /// the Automerge document's initial change hash. The document id itself
    /// is a fresh random key, so the dummy head causes no collisions.
    pub async fn create_document(&self) -> Result<String, CreateDocError> {
        let initial_heads = nonempty::NonEmpty::new(ChangeId::new(CommitId::new([0u8; 32])));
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
}

#[cfg(test)]
mod tests {
    use super::*;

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
            let doc_id = handle.create_document().await.expect("create document");
            assert_eq!(doc_id.len(), 64, "doc id hex is 64 chars (32 bytes)");
        });
    }
}
