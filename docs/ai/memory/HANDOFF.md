# Handoff — cross-session continuity

> Refreshed each session. Overwrite old content — this is scratch, not record.
> Durable decisions go in `DECISIONS.md`; durable traps in `KNOWN_TRAPS.md`.

## Session: 2026-12-05 — endpoint identity persistence (003 item C)

**Ruled by Nick this session (verbatim in DECISIONS 2026-12-05):** do the
work to persist Iroh Endpoint IDs; treat an Endpoint ID like a phone
number (an address — rotating means freshly making connections again);
rotation is explicit-only via a UI button; the symmetric exchange and the
temporary dashboard UI home both approved.

**LANDED (item C, ticket 003-nsh-ui-flows/003):**

1. **Vault payload** (`galvanized-vault/vault.rs`): `endpoint_secret`
   (the in-use Iroh `SecretKey` bytes) + `endpoint_next` (a queued
   rotation), both serde-defaulted — legacy rows deserialize. Session
   methods `record_endpoint_secret` (promote + clear) /
   `request_endpoint_rotation` / accessors; both ride every
   `store_snapshot` reseal. Test `endpoint_secret_and_rotation_survive_reopen`.
2. **Boot resolve** (`lib.rs::resolve_endpoint_secret`, shared with the
   restart-test boot helper): queued rotation promotes (binding the new
   key, clearing the queue), first boot mints-and-records, otherwise the
   stored secret binds. Boot reseals immediately when changed — a quick
   exit before the periodic snapshot loop must not silently re-mint the
   number (= an accidental rotation). `SyncHandle::create` now takes the
   `[u8; 32]` secret and binds `secret_key(...)`; `endpoint_id()` added
   for display.
3. **Symmetric contacts/0 exchange** (`contacts.rs`): each side sends its
   keyhive contact card AND its current `ConnectionCard` line (the
   "phone number"). Responder-side delivery via a new `peer_tickets`
   mpsc — known contacts get their stored ticket re-aimed at once
   (`drain` in App), a first sighting's line is stashed in
   `exchanged_tickets` until the invite consent, and the answering side
   of ANY introduction now holds a redialable ticket (supersedes the
   2026-12-03 "answering side never receives a ticket" note). Dialer
   side: `connect_from_card` returns `(PeerId, Option<ConnectionCard>)`
   and every caller re-aims its stored ticket onto the fresh line (paste
   path, boot redial). `endpoint_addr_of` free fn shared by ticket +
   responder reply.
4. **UI**: dashboard Connections section shows "Your connection
   address:" + **Get a New Address** (button queues `endpoint_next` and
   reseals immediately, status text confirms); redial failures land in
   `redial_unreachable` ("Not reachable (they may have a new address —
   exchange tickets again)"). Temporary home per D3-pending ruling.
5. **Tests**: `endpoint_id_is_stable_across_restart`,
   `endpoint_rotation_applies_at_next_boot`, dial test extended to
   assert the bi-directional line trade (`a_line_rx`).

**Verified (EXECUTED this session):** `cargo test -p galvanized-vault`
— 9 passed; `cargo test -p galvanized-nsh` — 36 passed, 1 ignored (the
relay dial test); `cargo fmt --check` clean; `cargo check --workspace`
green. One flake seen once and not reproducible:
`decompose_large_document_stays_change_level` (60 vs 64 level-0 commits;
automerge fragment-cache behavior, KNOWN_TRAPS call-order note; passed
on the immediately following run) — unrelated to this diff.

**Handing to next session:**
- **Runtime hand verification by Nick (two peers, GUI):** restart
  stability (same address), rotate A → restart → A's redial teaches B
  the new number (B's record updates), unreachable list shows when a
  peer has rotated and cannot be told.
- **Ticket 003 item B** (address-book rows + per-contact page): needs
  D1 confirm (directory-doc fields ★ recommended), D3 (tabs ★ vs
  dashboard), petname assignment, ConnState bridge.
- 008 remainders: multi-peer restart/kill smoke w/ `--peer` dirs; Q2
  compact cadence; then Onomancy 002 scope ruling.
- The decompose flake (above): if it recurs, root-cause before trusting
  the suite.
