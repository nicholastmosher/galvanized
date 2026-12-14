//! The identity vault: password-unlocked keying material for galvanized-nsh.
//!
//! One row per keyhive identity (ticket 008 Q3 refined design). The
//! encrypted payload contains:
//!
//! - the Ed25519 **signing key** — root of all authority (certificates,
//!   CGKA ops, subduction handshakes are signed with it);
//! - the **keyhive archive snapshot** (`Archive::encode_zeroizing` bytes —
//!   prekey secrets, content keys, certificates, pending events), so a
//!   restart restores full capability via `Keyhive::try_from_archive`;
//! - the **Iroh endpoint secret**, whose public half is the endpoint id —
//!   the peer's reachable address, a stable "phone number" across sessions
//!   until the user rotates it (ticket 003 item C);
//! - the **libp2p transport id secret**, whose public half is the libp2p
//!   `PeerId` — the second transport's phone number, generated independently
//!   of the identity (ticket 013: identity and location never share a key).
//!
//! The SUK event store (FsKeyhiveStorage) intentionally holds only
//! safe-at-rest events; the archive snapshot — the only plaintext-secret
//! carrier — lives here, encrypted.

use std::path::{Path, PathBuf};

use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use zeroize::Zeroize;
use zeroize::Zeroizing;

/// The decrypted payload of a vault row.
///
/// The identity's core durable state: the Ed25519 signing key, the keyhive
/// archive snapshot, (after first boot) the anchors of the two special app
/// documents — the namestore and the directory (ticket 008 Q5-a) — and the
/// Iroh endpoint secret whose public half is the endpoint id (ticket 003
/// item C). The anchors are immutable once minted, so they ride the row
/// without a sync burden; the pointers make boot identification exact and
/// prevent re-minting when a materialization merely fails. The two location
/// keys (iroh endpoint, libp2p transport id) live here beside the identity
/// root, each independently minted and rotatable.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultPayload {
    /// The Ed25519 signing key bytes (identity root).
    pub signer_key: [u8; 32],
    /// The `Archive::encode_zeroizing` snapshot bytes.
    pub archive: Vec<u8>,
    /// The namestore document's id (hex; == sedimentree id) the identity
    /// owns, when it has been minted.
    /// An optional display name.
    #[serde(default)]
    pub namestore_doc: Option<String>,
    /// The directory document's id (hex; == sedimentree id) the identity
    /// owns, when it has been minted.
    #[serde(default)]
    pub directory_doc: Option<String>,
    /// The Iroh `SecretKey` bytes the endpoint binds at launch (ticket 003
    /// item C). The secret is the identity of the *address* only — the
    /// keyhive signing key above stays the root of authority — so rotating
    /// it invalidates no grants or documents. `None` on legacy rows; boot
    /// mints and records one on first launch after the upgrade.
    #[serde(default)]
    pub endpoint_secret: Option<[u8; 32]>,
    /// A user-requested rotation's new key: applies at the next launch
    /// (endpoints bind their key at `bind()`), then boot promotes it over
    /// `endpoint_secret` and clears it.
    #[serde(default)]
    pub endpoint_next: Option<[u8; 32]>,
    /// The libp2p transport id secret (ticket 013, ruled 2026-12-13): a
    /// uniquely generated Ed25519 key whose public half is the libp2p
    /// `PeerId` — the second transport's "phone number", analogous to
    /// `endpoint_secret` for iroh. Deliberately NOT the `signer_key` above:
    /// identity (Keyhive) and location (transports) stay separate keys, so
    /// no transport id ever derives from the identity. `None` on legacy
    /// rows; boot mints and records one on first launch.
    #[serde(default)]
    pub libp2p_secret: Option<[u8; 32]>,
    /// Queued rotation of `libp2p_secret`: applies at the next launch, the
    /// same pattern as `endpoint_next`.
    #[serde(default)]
    pub libp2p_next: Option<[u8; 32]>,
    /// Whether the user opted in to LAN discovery (ticket 003/013, ruled
    /// 2026-12-13): when true, the Iroh endpoint attaches the mDNS address
    /// lookup and advertises itself to peers on the same network. Off by
    /// default — nothing broadcasts until the user opts in.
    #[serde(default)]
    pub lan_discovery: bool,
    /// Whether the user opted in to peer-to-peer discovery (ticket 002/013,
    /// 2026-12-14): when true, the second transport joins its discovery
    /// topic and publishes sealed reachability announcements per contact.
    /// Off by default — nothing is subscribed, announced, or published
    /// until the user opts in.
    #[serde(default)]
    pub discovery: bool,
}

