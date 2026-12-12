# 007 — Notifications inbox (invitations and similar notifications)

**Status:** DRAFT
**Depends on:** 006 (share invites are the first producer; the inbox is
their consent surface)

## Why

Nick (2026-12-11): peers receiving a share accept it from an inbox — "an
inbox where invitations and similar notifications are collected and
viewed." Today the only notification surface is the transient alert
dialog wired to one-shot mpsc drains: the contacts `InviteRequest` gate is
drained in `App` (`lib.rs:752` creates the channel, `784+` the drain) into
a single alert. Miss the moment — away from the keyboard, or another
dialog is up — and the invitation is gone; nothing records it anywhere.
The generalized ask, a durable viewable queue of invitations *and future
notification kinds* (share receipts, endpoint-rotation notices, discovery
events from 003/004), does not exist.

## Current state (anchors — re-derive before leaning on)

- `crates/galvanized-nsh/src/lib.rs:752-784+` — the `invite_rx`
  one-shot drain + alert; accept/decline leave no record.
- Registry precedents in this tree: the directory doc is the ruled
  home for per-contact records (002/008 Q5-a: "no cutouts — the
  directory doc IS the registry"); the namestore doc carries petname
  edges (002/008; the `NameStoreBinding` in `onomancy.rs`). A
  persisted inbox needs an equally-ruled home.
- Device-scoped alternative: fields of the vault payload
  (`vault.rs:36-55` schema; `record_*` setters) — device-local, not
  synced across the identity's devices.
- UI: the dashboard's single-page shape today, with the ruled but
  un-landed three-tab split (003/003 item D3) as the future home for
  an inbox surface.

## Proposal

1. **Records.** An inbox record:
   `{ id, kind, payload, arrived_at, read, status }` — `kind` is a
   data-driven enum (string tag), starting with share-invite; later
   kinds (share receipt, contact invite, discovery notices) are new
   tag values plus their payload shapes, not new storage. Producers:
   006's responder; the contacts `InviteRequest` drain can route
   through the inbox as well so a first-sighting invitation is never
   lost — the alert becomes one presentation of a record, not the
   record itself.
2. **Storage (design-first).** Candidates: (a) an owner-owned sealed
   keyhive document like the directory doc — synced across that
   identity's devices, reuses the special-doc plumbing
   (`ensure_special_documents`, `lib.rs:130+`), matches the directory
   precedent (INFERRED as the right match since invitations are
   per-identity); (b) rows in the vault payload or a local redb
   column — device-only, simplest, but invites vanish across devices.
   This ticket proposes (a) unless Nick rules otherwise.
3. **UI.** An inbox surface with an unread badge: rows with kind +
   summary + inline actions (Accept / Decline / Dismiss). Accepting a
   share-request performs 006's accept — in its one-frame flow the
   request already carries the doc anchor, so accept binds it into
   the local store to sync and shows the doc's carried name, marking
   the record done. Alerts may still fire, but the record outlives
   the dialog — the missed-alert race this ticket exists to close.
4. **Retention.** Terminal actions (accept/decline) keep the row with
   a status; dismiss deletes. Trimming old records can ride the ruled
   compact cadence from 002/008's sweep (unruled for inbox — design
   question below).

## Design questions for Nick

1. **Storage home** — sealed keyhive doc (synced, directory
   precedent) vs. device-local vault field. Recommend the doc.
   (Note 2026-12-11: the *A-side pending-send* state was ruled into
   directory fields via 005/006; this question concerns the inbox's
   own *received* records — if the ruled answer here is (a), both
   live on sealed keyhive docs and the directory precedent
   strengthens.)
2. **Alert relationship** — inbox-first (alerts only while online/focus)
   vs. both (alert AND durable record, this proposal). Confirm.
3. **Initial producers** — share-invite + contacts invite only, or
   also route gossip/rotation notices now? Recommend the two, with
   kinds data-driven so later kinds are additive.

## Verification

- `cargo fmt / clippy / test -p galvanized-nsh`: record round-trip,
  unread counting, accept/decline/dismiss state-machine unit tests.
- Headless: two-peer — B offline while A shares; B boots with the
  invite sitting unread; accept → doc bound via 006's path; record
  survives restart (special-doc sweep + reseal).
- Runtime: badge + list smoke, light/dark screenshots.
