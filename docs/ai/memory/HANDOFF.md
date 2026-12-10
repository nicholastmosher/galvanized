# Handoff — cross-session continuity

> Refreshed each session. Overwrite old content — this is scratch, not record.
> Durable decisions go in `DECISIONS.md`; durable traps in `KNOWN_TRAPS.md`.

## Session: 2026-12-05 — endpoint identity (003 item C) + contacts first slice (item B)

**Ruled by Nick this session (verbatim in DECISIONS 2026-12-05, two entries):**
persist Iroh Endpoint IDs; an Endpoint ID is like a phone number (an
address — rotating means freshly making connections again); rotation is
explicit-only via a UI button; symmetric exchange + temporary dashboard UI
approved; then **"Go ahead"** on the contacts-port reconciliations: D1-a
(directory-record fields), contact petname as a record field (no Onomancy
pin — no per-contact anchor), D3 = the ruled three tabs (rows land on the
dashboard first and re-home).

**Item C LANDED** (endpoint identity, ticket 003/003):
1. Vault payload: `endpoint_secret` + `endpoint_next` (serde-defaulted);
   session methods `record_endpoint_secret`/`request_endpoint_rotation`;
   ride every `store_snapshot` reseal.
2. Boot: `resolve_endpoint_secret` (promote queue / first-boot mint+record /
   stable) reseals immediately when changed — a quick exit must not re-mint
   the number. `SyncHandle::create` takes the `[u8; 32]`; `endpoint_id()`.
3. Symmetric contacts/0 exchange: cards AND `ConnectionCard` lines both
   ways (`contacts.rs`, `peer_tickets` mpsc); known contacts re-aim at once
   (App drain; unknowns stash until invite consent — the answering side
   holds a redialable ticket now). `connect_from_card` returns
   `(PeerId, Option<ConnectionCard>)`; all callers re-aim.
4. UI: "Your connection address:" + **Get a New Address** (queues +
   reseals); `redial_unreachable` surfaces stale numbers.

**Item B first slice LANDED** (ticket 003/003):
1. Directory schema v4 (`directory.rs`): `ContactRecord` gains
   `petname`/`phone`/`email`/`notes` (field-tolerant read; v3 docs adopt).
2. Status bridge: rows read the existing `connected_peers` (two states;
   dial-in-flight later).
3. `address_book_view` (renamed from `add_contact_view`): pressable rows
   (● dot + petname → display name → short key + state) with
   `open_contact: Signal<Option<String>>`; drill-in page stub (Back,
   full-key copy via `hex_text`, live state, ticket presence) replaces the
   roster while open (the `open_doc` pattern). The full page body
   (metadata editor, petname actions, redial, copy, remove, shared
   documents — the 002 port) is the NEXT slice, then the three-tab split.

**Verified (EXECUTED this session):** `cargo test -p galvanized-vault` — 9
passed (endpoint round-trip test); `cargo test -p galvanized-nsh` — 37
passed, 1 ignored (relay dial test; directory v4 record test included);
`cargo fmt --check` clean; `cargo check --workspace` green. Pre-existing
flake seen once: `decompose_large_document_stays_change_level` (automerge
fragment-cache call-order; passed on the following runs — root-cause if it
recurs).

**Same-session follow-up — the address book bug:** Nick reported the
address book "never shows any contacts/connections" (first with the rows,
then the dynamic rewrite — both inert). Root cause PINNED in nsh-core's
own docs/source: **`Stored::with` is untracked** — reads through the
`directory` Stored subscribed to nothing, so neither nesting nor `dynamic`
could react to the directory binding's rehydrate (`contacts.set` DID
notify). Fix: the view reads the hoisted `contact_records` signal directly
(the same reason the doc list works — `doc_anchors` is a plain Signal).
Corrections applied: my first trap entry (nested-when depth-2 mechanism)
was disproven; KNOWN_TRAPS now records the Stored-read rule. FLAGGED: all
`namestore.with(...)` reads (petname rows, pinned-petname display) share
the dormant defect — fix when petname actions land. Verification:
37 + 1 ignored green, fmt clean. Needs Nick's GUI re-check.

**Decompose flake mechanism (further observation):** the two `decompose`
tests fail ALTERNATELY across runs (one fails, the other passes, next run
swaps) but ALL pass serially (`-- --test-threads=1`). Consistent with the
documented call-order dependence: parallel test threads interleave calls
across docs. Test-infra flake, not a code defect; serial is the clean
verification for that module.

**Handing to next session:**
- **Item B is CODE-COMPLETE** (page body landed — see ticket 003): remaining
  UI work = the D3 **three-tab split** (Contacts/Documents/Settings;
  re-home the address book + connections sections + identity/settings
  controls) then hover popups on rows.
- **Nick's GUI verification (the whole contacts surface):** exchange tickets
  both ways; rows appear live; press row → page (identity copy, their-ticket
  copy, address line, REDIAL); type phone/notes → persists across restart;
  set/remove petname → row label updates; shared-documents section shows
  their access levels; REMOVE → confirm → their grants revoked (verify a
  revoked peer stops syncing), record gone, vault reseals. PLUS the endpoint
  identity checks from item C (same address across restart, rotate → first
  dial teaches contacts).
- 008 remainders: multi-peer restart/kill smoke w/ `--peer` dirs; Q2 compact
  cadence; then Onomancy 002 scope ruling.
