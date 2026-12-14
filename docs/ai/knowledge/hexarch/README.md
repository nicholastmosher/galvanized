# hexagonal architecture (ports & adapters) for Rust

**What:** the ports-and-adapters application pattern as distilled for
galvanized's needs — its vocabulary, its Rust mechanics (trait bounds,
model/error discipline), its boundary rules and fit criteria — from the
How To Code It guide, plus how the pattern maps onto a peer-to-peer app.
**Version pin:** the guide page self-labels **v1.1.7** (Parts I–IV present;
"Part V: Advanced" is announced but not yet published — retry/caching recipes
absent as of 2026-12-13; re-check when it publishes).
**Canonical source:** <https://www.howtocodeit.com/guides/master-hexagonal-architecture-in-rust>
**Notes:**

- [rust-hexagonal-pattern.md](rust-hexagonal-pattern.md) — the pattern's
  operational facts and the p2p adjustments (two driving faces,
  event-shaped ports, transport-shaped adapters). Galvanized-specific
  anchors, mapping and the recommendation live in ticket
  `002-subduction-keyhive-exploration/014` (hexagonal architecture for the
  p2p core).
