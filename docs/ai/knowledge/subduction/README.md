# subduction / keyhive (sync + access-control stack)

**What:** the Ink & Switch stack galvanized syncs with — `subduction_core` /
`subduction_iroh` / `subduction_keyhive` / `sedimentree_core` (git-pinned)
plus `keyhive_core` (git-pinned); sedimentree content sync, the SUK
keyhive-event protocol, and the keyhive archive/event storage.
**Versions in use (workspace pins):** subduction stack at rev `9715a472`
(both the direct deps and the `[patch.crates-io]` entries), keyhive stack
at rev `4fab17be` (`keyhive_core` 0.12.3).
**Canonical sources:** the pinned git checkouts under
`~/.cargo/git/checkouts/subduction-*/9715a47/` and `keyhive-*/4fab17b/`.
**Notes:**

- [keyhive-storage.md](keyhive-storage.md) — the `KeyhiveProtocol` storage
  surface the owner wires at boot: `ingest_from_storage`, the batch
  `archive_threshold` (one archive file instead of N event files), and the
  periodic `compact` fold — all under one stable `StorageHash`.
- [host-seams.md](host-seams.md) — the seams a host fills across the stack:
  subduction's `Config` effects bundle (storage/policy/signer/timeout/spawn,
  as galvanized pins it), keyhive's 8-parameter `Keyhive` construction, and
  onomancy's `Namestore` resolution port (observed where galvanized's tree
  pins them, relayed where only upstream sources were read).