/// A sqlite-backed identity vault at `path`.
#[derive(Debug, Clone)]
pub struct Vault {
    path: PathBuf,
}

/// Why a vault operation failed.
#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    /// sqlite/sqlx failure.
    #[error("vault database: {0}")]
    Database(String),
    /// Filesystem failure.
    #[error("vault file io: {0}")]
    Io(#[from] std::io::Error),
    /// Crypto failure (see [`crate::crypto::VaultCryptoError`]).
    #[error(transparent)]
    Crypto(#[from] crate::crypto::VaultCryptoError),
    /// The vault id has no row (nothing created yet).
    #[error("no vault row for identity '{0}'")]
    NotFound(String),
    /// The vault was created but the payload is unopenable with the given
    /// password.
    #[error("wrong password")]
    WrongPassword,
    /// Payload encoding failure.
    #[error("payload encoding: {0}")]
    Payload(String),
}

/// An opened (decrypted) vault session: holds the payload plus the session
/// key needed to re-encrypt snapshots (archive updates) without re-prompting.
#[derive(Clone)]
pub struct UnlockedVault {
    vault_id: String,
    path: PathBuf,
    salt: Vec<u8>,
    payload: VaultPayload,
    session_key: Zeroizing<[u8; 32]>,
}

impl std::fmt::Debug for UnlockedVault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Keying material is never printed.
        f.debug_struct("UnlockedVault")
            .field("vault_id", &self.vault_id)
            .finish_non_exhaustive()
    }
}

const CREATE_TABLE: &str = "CREATE TABLE IF NOT EXISTS vaults (\
    vault_id TEXT PRIMARY KEY, salt BLOB NOT NULL, nonce BLOB NOT NULL, ciphertext BLOB NOT NULL)";

