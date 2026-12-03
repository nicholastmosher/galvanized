//! Vault crypto: password → Argon2id → AES-256-GCM-SIV, zeroized keys.

use std::path::Path;

use aes_gcm_siv::{
    Aes256GcmSiv, Nonce,
    aead::{Aead, KeyInit, Payload},
};
use argon2::Argon2;
use ed25519_dalek::SigningKey;
use rand::RngCore;
use zeroize::{Zeroize, Zeroizing};

/// Why a vault crypto operation failed.
#[derive(Debug, thiserror::Error)]
pub enum VaultCryptoError {
    /// The stored ciphertext failed authentication — almost always a wrong
    /// password.
    #[error("authentication failed (wrong password or corrupt vault)")]
    Auth,
    /// Argon2 key derivation failed.
    #[error("key derivation failed: {0}")]
    Kdf(String),
    /// Randomness failed.
    #[error("randomness failed")]
    Random,
    // (retained variant: rand 0.9's fill_bytes is infallible in practice,
    // but the variant keeps the error taxonomy stable)
    /// I/O on the vault file failed.
    #[error("vault file io: {0}")]
    Io(#[from] std::io::Error),
}

/// The Argon2id derivation with plugin-vault's tuned parameters.
fn derive_key(password: &str, salt: &[u8]) -> Result<[u8; 32], VaultCryptoError> {
    let mut key = Zeroizing::new([0u8; 32]);
    Argon2::new(
        argon2::Algorithm::Argon2id,
        argon2::Version::V0x13,
        argon2::Params::default(),
    )
    .hash_password_into(password.as_bytes(), salt, &mut *key)
    .map_err(|e| VaultCryptoError::Kdf(e.to_string()))?;
    Ok(*key)
}

fn random_bytes<const N: usize>() -> Result<[u8; N], VaultCryptoError> {
    let mut out = [0u8; N];
    rand::rng().fill_bytes(&mut out);
    Ok(out)
}

/// Encrypt `plaintext` with a derived/wrapped session `key` and the row
/// salt as AAD. Returns `(nonce, ciphertext)`.
pub fn seal_with_key(
    key: &[u8; 32],
    salt: &[u8],
    plaintext: &[u8],
) -> Result<(Nonce, Vec<u8>), VaultCryptoError> {
    let cipher = Aes256GcmSiv::new(key.into());
    let nonce_bytes: [u8; 12] = random_bytes()?;
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(
            nonce,
            Payload {
                msg: plaintext,
                aad: salt,
            },
        )
        .map_err(|_| VaultCryptoError::Auth)?;
    Ok((*nonce, ciphertext))
}

/// Decrypt a payload sealed by [`seal_with_key`] under the same `key` and
/// salt. Fails with [`VaultCryptoError::Auth`] on mismatch.
pub fn open_with_key(
    key: &[u8; 32],
    salt: &[u8],
    nonce: &[u8],
    ciphertext: &[u8],
) -> Result<Vec<u8>, VaultCryptoError> {
    let cipher = Aes256GcmSiv::new(key.into());
    cipher
        .decrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: ciphertext,
                aad: salt,
            },
        )
        .map_err(|_| VaultCryptoError::Auth)
}

/// Seal `plaintext` under `password` with the row's `salt` (derive first).
/// Returns `(nonce, ciphertext)` for the registry row.
pub fn seal(
    password: &str,
    salt: &[u8],
    plaintext: &[u8],
) -> Result<(Nonce, Vec<u8>), VaultCryptoError> {
    seal_with_key(&derive_key(password, salt)?, salt, plaintext)
}

/// Open a payload sealed by [`seal`]. Fails with [`VaultCryptoError::Auth`]
/// on a wrong password.
pub fn open(
    password: &str,
    salt: &[u8],
    nonce: &[u8],
    ciphertext: &[u8],
) -> Result<Vec<u8>, VaultCryptoError> {
    open_with_key(&derive_key(password, salt)?, salt, nonce, ciphertext)
}

/// The session key: the Argon2id derivative held for the unlock session so
/// snapshots re-seal without re-prompting. Zeroized on drop.
pub fn session_key(password: &str, salt: &[u8]) -> Result<Zeroizing<[u8; 32]>, VaultCryptoError> {
    Ok(Zeroizing::new(derive_key(password, salt)?))
}

/// The Ed25519 signing key from vault-payload bytes.
#[must_use]
pub fn signing_key_from_bytes(bytes: &[u8; 32]) -> SigningKey {
    SigningKey::from_bytes(bytes)
}

/// The signing key bytes to store in a vault payload.
#[must_use]
pub fn signing_key_to_bytes(key: &SigningKey) -> [u8; 32] {
    key.to_bytes()
}

/// Generate the per-vault salt (created once, stored in the row).
pub fn new_salt() -> Result<[u8; 16], VaultCryptoError> {
    random_bytes()
}

/// Wipe a key material buffer in place.
pub fn wipe(buf: &mut [u8]) {
    buf.zeroize();
}

/// Read a vault file's raw bytes.
pub fn read_file(path: &Path) -> Result<Vec<u8>, VaultCryptoError> {
    Ok(std::fs::read(path)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_open_round_trip() {
        let salt = new_salt().unwrap();
        let (nonce, ciphertext) = seal("correct horse", &salt, b"payload").unwrap();
        let opened = open("correct horse", &salt, nonce.as_slice(), &ciphertext).unwrap();
        assert_eq!(opened, b"payload");
    }

    #[test]
    fn wrong_password_fails_authentication() {
        let salt = new_salt().unwrap();
        let (nonce, ciphertext) = seal("right", &salt, b"payload").unwrap();
        let result = open("wrong", &salt, nonce.as_slice(), &ciphertext);
        assert!(matches!(result, Err(VaultCryptoError::Auth)));
    }

    #[test]
    fn signing_key_round_trips_through_bytes() {
        // The vault stores raw Ed25519 bytes; the keyhive MemorySigner is a
        // thin wrapper the caller re-wraps on unlock. Compare verifying
        // keys through dalek directly.
        let signer = SigningKey::from_bytes(&[7u8; 32]);
        let bytes = signing_key_to_bytes(&signer);
        let restored = signing_key_from_bytes(&bytes);
        assert_eq!(
            signer.verifying_key(),
            ed25519_dalek::VerifyingKey::from(&restored)
        );
    }
}
