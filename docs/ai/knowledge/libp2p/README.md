# libp2p (peer-to-peer networking for Rust)

**What:** the libp2p networking stack — galvanized's candidate alternative
transport (ticket `002-subduction-keyhive-exploration/013`, the libp2p
experiment in galvanized-nsh).
**Version pin / staleness:** the *local* rust-libp2p checkout in this
workspace is pinned at `b8c3b282` (2022-09-05) — several major versions
before the 0.5×-era crate reorganization. Facts in this subject come from
that checkout; any 013 work must re-verify API shapes against the libp2p
version actually adopted.
**Canonical source:** the checkout at
`/Users/nick/git/github.com/libp2p/rust-libp2p` (workspace-local; upstream
<https://github.com/libp2p/rust-libp2p>).
**Notes:**

- [swarm-integration-shape.md](swarm-integration-shape.md) — the
  integration surface an embedding app drives: `Swarm`, behaviour
  composition, request-response/gossipsub, and the leak surface a
  ports/adapters seam must wrap (RELAYED; 2022-era pin).
