//! # `galvanized-sync`
//!
//! Subduction-based sync for Galvanized, built on the Ink & Switch stack
//! (Subduction + Keyhive + Onomancy). This crate provides:
//!
//! - [`SubductionHandler`] — an Iroh [`ProtocolHandler`](iroh::protocol::ProtocolHandler)
//!   that accepts Subduction connections on `subduction_iroh::ALPN` over
//!   Galvanized's shared `plugin-p2p` `Endpoint`, runs the Subduction
//!   challenge-response handshake, and feeds the authenticated connection
//!   to the engine.
//! - [`SubductionSync`] / [`SyncExt`] (`cx.sync()`) — the
//!   GPUI-entity API seed. The entity owns the shared Subduction engine
//!   and the Iroh `Endpoint`, and exposes [`SyncCx::dial`] to establish
//!   an authenticated connection to a remote peer.
//!
//! ## First-milestone state
//!
//! Decisions Q1–Q8 (RATIFIED 2026-11-10, see
//! `docs/ai/tickets/002-subduction-keyhive-exploration/003`):
//!
//! - **Auth gating** is permissive-connect + deny-all-fetch/put
//!   ([`GalvanizedPolicy`]). The transport works (handshakes complete,
//!   connections establish) but nothing syncs until a Keyhive-backed
//!   policy replaces this one through the same `Arc::new(policy)` seam.
//!   Privacy is exercised at the document level, not the connection
//!   level — following Subduction/Keyhive's two-gate model.
//! - **Signer** is [`MemorySigner`] (placeholder; vault-backed later).
//! - **Storage** is in-memory [`MemoryStorage`].
//! - **Runtime** is Galvanized's own [`GalvanizedSpawn`] / [`GalvanizedTimeout`]
//!   over the `#[tokio::main]` runtime (bypasses `subduction_tokio`).
//!
//! The signer is marked `// PLACEHOLDER` in [`sync::init`]: it is a real,
//! functioning mechanism for the transport-only milestone, not a mock,//! but it is non-persistent and must be replaced before any
//! identity-sensitive work lands.

mod policy;
mod protocol;
mod runtime;
mod sync;

pub use protocol::{GalvanizedSubduction, SubductionProtocol};
pub use sync::{SubductionSync, SyncCx, SyncExt, init};
