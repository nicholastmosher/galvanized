# 002 — Contact full page (address book view + per-contact page)

## Status

REFINED — all five open questions ruled by Nick on 2026-11-28 (rulings in
[`DECISIONS`](../../memory/DECISIONS.md), 2026-11-28). **Implemented
2026-11-28**: all unit + probe tests green; pending Nick's two-peer hand
verification before DONE. Scoping written against the code as of
`Add galvanized/contacts/0 protocol` (suwllkun, 2026-11-28) and the
2026-11-24/25 rulings.

## Problem

Ticket 001 decision 5 gives each Contact a full page in the address book, and
ruling 2026-11-24 gives each Contact a local Automerge metadata doc + petname.
Item 2 landed the registration, card, and handshake machinery; the metadata
docs are anchored but have **no editor**, rows are not clickable, and nothing
surfaces a single Contact's details. This ticket scopes the user-facing
surface: the address book view (list) and the dedicated per-contact page.

## User flows

### Address book view (list)

The Contacts tab keeps its current three sections (Identity / Address Book /
Add Contact) with one change: **rows become pressable**.

```
┌───────────────────────────────┐
│ Identity      ◤unchanged      │
│  3RFyJz…  [Copy Card]         │
│ Address Book                  │
│  ● alice            Connected ▸│
│  ● 3RFyJzQr9…      Disconnected ▸│
│ [Add Contact…]                │
└───────────────────────────────┘
```

- Row = status dot (live) + **petname if pinned, else short key** + state
  label. Same reactive shape as today (`each` + per-cell closures; the trap in
  KNOWN_TRAPS applies to any derived row state).
- Press → opens that Contact's full page. No confirm, no delay: the page is
  read-only-adjacent, it is the natural "drill in" target.
- Empty and loading states stay as they are.

### Per-contact page (a peer's Contact)

Replaces the Contacts tab's content while open (the same signal-driven
navigation the Documents tab's typed editor already uses); ← Back returns to
the list. Adapts ticket 001's sketch to the amended ruling (connection card
only, local metadata doc):

```
┌───────────────────────────────┐
│ ← Back      alice            ●│
│                               │
│ Identity                      │
│  3RFyJzQr9… (full key [Copy]) │
│  Their card          [Copy]   │
│                               │
│ Connection                    │
│  ● Connected                  │
│  Endpoint: <relay/direct line>│
│  [Redial]                     │
│                               │
│ My notes (local, private)     │
│  phone  [____________]        │
│  email  [____________]        │
│  notes  [____________]        │
│                               │
│ Petname                       │
│  alice               [Set]    │
│  pinned at  ~/contacts/alice  │
│        [Remove petname]       │
│                               │
│ Shared documents              │
│  • notes        your access: Edit │
│  • team-log     your access: Read │
│                               │
│ [Remove Contact]              │
└───────────────────────────────┘
```

- **Identity**: the full Keyhive ID (hex; copy whole key). This is *who they
  are*, immutable — the page's only non-editable anchor.
- **Their card [Copy]** (ruled 2026-11-28): copies the connection card the
  Contact gave you so it can be pasted to a third peer. The invite prompt
  still gates the pairing: the third peer's dial shows *them* the
  "Incoming Contact invite" prompt, which they accept or decline.
- **Connection**: live status from `connection_states`, endpoint line from the
  card's stored endpoints when known, [Redial] → re-dial from the stored
  endpoints (see §Mechanics).
- **My notes**: the metadata editor over the Contact's local doc — phone /
  email / notes, three text fields bound live (edits write immediately; no
  save button — the doc is the store, matching the Documents editor).
- **Petname**: single petname per Contact, pinned in the namestore to the
  contact's metadata-doc anchor. [Set] assigns; assigning when one is already
  pinned **replaces** (unpins the old path) so one Contact carries one petname;
  [Remove petname] unpins. Rows elsewhere render `petname_display`.
- **Shared documents**: every document in the app's doc list where
  `access_for_doc(contact, doc)` resolves, with the Contact's power level.
  The Contact page renders this read-only; granting happens from the
  documents side (items 4/5). Docs they have shared *with* you appear in the
  mixed list (item 4), not here.
- **Remove Contact**: destructive, behind a confirm dialog; revokes all their
  grants on your documents, closes the live session where the sync side
  allows, and unpins the petname (ruled 2026-11-28).

