//! The identity vault: password-unlocked keying material for galvanized-nsh.
//!
//! Pure Rust — no NSH/GPUI dependencies. The NSH layer wraps this with its
//! create/unlock screens (ticket 008 Q3): one sqlite registry row per
//! keyhive identity; the encrypted payload holds the Ed25519 signing key +
//! the keyhive archive snapshot.

pub mod crypto;
pub mod vault;

pub use crypto::VaultCryptoError;
pub use vault::{UnlockedVault, Vault, VaultError, VaultPayload};
