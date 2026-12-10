# 001 — Contacts, Connections & Documents: domain model and user flows

**Status:** REFINED (all 5 decisions ruled by Nick, 2026-11-23)

> **Amendments (2026-11-24, Nick):** there is no separate contact card.
> The connection card is the only card — it embeds the Keyhive identity
> (`IndividualId` public key) plus the Iroh endpoint, and the Keyhive ID is
> the durable identity used to refer to another user. Prompt-to-add happens
> only when the card claims a Keyhive identity we have never seen; known
> identities connect directly. Each Contact also gets a local Automerge
> document for metadata (phone, email, notes) with an anchor by default and
> an optional petname like `~/contacts/alice`. Persistence deferral
> confirmed. Rulings recorded in `DECISIONS.md` 2026-11-24; they supersede
> the contact-card text below.
>
> **Introduction flow amendment (2026-11-24, Nick):** only one peer needs
> to send a connection card and only one to receive it. The pasting side
> prompts to add immediately; the dialed side is automatically prompted
> about an incoming Contact invite; both peers accept; then they are each
> added to the other's address book, connected, and show each other
> online.

## Problem

The NSH prototype has all functionality jumbled on one scrollable
page. We need to separate the UI into user-facing flows that
match how a person thinks about the app.

This ticket scopes the domain model and the two primary user
flows. Implementation tickets follow.

## Domain model

### Contact

A **Contact** is a remote Keyhive identity — a remote user you
know the identity of. Registered by receiving their contact card.

- **Identity:** a Keyhive `IndividualId` (32-byte ed25519
  verifying key). Who they *are*, not where they are.
- **Contact card:** the signed prekey operation you received.
- **Known endpoint:** the Iroh `EndpointId`, discovered via
  iroh-gossip (opt-in, off by default; see decision 1).
  Updated automatically as peers come and go.
- **Connection status:** whether you're currently connected.
  A Contact without a live Connection is still a Contact.
- **Documents shared:** derived from Keyhive access grants.

A Contact persists across restarts. Sensitive ("who you know").

### Connection

A **Connection** is an established Iroh link to a remote
endpoint. Ephemeral — comes and goes.

- **Endpoint address:** the Iroh `EndpointAddr`.
- **Peer ID:** the subduction `PeerId` (= Keyhive `IndividualId`).
- **Status:** `connected` / `disconnected` / `connecting`.
- **Associated Contact:** which Contact this reaches.

### Document

A **Document** is an Automerge document with a Keyhive ACL.

- **Owner:** the Contact (Keyhive) that created it (`Admin`).
- **Anchor:** `automerge:<bs58check>` — always shown, self-certifying.
- **Petname:** local, private, optional, editable.
- **Permissions:** which Contacts have access at what power level.
- **Content:** the Automerge doc.

**Strong ownership:** No peer may delete content they have
synced. Revocation stops future sync, but local content
already synced is never deleted except by the holding
user. All documents live in one mixed list — "my
documents" and "shared with me" are not separated.

## Decisions (Nick, 2026-11-23)

### 1. Connection discovery: iroh-gossip (opt-in, off by default, encrypted)