### Your own identity (the "self" view)

What a user sees for *themselves* today is the tab header: short key +
[Copy Card]. Nothing about you is editable, **by design**: the identity is
self-certifying (the key is the person), the card is derived (id + endpoint),
and names are given *by each peer* via their own petname — there is currently
nowhere to publish a display name from. This scope keeps it that way; if a
self page is wanted (endpoint/reachability detail, full-key copy), it is a
small follow-up, not part of item 3. What would make the "self" editable
(display name, about-me) is a *profile* protocol — out of scope here (see
§Out of scope).

### What can and cannot be seen about peers' Contacts (privacy properties)

- Your address book, your petnames, and your per-Contact notes are **local,
  never published** (ruling 2026-11-24). No peer ever sees them. They must be
  **encrypted at rest when the persistent store lands** (ruled deferred,
  2026-11-28): for now the in-memory stores are used as-is — nothing is on
  disk, and nothing about this data ever goes over the wire.
- About a Contact you see exactly: their identity key, the card they (or an
  introducer) gave you, whether they are connected *to you* right now, and
  the endpoint you already hold for them. You cannot see their endpoint
  freshness beyond what they've shared, their other Contacts, or their
  metadata about you.
- The per-contact page must not imply anything richer: it renders only the
  above. (Wire-level consequence: this page makes zero network requests; it
  is a pure projection of local state, except [Redial].)

## Mechanics (grounded in the code)

Model + API additions in `contacts.rs`, mirroring the existing shapes:

1. **Navigation.** `open_contact: Signal<Option<String>>` (Keyhive id hex) in
   `App`, driving a `when` inside the Contacts tab — the `open_doc` pattern.
2. **Known endpoints on `Contact`.** `Contact` gains its known connection
   card's endpoints. Sources today: the pasted card (`add_contact_input`)
   and, on the invited side (no card ever pasted there), whatever the live
   Iroh connection exposes at accept time — mechanism to be confirmed during
   implementation; if no API surfaces, the invited side simply shows no
   endpoint line until item 7 (gossip) delivers one. Stored so [Redial] can
   rebuild a `ConnectionCard` and reuse `connect_from_card` unchanged.
   Ruled 2026-11-28: if the accept path cannot surface an endpoint cheaply,
   waive — no protocol work in item 3 (the invited side gets endpoints when
   item 7 lands).
3. **`Contacts::unregister(id)`** — removes the row. Companion UI steps under
   the confirm dialog: unpin the petname path found for their anchor, drop
   the metadata doc handle (Memory stores make this free), and close the live
   session where the sync side exposes it.
4. **Revocation on remove** — ruled yes 2026-11-28: enumerate the app's
   docs, `access_for_doc` each, `revoke_member` where the removed Contact
   appears, and surface a visible per-revocation failure (no silent skip).
5. **Peer-card [Copy]** — the page copies the stored connection card text
   (the card this Contact gave you) for onward introduction; pairing remains
   gated by each peer's invite prompt (ruled 2026-11-28).
6. **Metadata editor.** `DocView<ContactMetadata>` over `contact.doc`
   ({phone, email, notes}, all `String`, `Default`-able) — the `DocView`
   hydrate/reconcile machinery already does live multi-view sync; field
   binding mirrors `typed_editor_view`. The view lives per open page
   (recreated on open; `DocView::new(handle)` rehydrates from the doc).
   Ruled 2026-11-28: this content must end up encrypted at rest — deferred
   to the persistent-store work; until then the in-memory write path
   (`DocHandle`) is used as-is, and nothing about this data touches disk or
   the wire.
7. **Petname actions** — `NameStoreBinding::pin`/`unpin` (both exist), with
   the reverse lookup over `entries()` to resolve the path currently pinned
   to the contact's anchor. One petname per Contact (ruled 2026-11-28):
   assigning a new petname unpins the previous path.
