//! Authorization policy for Galvanized's Subduction engine.
//!
//! Implements the two-gate model Subduction/Keyhive use (decision Q4,
//! RATIFIED 2026-11-10): the connection gate is permissive — any peer
//! with a valid Ed25519 key may connect, so onboarding (contact-card
//! exchange over a connection) works — and the *document* gate is
//! deny-by-default. With [`GalvanizedPolicy`] installed, the engine
//! accepts handshakes and establishes authenticated connections, but
//! refuses every fetch and put: nothing syncs until a real
//! [`SubductionKeyhive`](https://docs.rs/subduction_keyhive) policy
//! replaces this one through the same `Arc::new(policy)` seam.
//!
//! Privacy is exercised at the document level, not the connection level.

use std::vec::Vec;

use core::convert::Infallible;

use future_form::{FutureForm, Local, Sendable, future_form};
use sedimentree_core::id::SedimentreeId;
use subduction_core::{
    peer::id::PeerId,
    policy::{connection::ConnectionPolicy, storage::StoragePolicy},
};
use subduction_crypto::verified_author::VerifiedAuthor;

/// Galvanized's first-deliverable policy.
///
/// Connections are permissive (onboarding); fetch/put are denied until a
/// Keyhive-backed policy is installed.
///
/// This is a placeholder in the sense of `AGENTS.md`: it is a real,
/// functioning mechanism (the gate exists and is closed), not a mock.
/// The closed gate is the intended first-milestone state.
#[derive(Debug, Clone, Copy, Default)]
pub struct GalvanizedPolicy;

/// Fetch/put refusal reason. Carries no information because the
/// first-milestone gate is unconditional: nothing is authorized.
#[derive(Debug, Clone, Copy, thiserror::Error)]
#[error("authorization not configured: sync disabled until a Keyhive policy is installed")]
pub struct AuthorizationNotConfigured;

#[future_form(Sendable, Local)]
impl<Async: FutureForm> ConnectionPolicy<Async> for GalvanizedPolicy {
    type ConnectionDisallowed = Infallible;

    fn authorize_connect(
        &self,
        _peer: PeerId,
    ) -> Async::Future<'_, Result<(), Self::ConnectionDisallowed>> {
        // Permissive by design: a fresh peer must be able to connect
        // before it is known, so onboarding (contact-card exchange)
        // can happen over the connection. The privacy gate is on
        // data, below.
        Async::from_future(async { Ok(()) })
    }
}

#[future_form(Sendable, Local)]
impl<Async: FutureForm> StoragePolicy<Async> for GalvanizedPolicy {
    type FetchDisallowed = AuthorizationNotConfigured;
    type PutDisallowed = AuthorizationNotConfigured;

    fn authorize_fetch(
        &self,
        _peer: PeerId,
        _sedimentree_id: SedimentreeId,
    ) -> Async::Future<'_, Result<(), Self::FetchDisallowed>> {
        Async::from_future(async { Err(AuthorizationNotConfigured) })
    }

    fn authorize_put(
        &self,
        _requestor: PeerId,
        _author: VerifiedAuthor,
        _sedimentree_id: SedimentreeId,
    ) -> Async::Future<'_, Result<(), Self::PutDisallowed>> {
        Async::from_future(async { Err(AuthorizationNotConfigured) })
    }

    fn filter_authorized_fetch(
        &self,
        _peer: PeerId,
        _ids: Vec<SedimentreeId>,
    ) -> Async::Future<'_, Vec<SedimentreeId>> {
        // Nothing is authorized, so the filtered set is always empty.
        Async::from_future(async { Vec::new() })
    }
}
