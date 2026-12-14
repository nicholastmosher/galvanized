//! libp2p-backed transport seam for the peer-to-peer sync layer.
//!
//! Feature-gated: the default build runs the iroh transport in `crate::sync`
//! unchanged; enabling the `libp2p` feature additionally compiles this
//! module. The seam is a command-queue + event-drain split — callers hold a
//! handle, issue commands, and consume events through channels, so the
//! transport (iroh today, libp2p in this module) stays behind the seam and
//! out of app code.