8. **Hover popups** — landed on the address-book rows: each name is a
   `hover_card()` trigger whose popup shows identity (truncated full key)
   and live connection status. The per-row shared-documents count is
   **omitted** for now — it is probe-derived, and the probe today is
   page-scoped; per-row counts ride the documents list rework (items 4/5).
   The pinned `nsh-base 0.5.1` construction pattern was probed headlessly
   first (`tests/hover_card_probe.rs`; desktop platform + manual clock —
   the same harness shape the component's own tests use).
9. **Shared-documents section** — a `Signal<Vec<(String, String)>>`
   (anchor, access label) hydrated in an `effect` + `spawn_detached` probe
   over `doc_anchors` × `access_for_doc` whenever the page opens, cleared
   when it closes, and only written while the same Contact is still open
   (prototype scale: O(docs × contacts) is fine; the mixed list in item 4
   replaces the doc-list side of this).

## Open questions (ruled 2026-11-28)

**Ruled by Nick on 2026-11-28** (quotes in `DECISIONS` 2026-11-28):

1. Remove Contact semantics → **"Yes, support remove contact"** — with
   revocation of their grants on your documents (ride the recommendation;
   revocation stops future sync, their already-synced local content
   persists), plus session close and petname unpin.
2. Sharing a peer's card onward → **"Yes, support sharing a contact to a
   third party, as long as the invite prompt still gates pairing peers."**
3. Removing side effects → **ruled in together with 1.**
4. Metadata schema v1 → **"phone/email/notes is fine"**, and (riding the
   same ruling) the metadata must be **local and protected, i.e. encrypted
   at rest** — deferred 2026-11-28 to the persistent-store work; in-memory
   as-is meanwhile.
5. Petname replace-on-assign → **"Petname-per-contact is fine.**"
6. Redial endpoint source on the invited side → **"As recommended"** —
   waive if not cheaply available; no protocol work in item 3.

## Implementation (2026-11-28)

- **Model** (`contacts.rs`, `keyhive.rs`): `Contact.card` (the retained
  connection card; `None` for incoming invites), `Contacts::{get, set_card,
  unregister}` + `petname_path_for`, `ContactMetadata` (phone/email/notes)
  over the existing `DocView`, `KeyhiveHandle::revoke_member_everywhere`
  (surface-every-failure revoke-all) + `power_label`.
- **UI** (`ui/mod.rs`, `lib.rs`): pressable address-book rows;
  `contact_full_page` — identity + full-key copy + their-card copy
  (invite-prompt-gated pairing, ruled), connection/endpoint/[Redial]
  reading the stored card through the address book, notes editor bound
  live via `DocView<ContactMetadata>`, petname set/replace/remove, shared
  documents, remove with confirm → revoke-all → unregister → unpin
  (failures surfaced; revoking continues to removal so the row never
  hides a half-removed peer); shared-docs probe `effect` in `App`;
  hover popups on address-book names.
- The invited side registers with no card, per the waived ruling: no
  endpoint/[Redial] line there until item 7.
- **Verification state (EXECUTED):** `cargo check -p galvanized-nsh` clean;
  `cargo test -p galvanized-nsh` — 21 lib + 4 probe tests green (networked
  dial test `--ignored` as before); `cargo test --workspace` green except
  the pre-existing `plugin-contacts` doctest; `cargo fmt --all` ran;
  `cargo clippy -p galvanized-nsh` clean of new findings.
- **Pending:** Nick's two-peer hand verification (enter the page, edit
  notes live from both sides, pin/rename/remove a petname, copy their
  card, redial, remove with revocation).

## Verification

- Unit: `unregister` (row gone, petname unpinned), `ContactMetadata` round-trip
  through `DocView` (update → rehydrate), endpoint capture on dial.
- Headless probe for `HoverCard` before UI build (see Mechanics 7).
- `cargo check/test -p galvanized-nsh`, then `cargo test --workspace` (the
  pre-existing `plugin-contacts` doctest failure remains out of scope).
- Nick's two-peer pairing: enter the page while connected/disconnected, edit
  metadata live from both sides of one keyhive, pin/rename/remove petname,
  remove Contact (with revocation) and verify the peer's future sync stops
  via the networked test after removal.

## Out of scope

- Encrypted gossip discovery (item 7) — Redial uses stored endpoints until it
  lands.
- The documents mixed list + permissions page (items 4/5) — the
  shared-documents section here is read-only and derived from the app's
  current doc list.
- A self profile / display name published to peers — a protocol question
  adjacent to "chat onto profiles" (OPEN_QUESTIONS), not a UI item.
- Persistence (Memory stores; deferral confirmed 2026-11-24), and the
  metadata's at-rest encryption (deferred 2026-11-28 to the persistent
  store).