impl Vault {
    /// Open (creating as needed) the sqlite registry at `path`.
    ///
    /// # Errors
    ///
    /// Errors when the database cannot be created or connected.
    pub async fn open(path: &Path) -> Result<Vault, VaultError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let connect = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .foreign_keys(true)
            .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal);
        let pool = sqlx::SqlitePool::connect_with(connect)
            .await
            .map_err(|e| VaultError::Database(e.to_string()))?;
        sqlx::query(CREATE_TABLE)
            .execute(&pool)
            .await
            .map_err(|e| VaultError::Database(e.to_string()))?;
        Ok(Vault {
            path: path.to_path_buf(),
        })
    }

    /// Whether a row exists for `vault_id`.
    ///
    /// # Errors
    ///
    /// Errors on database failures.
    pub async fn exists(&self, vault_id: &str) -> Result<bool, VaultError> {
        let row: Option<(Vec<u8>,)> = self
            .query_one("SELECT salt FROM vaults WHERE vault_id = ?", vault_id)
            .await?;
        Ok(row.is_some())
    }

    /// The id of the first vault row, if any — the launch-flow uses it to
    /// decide between the unlock and create screens.
    ///
    /// # Errors
    ///
    /// Errors on database failures.
    pub async fn first_id(&self) -> Result<Option<String>, VaultError> {
        let row: Option<(String,)> = self
            .query_one("SELECT vault_id FROM vaults ORDER BY rowid LIMIT 1", "")
            .await?;
        Ok(row.map(|(id,)| id))
    }

    /// Every vault row's id, in creation order: the unlock screen's vault
    /// picker (multi-vault support).
    ///
    /// # Errors
    ///
    /// Errors on database failures.
    pub async fn list_ids(&self) -> Result<Vec<String>, VaultError> {
        let pool = self.connect().await?;
        let rows: Vec<(String,)> = sqlx::query_as("SELECT vault_id FROM vaults ORDER BY rowid")
            .fetch_all(&pool)
            .await
            .map_err(|e| VaultError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }

    async fn query_one<O>(&self, sql: &'static str, bind: &str) -> Result<Option<O>, VaultError>
    where
        O: for<'r> sqlx::FromRow<'r, <sqlx::Sqlite as sqlx::Database>::Row> + Send + Unpin,
    {
        let pool = self.connect().await?;
        let row = sqlx::query_as(sql)
            .bind(bind)
            .fetch_optional(&pool)
            .await
            .map_err(|e| VaultError::Database(e.to_string()))?;
        Ok(row)
    }

    fn connect(&self) -> impl std::future::Future<Output = Result<sqlx::SqlitePool, VaultError>> {
        let path = self.path.clone();
        async move {
            let connect = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(&path)
                .foreign_keys(true)
                .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal);
            sqlx::SqlitePool::connect_with(connect)
                .await
                .map_err(|e| VaultError::Database(e.to_string()))
        }
    }

    /// Create a vault row for `vault_id`, sealing `payload` under
    /// `password`. Fails if a row already exists (identities are minted
    /// once).
    ///
    /// # Errors
    ///
    /// Errors on crypto, database, or duplicate-row conditions.
    pub async fn create(
        &self,
        vault_id: &str,
        password: &str,
        payload: &VaultPayload,
    ) -> Result<(), VaultError> {
        if self.exists(vault_id).await? {
            return Err(VaultError::Database("vault row already exists".to_string()));
        }
        let salt = crate::crypto::new_salt()?;
        let (nonce, ciphertext) =
            crate::crypto::seal(password, &salt, &self.encode_payload(payload)?)?;
        let pool = self.connect().await?;
        sqlx::query("INSERT INTO vaults (vault_id, salt, nonce, ciphertext) VALUES (?, ?, ?, ?)")
            .bind(vault_id)
            .bind(salt.as_slice())
            .bind(nonce.as_slice())
            .bind(ciphertext)
            .execute(&pool)
            .await
            .map_err(|e| VaultError::Database(e.to_string()))?;
        Ok(())
    }

    /// Unlock: decrypt the row for `vault_id` with `password`. Returns the
    /// session (payload + session key) so snapshots can be re-encrypted
    /// without re-prompting.
    ///
    /// # Errors
    ///
    /// [`VaultError::NotFound`] when no row exists; [`VaultError::Auth`] →
    /// `WrongPassword` when authentication fails.
    pub async fn unlock(
        &self,
        vault_id: &str,
        password: &str,
    ) -> Result<UnlockedVault, VaultError> {
        let pool = self.connect().await?;
        let row: Option<(Vec<u8>, Vec<u8>, Vec<u8>)> =
            sqlx::query_as("SELECT salt, nonce, ciphertext FROM vaults WHERE vault_id = ?")
                .bind(vault_id)
                .fetch_optional(&pool)
                .await
                .map_err(|e| VaultError::Database(e.to_string()))?;
        let Some((salt, nonce, ciphertext)) = row else {
            return Err(VaultError::NotFound(vault_id.to_string()));
        };
        let plaintext = crate::crypto::open(password, &salt, &nonce, &ciphertext)
            .map_err(|_| VaultError::WrongPassword)?;
        let payload: VaultPayload =
            serde_json::from_slice(&plaintext).map_err(|e| VaultError::Payload(e.to_string()))?;
        let session_key = crate::crypto::session_key(password, &salt)?;
        Ok(UnlockedVault {
            vault_id: vault_id.to_string(),
            path: self.path.clone(),
            salt,
            payload,
            session_key,
        })
    }

    fn encode_payload(&self, payload: &VaultPayload) -> Result<Vec<u8>, VaultError> {
        serde_json::to_vec(payload).map_err(|e| VaultError::Payload(e.to_string()))
    }
}

