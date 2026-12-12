# 007 — Notifications inbox (invitations and similar notifications)

**Status:** REFINED — all design questions ruled by Nick in chat
2026-12-11 (see Rulings); ready to pick up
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
- UI: the dashboard's three-tab split (003/003 item D3) — verified
  live in-tree 2026-12-11: `Tab` { Contacts, Documents, Settings }
  (`ui/mod.rs:511-515`), `tab_strip` (`ui/mod.rs:539+`), the
  `active_tab` signal (`lib.rs:715-721`), and `dashboard_view`
  switching on it (`ui/mod.rs:630+`). The notifications tab joins
  this set.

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
2. **Storage — ruled (2026-12-11): the sealed keyhive doc.** An
   owner-owned sealed keyhive document like the directory doc —
   synced across that identity's devices, reuses the special-doc
   plumbing (`ensure_special_documents`, `lib.rs:130+`), matches the
   directory precedent (invitations are per-identity). Device-local
   vault-payload/redo rows were declined (invites would vanish
   across devices).
3. **UI.** A **notifications tab** with an unread badge: unread rows
   with kind + summary + inline actions (Accept / Decline for share
   invites); a dedicated **archive view** reviews read records. The
   tab split is live in-tree (`Tab` { Contacts, Documents, Settings
   }, `ui/mod.rs:511-515`; the `active_tab` signal,
   `lib.rs:715-721`), so the inbox surface joins the tab set (exact
   fit is an implementation choice; Nick: "may change it later").
   Accepting a share-request performs 006's accept — in its
   one-frame flow the request already carries the doc anchor, so
   accept binds it into the local store to sync; the display shows the
   anchor (G1, 2026-12-11: the frame carries no name) and the recipient
   names their own held copy per 003/008's petname re-rule. Alerts
   still fire (ruled: both), but the record
   outlives the dialog — the missed-alert race this ticket exists to
   close.
4. **Retention — ruled (2026-12-11): durable until explicitly
   deleted; no automatic trimming.** Records move through three
   states: **Unread** — visible in the inbox, reverse chronological
   (most recent first); **Read** — hidden from the inbox, viewable
   in the dedicated archive view where past notifications are
   reviewed; **Deleted** — actually deleted. INFERRED: acting on a
   record (share-invite accept/decline, contact-invite response)
   marks it read and keeps the outcome in the record's status so the
   archive shows what happened; explicit Delete is the only exit.

## Rulings (Nick, 2026-12-11, in chat)

1. **Storage home — ruled: sealed keyhive doc.** The directory-doc
   precedent stands; the inbox doc is an owner-owned sealed keyhive
   document like the directory doc. With the 005/006 pending-send
   ruling, both halves of the share flow now live on sealed keyhive
   docs.
2. **Alert relationship — ruled: both.** Alerts fire and the durable
   record is kept; the inbox is the safety net for missed-alert
   moments.
3. **Initial producers — ruled: just the two.** Share-invite (006)
   and the contacts `InviteRequest` drain; `kind` stays data-driven
   so later kinds (share receipts, rotation notices, 003/004
   discovery events) are additive.
4. **Retention — ruled: records stay durable until explicitly
   deleted.** States: Unread (visible, newest first) → Read (hidden;
   dedicated archive view for review) → Deleted (actually deleted).
   No compact-cadence trimming for inbox records.
5. **Home — ruled: a notifications tab.** Verified against the tree
   during the ruling — the three-tab split is live (`Tab`
   { Contacts, Documents, Settings }, `ui/mod.rs:511-515`;
   `dashboard_view` 630-667; `active_tab` signal,
   `lib.rs:715-721`). Nick: "sufficient for now, we may change it
   later."

## Design questions for Nick

None open — all ruled in chat 2026-12-11 (see Rulings).

## Verification

- `cargo fmt / clippy / test -p galvanized-nsh`: record round-trip,
  unread counting, accept/decline + the unread/read/deleted
  state machine, archive-view filtering.
- Headless: two-peer — B offline while A shares; B boots with the
  invite sitting unread; accept → doc bound via 006's path; record
  survives restart (special-doc sweep + reseal).
- Runtime: badge + inbox/archive smoke, light/dark screenshots.
