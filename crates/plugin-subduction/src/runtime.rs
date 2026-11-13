//! Runtime glue for the Subduction engine on Galvanized's tokio runtime.
//!
//! Decision Q7 (RATIFIED 2026-11-10, option b): bypass `subduction_tokio`
//! and provide our own [`Spawn`] + [`Timeout`] impls. Galvanized already
//! runs a multi-thread tokio runtime (`#[tokio::main]` in
//! `crates/app-galvanized/src/bin/main.rs`), and the `plugin-p2p` actor
//! captures `tokio::runtime::Handle::current()` for its work.
//!
//! Only the `Sendable` forms are implemented: Galvanized is native (no
//! Wasm/`Local` path), so the engine is built for `Sendable` and these
//! impls spawn on the tokio runtime directly. (`subduction_tokio::Tasks`
//! captures `Handle::current()` and spawns via the stored handle; these
//! impls mirror that, without the registry/tracker/cancel-token
//! machinery the `P2p` actor's `ShutdownManager` + `JoinSet` provide.)

use std::time::Duration;

use future_form::Sendable;
use futures::{FutureExt, future::Abortable, future::BoxFuture, stream::AbortHandle};
use subduction_core::{spawn::Spawn, timeout::TimedOut};

/// Spawner backed by `tokio::spawn` on the default runtime.
///
/// The default runtime is the `#[tokio::main]` runtime, whose handle is
/// what `plugin-p2p`'s actor captures. Cheap to clone (zero-sized).
#[derive(Debug, Clone, Copy, Default)]
pub struct GalvanizedSpawn;

impl Spawn<Sendable> for GalvanizedSpawn {
    fn spawn(&self, fut: BoxFuture<'static, ()>) -> AbortHandle {
        let (handle, reg) = AbortHandle::new_pair();
        tokio::spawn(Abortable::new(fut, reg));
        handle
    }
}

/// Timeout backed by `tokio::time::timeout`.
#[derive(Debug, Clone, Copy, Default)]
pub struct GalvanizedTimeout;

impl subduction_core::timeout::Timeout<Sendable> for GalvanizedTimeout {
    fn timeout<'a, T: 'a>(
        &'a self,
        dur: Duration,
        fut: BoxFuture<'a, T>,
    ) -> BoxFuture<'a, Result<T, TimedOut>> {
        let boxed = fut.boxed();
        Box::pin(async move { tokio::time::timeout(dur, boxed).await.map_err(|_| TimedOut) })
    }
}