impl UnlockedVault {
    fn connect(&self) -> impl std::future::Future<Output = Result<sqlx::SqlitePool, VaultError>> {
        let path = self.path.clone();
        async move {
            let connect = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(&path)
                .foreign_keys(true)
                .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal);
            sqlx::SqlitePool::connect_with(connect)
                .await
                .map_err(|e| VaultError::Database(e.to_string()))
        }
    }

    /// The identity this vault is for (the vault id = the keyhive identity).
    #[must_use]
    pub fn vault_id(&self) -> &str {
        &self.vault_id
    }

    /// The decrypted payload: signing key + archive snapshot + the special
    /// document anchors.
    #[must_use]
    pub fn payload(&self) -> &VaultPayload {
        &self.payload
    }

    /// The namestore document's id (hex), when minted.
    #[must_use]
    pub fn namestore_doc(&self) -> Option<String> {
        self.payload.namestore_doc.clone()
    }

    /// The endpoint secret bound at this launch (ticket 003 item C).
    #[must_use]
    pub fn endpoint_secret(&self) -> Option<[u8; 32]> {
        self.payload.endpoint_secret
    }

    /// The queued rotation's key, applying at the next launch.
    #[must_use]
    pub fn endpoint_next(&self) -> Option<[u8; 32]> {
        self.payload.endpoint_next
    }

    /// The libp2p transport id bound at this launch (ticket 013).
    #[must_use]
    pub fn libp2p_secret(&self) -> Option<[u8; 32]> {
        self.payload.libp2p_secret
    }

    /// Queued libp2p transport-id rotation, applying at the next launch.
    #[must_use]
    pub fn libp2p_next(&self) -> Option<[u8; 32]> {
        self.payload.libp2p_next
    }

    /// The directory document's id (hex), when minted.
    #[must_use]
    pub fn directory_doc(&self) -> Option<String> {
        self.payload.directory_doc.clone()
    }

    /// Record the two special documents' ids into the session payload (in
    /// memory). The caller reseals the row (`store_snapshot` with a fresh
    /// archive) to make them durable.
    pub fn record_special_documents(&mut self, namestore_hex: String, directory_hex: String) {
        self.payload.namestore_doc = Some(namestore_hex);
        self.payload.directory_doc = Some(directory_hex);
    }

    /// Record this launch's endpoint secret (and clear any queued rotation)
    /// in the session payload, in memory. Boot calls this on first launch
    /// (mint) or when promoting a queued rotation; `store_snapshot` with a
    /// fresh archive makes it durable.
    pub fn record_endpoint_secret(&mut self, secret: [u8; 32]) {
        self.payload.endpoint_secret = Some(secret);
        self.payload.endpoint_next = None;
    }

    /// Queue a user-requested endpoint rotation (the UI's "new address"
    /// button): the queued key applies at the next launch, when boot
    /// promotes it over the current secret. The caller reseals the row
    /// (`store_snapshot`) to make the queue durable.
    pub fn request_endpoint_rotation(&mut self, next: [u8; 32]) {
        self.payload.endpoint_next = Some(next);
    }

    /// Record this launch's libp2p transport id (and clear any queued
    /// rotation) in the session payload, in memory. Boot calls this on
    /// first launch (mint) or when promoting a queued rotation;
    /// `store_snapshot` with a fresh archive makes it durable.
    pub fn record_libp2p_secret(&mut self, secret: [u8; 32]) {
        self.payload.libp2p_secret = Some(secret);
        self.payload.libp2p_next = None;
    }

    /// Queue a user-requested libp2p transport-id rotation: the queued key
    /// applies at the next launch, exactly like `request_endpoint_rotation`.
    pub fn request_libp2p_rotation(&mut self, next: [u8; 32]) {
        self.payload.libp2p_next = Some(next);
    }

    /// The user's LAN-discovery opt-in (ticket 003/013). Off by default.
    #[must_use]
    pub fn lan_discovery(&self) -> bool {
        self.payload.lan_discovery
    }

    /// Record the LAN-discovery opt-in in the session payload (in memory);
    /// `store_snapshot` with a fresh archive makes it durable.
    pub fn record_lan_discovery(&mut self, on: bool) {
        self.payload.lan_discovery = on;
    }

    /// The user's discovery opt-in (ticket 002/013, 2026-12-14). Off by
    /// default.
    #[must_use]
    pub fn discovery(&self) -> bool {
        self.payload.discovery
    }

    /// Record the discovery opt-in in the session payload (in memory);
    /// `store_snapshot` with a fresh archive makes it durable.
    pub fn record_discovery(&mut self, on: bool) {
        self.payload.discovery = on;
    }

    /// The Ed25519 signing key from the payload.
    #[must_use]
    pub fn signing_key(&self) -> SigningKey {
        crate::crypto::signing_key_from_bytes(&self.payload.signer_key)
    }

    /// Re-seal the payload with an updated archive snapshot (call after
    /// membership changes, contact-card generation, and on lock/exit).
    ///
    /// # Errors
    ///
    /// Errors on encoding, crypto, or database failures. The password is
    /// not required: the session key was derived at unlock and re-derived
    /// with the same (stored) salt.
    pub async fn store_snapshot(&self, archive: &[u8]) -> Result<(), VaultError> {
        let mut payload = self.payload.clone();
        payload.archive = archive.to_vec();
        let encoded =
            serde_json::to_vec(&payload).map_err(|e| VaultError::Payload(e.to_string()))?;
        let (nonce, ciphertext) = {
            let mut key = self.session_key.clone();
            // Snapshots re-seal with the session key; the salt stays the
            // row's AAD. The key is zeroized after use.
            let seal = crate::crypto::seal_with_key(&key, &self.salt, &encoded)?;
            key.zeroize();
            seal
        };
        let pool = self.connect().await?;
        sqlx::query("UPDATE vaults SET nonce = ?, ciphertext = ? WHERE vault_id = ?")
            .bind(nonce.as_slice())
            .bind(ciphertext)
            .bind(&self.vault_id)
            .execute(&pool)
            .await
            .map_err(|e| VaultError::Database(e.to_string()))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWORD: &str = "correct horse battery staple";

    fn payload() -> VaultPayload {
        VaultPayload {
            signer_key: [7u8; 32],
            archive: b"archive-bytes".to_vec(),
            namestore_doc: None,
            directory_doc: None,
            endpoint_secret: None,
            endpoint_next: None,
            libp2p_secret: None,
            libp2p_next: None,
            lan_discovery: false,
            discovery: false,
        }
    }

    #[tokio::test]
    async fn create_unlock_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(&dir.path().join("vaults.sqlite"))
            .await
            .unwrap();
        vault
            .create("identity-1", PASSWORD, &payload())
            .await
            .unwrap();

        let session = vault.unlock("identity-1", PASSWORD).await.expect("unlock");
        assert_eq!(session.payload().signer_key, [7u8; 32]);
        assert_eq!(session.payload().archive, b"archive-bytes");
    }

    #[tokio::test]
    async fn wrong_password_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(&dir.path().join("vaults.sqlite"))
            .await
            .unwrap();
        vault
            .create("identity-1", PASSWORD, &payload())
            .await
            .unwrap();

        let result = vault.unlock("identity-1", "wrong").await;
        assert!(matches!(result, Err(VaultError::WrongPassword)));
    }

    #[tokio::test]
    async fn snapshot_updates_survive_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vaults.sqlite");
        let vault = Vault::open(&path).await.unwrap();
        vault
            .create("identity-1", PASSWORD, &payload())
            .await
            .unwrap();

        // Rotate the archive snapshot through the session (e.g. after a
        // membership change / contact-card generation).
        let session = vault.unlock("identity-1", PASSWORD).await.unwrap();
        session
            .store_snapshot(b"newer-archive-bytes")
            .await
            .unwrap();
        drop(session);

        // Reopen the DB from disk and unlock: the newer snapshot is there.
        let vault2 = Vault::open(&path).await.unwrap();
        let session2 = vault2.unlock("identity-1", PASSWORD).await.unwrap();
        assert_eq!(session2.payload().archive, b"newer-archive-bytes");
    }

    #[tokio::test]
    async fn duplicate_create_fails() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(&dir.path().join("vaults.sqlite"))
            .await
            .unwrap();
        vault
            .create("identity-1", PASSWORD, &payload())
            .await
            .unwrap();
        let result = vault.create("identity-1", PASSWORD, &payload()).await;
        assert!(result.is_err(), "identities are minted once");
    }

    #[tokio::test]
    async fn special_documents_survive_reopen() {
        // The Q5-a pointers are part of the sealed payload: recorded in the
        // session, resealed, and readable after a fresh unlock. Rows created
        // before the fields existed deserialize with `None` (serde default).
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vaults.sqlite");
        let vault = Vault::open(&path).await.unwrap();
        vault
            .create("identity-1", PASSWORD, &payload())
            .await
            .unwrap();

        let mut session = vault.unlock("identity-1", PASSWORD).await.unwrap();
        assert!(session.namestore_doc().is_none());
        assert!(session.directory_doc().is_none());
        session.record_special_documents("aa".repeat(32), "bb".repeat(32));
        session.store_snapshot(b"resnapped-archive").await.unwrap();

        let vault2 = Vault::open(&path).await.unwrap();
        let session2 = vault2.unlock("identity-1", PASSWORD).await.unwrap();
        assert_eq!(
            session2.namestore_doc().as_deref(),
            Some("aa".repeat(32).as_str())
        );
        assert_eq!(
            session2.directory_doc().as_deref(),
            Some("bb".repeat(32).as_str())
        );
        assert_eq!(session2.payload().archive, b"resnapped-archive");
    }

    #[tokio::test]
    async fn endpoint_secret_and_rotation_survive_reopen() {
        // The endpoint secret (ticket 003 item C) is part of the sealed
        // payload: boot records it, a UI rotation queues into `endpoint_next`,
        // and a fresh unlock sees both. Rows created before the fields
        // existed deserialize with `None` (serde default).
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vaults.sqlite");
        let vault = Vault::open(&path).await.unwrap();
        vault
            .create("identity-1", PASSWORD, &payload())
            .await
            .unwrap();

        let mut session = vault.unlock("identity-1", PASSWORD).await.unwrap();
        assert!(session.endpoint_secret().is_none());
        assert!(session.endpoint_next().is_none());
        // First boot: mint and record; a rotation queued on top; reseal.
        session.record_endpoint_secret([1u8; 32]);
        session.request_endpoint_rotation([2u8; 32]);
        session
            .store_snapshot(b"endpoint-resnapped-archive")
            .await
            .unwrap();

        let vault2 = Vault::open(&path).await.unwrap();
        let session2 = vault2.unlock("identity-1", PASSWORD).await.unwrap();
        assert_eq!(session2.endpoint_secret(), Some([1u8; 32]));
        assert_eq!(session2.endpoint_next(), Some([2u8; 32]));
        assert_eq!(session2.payload().archive, b"endpoint-resnapped-archive");

        // Boot promotion: recording the queued key clears the queue.
        let mut session2 = session2;
        session2.record_endpoint_secret([2u8; 32]);
        assert_eq!(session2.endpoint_secret(), Some([2u8; 32]));
        assert_eq!(session2.endpoint_next(), None);
    }

    #[tokio::test]
    async fn libp2p_transport_id_and_rotation_survive_reopen() {
        // The libp2p transport id (ticket 013) rides the sealed payload the
        // same way as the endpoint secret: a uniquely generated key (its
        // PeerId half is the second transport's phone number, distinct from
        // the identity), a rotation queues into `libp2p_next`, and a fresh
        // unlock sees both. Rows created before the fields existed
        // deserialize with `None` (serde default).
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vaults.sqlite");
        let vault = Vault::open(&path).await.unwrap();
        vault
            .create("identity-1", PASSWORD, &payload())
            .await
            .unwrap();

        let mut session = vault.unlock("identity-1", PASSWORD).await.unwrap();
        assert!(session.libp2p_secret().is_none());
        assert!(session.libp2p_next().is_none());
        session.record_libp2p_secret([3u8; 32]);
        session.request_libp2p_rotation([4u8; 32]);
        session.record_discovery(true);
        session
            .store_snapshot(b"libp2p-resnapped-archive")
            .await
            .unwrap();

        let vault2 = Vault::open(&path).await.unwrap();
        let session2 = vault2.unlock("identity-1", PASSWORD).await.unwrap();
        assert_eq!(session2.libp2p_secret(), Some([3u8; 32]));
        assert_eq!(session2.libp2p_next(), Some([4u8; 32]));
        assert!(session2.discovery());
        assert_eq!(session2.payload().archive, b"libp2p-resnapped-archive");

        // Boot promotion: recording the queued key clears the queue.
        let mut session2 = session2;
        session2.record_libp2p_secret([4u8; 32]);
        assert_eq!(session2.libp2p_secret(), Some([4u8; 32]));
        assert_eq!(session2.libp2p_next(), None);
        assert!(session2.discovery());
    }
}