Adding a Contact to your address book means the two Contacts
*can* gossip over iroh-gossip and share their current
`EndpointId` — but this is **toggleable and off by default**
so Contacts don't leak their Iroh endpoints on the
network. A user may explicitly opt in to gossip
discovery to locate previously-aired Contacts over
the internet. **Gossip messages are encrypted with the
destination Contact's public key** so the network cannot see
who is looking for whom (see "Encrypted gossip
discovery" below).

Connection cards are for
**introduction** — they embed a contact card so a peer
who doesn't know you can add you as a Contact and connect in
one step.

**Connection card behavior when pasted:**
- If the receiver does **not** have the embedded Contact in
  their address book: a **prompt appears before dialing** —
  "Add this Contact? [Yes / No]". Yes → add the Contact
  and dial. No → reject.
- If the receiver **already has** the embedded Contact:
  **immediately dial** the remote peer and attempt
  connection.

### 2. Navigation: tab bar, elaborated

Three tabs: **Contacts**, **Documents**, **Settings**.

#### Contacts tab

```
┌───────────────────────────────────┐
│  Contacts                        │
│                                  │
│  ┌─ Your identity ─────────────┐  │
│  │ alice  3RFyJz…  [Copy Card]│  │
│  └──────────────────────────────┘  │
│                                  │
│  Address Book                    │
│  ┌────────────────────────────┐  │
│  │ ● bob    Connected         │  │
│  │ ● carol  Disconnected       │  │
│  │ ● dave   Connecting…      │  │
│  └────────────────────────────┘  │
│                                  │
│  [Add Contact…]                   │
└──────────────────────────────────┘
```

- **Header:** your identity (name/petname + truncated key) +
  "Copy Card" button.
- **Address book:** list of Contacts with connection status
  indicator (green/yellow/grey dot).
- **Add Contact:** paste a contact card →
  Contact appears. If gossip discovery is opted in,
  iroh-gossip begins discovering their endpoint.
- **Click a Contact** → opens the Contact's full page
  (see below).

#### Contact full page (address book entry)

```
┌───────────────────────────────────┐
│  ← Back    bob                   │
│                                  │
│  Identity    3RFyJzQr…           │
│  Contact card [Copy]             │
│                                  │
│  Connection                      │
│  ● Connected                    │
│  Endpoint: iroh://…             │
│  [Redial]                        │
│                                  │
│  Shared documents                 │
│  • notes         (Edit)          │
│  • team-log      (Read)          │
│                                  │
│  [Remove Contact]                 │
└──────────────────────────────────┘
```

- Full page for each Contact.
- Identity, contact card (copyable).
- Connection status + endpoint (if known).
- Documents shared with this Contact (with your
  access level).
- Remove Contact (stops gossip, removes from address book).

**Hover popups:** Contact names shown elsewhere (in
the Documents list, in permissions) are hoverable → small
popup showing quick details (identity, connection
status, shared documents count).

#### Documents tab

```
┌───────────────────────────────────┐
│  Documents                       │
│                                  │
│  [New Document]                  │
│                                  │
│  All documents                    │
│  ┌────────────────────────────┐  │
│  │ 📄 notes                  │  │
│  │   anchor: 3RFyJz…       │  │
│  │   owner: you (Admin)     │  │
│  │   last edited 2 min ago    │  │
│  ├──────────────────────────┤  │
│  │ 📄 team-log             │  │
│  │   petname: team-log        │  │
│  │   owner: bob (Read)       │  │
│  │   last edited 5 min ago    │  │
│  └────────────────────────────┘  │
│                                  │
└──────────────────────────────────┘
```

- **Mixed list:** all documents in one list (no "my" vs
  "shared" separation). Each shows:
  - Petname (if assigned) or anchor.
  - Owner badge (you or a Contact name, hoverable
    for popup).
  - Your access level (Admin/Edit/Read/Relay) if not
    the owner.
  - Last edited timestamp (live).
- **New Document** → creates doc, appears with anchor
  as name.
- **Click a document** → opens in the typed editor.

#### Document editor + permissions

```
┌───────────────────────────────────┐
│  ← Back    notes               │
│                                  │
│  Title: [________________]        │
│                                  │
│  Body:                          │
│  [________________________]     │
│  [________________________]     │
│                                  │
│  ── Permissions ──               │
│  [Manage Permissions]           │
│  • you         Admin            │
│  • bob         Edit             │
│  • carol       Read             │
└──────────────────────────────────┘
```

- Title + body fields (typed binding).
- "Manage Permissions" → opens a dedicated
  permissions page/modal for this document.

#### Permissions page/modal

```
┌───────────────────────────────────┐
│  ← Back    notes / permissions    │
│                                  │
│  Members                         │
│  ┌────────────────────────────┐  │
│  │ you          Admin   [▼]    │  │
│  │ bob          Edit     [▼]    │  │
│  │ carol        Read     [▼]    │  │
│  └────────────────────────────┘  │
│                                  │
│  [Add member…]                    │
│                                  │
│  • bob          Edit     [Revoke] │  │
│  • carol        Read     [Revoke] │  │
└──────────────────────────────────┘
```

- Dedicated page/modal scoped to one document.
- List of members (Contacts with access) + power level.
- Power level dropdown per member (Admin/Edit/Read/Relay).
- Add member: select a Contact + power level.
- Revoke per member.
- **Strong ownership note:** revoking a member
  stops their future sync but does NOT delete
  content they already have locally.

### 3. Document grouping: mixed list

All documents in one list. No "my documents" vs "shared
with me" separation. Each document shows owner
badge + access level. Strong ownership: no peer
may delete content they've synced. Revocation =
stop receiving sync, local content persists.

### 4. Permissions UI: dedicated page/modal

Not inline in the editor. The editor has
a "Manage Permissions" button that opens a
dedicated page or modal scoped to that one
document. Shows members, power levels,
add/revoke.

### 5. Contact detail: full page + hover popups

Each Contact has a full page in the address
book (identity, contact card, connection
status, shared documents). Contact names
shown elsewhere (Documents list,
permissions) are hoverable → small popup
with quick details (identity, connection
status, shared documents count).

## First-time experience

```
1. Open app → onboarding: "Create Keyhive"
2. Land on Contacts tab
   → Header: your identity + "Copy Card"
   → Empty address book
3. Share your contact card (out-of-band)
4. Receive peer's contact card → paste → Contact appears
   → if gossip discovery is opted in, iroh-gossip discovers their endpoint
   → Connection establishes automatically
5. Switch to Documents tab → "New Document"
   → appears in list with anchor as name
6. Open document → type a title → assign petname
7. "Manage Permissions" → add the Contact (Read/Edit/Admin)
8. Peer's app: receives the doc via sync
   → appears in their mixed document list
   → shows owner: you, access: Read
```

## Connection card flow (elaborated)

When a user pastes a connection card:

```
Parse card → extract embedded contact card
  → Is this Contact already in address book?
    YES → immediately dial the endpoint
         → subduction handshake → connected
         → store endpoint address with the Contact
    NO  → show prompt: "Add Contact [name]?"
         → YES → receive_contact_card() → Contact added
              → dial endpoint → connected
         → NO  → reject, do nothing
```

Connection cards are for **introduction** — they carry a
contact card so a peer who doesn't know you yet can
add you as a Contact and connect in one step. For
peers who already have you as a Contact, iroh-gossip
(if opted in) handles endpoint discovery; no connection
card needed.

## Encrypted gossip discovery

Gossip messages are **encrypted with the destination Contact's
public key** so the network cannot see who is looking for
whom. This protects the user's social graph even
when gossip discovery is opted in.

### Requirements

1. **X25519 key agreement** — derive a shared secret
   from (my ed25519 private key, their ed25519 public key).
   The same Keyhive identity key used for signing is used for
   encryption (ed25519 → X25519 conversion, no separate keypair).
2. **ChaCha20-Poly1305 AEAD** — encrypt the
   payload + auth tag. Provides confidentiality (only the
   recipient can decrypt) and authenticity (the tag proves it
   wasn't tampered). Already in the stack via `keyhive_crypto`.
3. **Payload:** `{ sender_endpoint_id, sender_contact_card,
   timestamp }` — the destination needs the sender's endpoint to
dial back and their contact card to verify identity.
4. **Associated data:** a message type byte
   (e.g. `[0x01]` = "discovery query"), authenticated but not encrypted.
5. **iroh-gossip** carries the ciphertext bytes as an
   arbitrary payload. It doesn't know or care that it's encrypted.
6. **Try-all-decrypt:** the receiver tries decrypting each
   gossip message with every known Contact's public key. O(N) in
   address book size — one X25519 + one AEAD attempt per contact
   per message. Cheap (~100µs per X25519 on a phone).
   No recipient tags (which would be linkable). For larger
   address books, a tag can be added later as an optimization.
7. **Response:** the destination encrypts
   `{ my_endpoint_id }` to the sender's public key (which they
   know from the embedded contact card) and broadcasts via iroh-gossip.

### Flow

```
1. You want to find Alice's endpoint
   You have: your ed25519 private key + Alice's ed25519
   public key (from her contact card)

2. Derive shared secret:
   your_x = ed25519_to_x25519(your_private)
   alice_x = ed25519_to_x25519(alice_public)
   shared = X25519(your_x, alice_x)
   → 32-byte secret (only you and Alice can compute this)

3. Encrypt the discovery query:
   plaintext = { your_endpoint_id, your_contact_card, timestamp }
   ciphertext, tag = ChaCha20Poly1305(key=shared, plaintext, ad=[0x01])

4. Broadcast via iroh-gossip:
   payload = [0x01] || ciphertext || tag
   (iroh-gossip carries arbitrary bytes; doesn't know it's encrypted)

5. The network sees:
   - Relays: route bytes, can't read (just ciphertext)
   - Other peers: see ciphertext, can't decrypt (no shared secret)
   - ISP / observer: sees encrypted traffic, can't identify participants

6. Alice receives the gossip message:
   - She doesn't know it's for her (it's just ciphertext)
   - For each known contact's public key:
     X25519(my_private, their_public) → try AEAD_decrypt
   - With YOUR key: shared secret matches → decryption succeeds
     → she reads your endpoint + contact card
   - With other keys: auth tag fails → discard silently

7. Alice responds:
   plaintext = { alice_endpoint_id }
   ciphertext, tag = ChaCha20Poly1305(
     key = X25519(alice_private, your_public),
     plaintext, ad=[0x02]  // "discovery response")n   → broadcast via iroh-gossip

8. You receive → try decrypt with known keys
   → succeed with Alice's key → learn her endpoint
   → dial → subduction handshake → connected
```

### Privacy properties

| Without encryption | With encryption |
|---|---|
| Gossip network sees "X is looking for Y" | Gossip network sees only ciphertext |
| Relays know your social graph | Relays route without knowing participants |
| ISP learns who knows whom | Only the destination can identify the querent |

Even with gossip opted in, the user's social graph stays
private. The only information revealed is "two encrypted
peers are communicating" — not who they are.

## Verification

- A first-time user can: create a keyhive, share
  their contact card, receive a peer's card (prompted
  if not in address book), connect via iroh-gossip,
  create a document, assign a petname, grant access,
  and see the document sync to the peer — all
  through the two tabs.
- A returning user can: see their address book
  with connection statuses (iroh-gossip), open a
  Contact's full page, see the mixed document list,
  open and edit a document, and manage
  permissions in the dedicated modal.
- Hovering a Contact name anywhere shows a
  quick popup of their details.

## Records

- Contact = identity (not endpoint), Connection =
  ephemeral link, Document = ACL'd Automerge doc.
- Contact → Connection: iroh-gossip discovers
  endpoints (opt-in, encrypted); connection cards are
  for introduction
  (add Contact + connect in one step, with a
  prompt if the Contact is new).
- Encrypted gossip discovery: X25519 +
  ChaCha20-Poly1305 AEAD. Gossip
  messages encrypted to the destination's public
  key; network sees only ciphertext. Try-all-decrypt
  by the receiver.
- Mixed document list: strong ownership, no
  remote deletion, revocation = stop sync not
  delete content.
- Permissions: dedicated page/modal per
  document, not inline in the editor.
- Contact detail: full page in address
  book, hover popups elsewhere.
