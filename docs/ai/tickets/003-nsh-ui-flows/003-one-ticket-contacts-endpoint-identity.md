# 003 — One ticket: combined contact/connection flow + a first-class address book + endpoint identity (re-port of the `yto` arc onto the current tree)

**Status:** IN_PROGRESS — A LANDED 2026-12-03; item C LANDED 2026-12-05; item B's first
slice LANDED 2026-12-05 (schema v4, status bridge, pressable rows, page
stub, tracked reads); **item B's page body LANDED 2026-12-05**: the full
per-contact page — their-ticket [Copy] + [Redial] (unified dial bookkeeping
with the boot redial), petname set/replace/remove (record field), private
metadata editor (phone/email/notes write-through), shared-documents probe
(read-only, effect-guarded), and Remove Contact (confirm → revoke-all →
remove → snapshot → close; failures surfaced, removal continues — the 002
rule). **The D3 three-tab split LANDED 2026-12-10** (commit
`444f6655` — Contacts / Documents / Settings tabs live in
`dashboard_view` on the `active_tab` signal; the address book +
per-contact page + connections re-homed under the Contacts tab).
Remaining: hover popups and Nick's GUI verification of the whole
contacts surface.

## What `yto` proved (the idea to replicate)

1. **One ticket, not two cards** (`ywur`): the connection card is the
   ONLY card — it embeds the peer's Keyhive ID (`IndividualId`) + Iroh
   endpoints. Prekey material travels live over the contacts protocol
   instead of riding the card bytes.
2. **Single copy/paste** (`unyw`): only one peer sends, only one pastes.
3. **Consent, not ceremony** (`xvrl`): the subduction handshake already
   proves the dialer controls the Keyhive ID it claims. The answering
   side keeps the session UP immediately (permissive connect, per the
   2026-11-10 meta-ruling — holding the transport for a human prompt
   lets QUIC idle out) and fires an `InviteRequest{peer_id, reply}`
   oneshot to the UI; decline → the connection is closed, nothing
   registers. The dialog can appear mid-session because document access
   stays gated by the Keyhive policy throughout.
   - Pasting side: unknown Keyhive ID → "Add this Contact?" alert
     (`alert_dialog()` from nsh-base, available in the pinned 0.5.1)
     BEFORE dialing; known ID → dial immediately and refresh the stored
     endpoint line.
   - Answering side: the invite prompt decides address-book
     registration; both parties consent once, then connect is
     autonomous.
4. **Card exchange protocol** (`suwl`): `galvanized/contacts/0` ALPN,
   a bi-stream with length-prefixed frames: dialer sends its keyhive
   contact card, the responder registers it, replies with its own. After
   this both hives know each other's prekey material — what
   `add_member` grants need. Failures log, non-fatal (exchange can
   succeed on a later dial).
5. **First-class contacts UI**: three tabs (Contacts / Documents /
   Settings), address-book rows with live status
   (`ConnState::Connecting/Connected/Disconnected` via one unified
   status bridge), a per-contact full page (identity, their card [Copy],
   connection line + [Redial], petname, local private metadata:
   phone/email/notes), and a two-peer dial test.

## What this tree already has that `yto` lacked (the reconciliation)

- **Durable identity**: the vault (Argon2id + AES-GCM-SIV payload with
  the signing key + archive) and the synced **namestore + directory**
  documents (Q5-a, ticket 008 item 6). `yto`'s contacts were
  **session-only** ("Persistence deferral confirmed") and per-Contact
  **local metadata Automerge docs** (ruling 2026-11-24/25) never
  published.
- **Immediate boot** (`materialize_local` on the `StorageChecked`
  marker; relay `online()` off the boot path) — `yto`'s UI waits were
  the pre-008 shape.
- The current `ConnectionCard { endpoints, contact_card_hex }` already
  embeds contact-card bytes (pre-key material IN the ticket string);
  `yto`'s shape embeds only `keyhive_id` + endpoints and exchanges card
  bytes live. Two different shapes exist; only one should ship (see D2).
- The current tree ALREADY generates a fresh Iroh endpoint secret every
  launch (no `Endpoint::builder().secret_key()`), so the "endpoint ID"
  is a different phone number after every restart — stored
  connection cards in the directory doc are stale right now, and the
  warm re-dial added yesterday cannot succeed across a restart until
  the secret persists (or contacts trade cards again).

## The ported design (as scoped)

### Implementation status

- **A — TICKET + CONSENT: LANDED (2026-12-03).**
  `ConnectionCard { keyhive_id, endpoints }` (base32, the ONLY card —
  the old bytes-embedded shape retired); `ConnectionCard::from_str`
  decode; `connect_from_card` (verified dial → `galvanized/contacts/0`
  exchange, failures logged non-fatal); the protocol module
  (`contacts.rs`: `CardResponder` + `exchange` + frame helpers) composed
  onto ONE endpoint via two `set_alpns` entries and ALPN-routing
  `handle_incoming`; the invitation gate in the subduction accept
  session-up-then-decide (`InviteRequest` oneshot; decline closes):
  paste side — known contact auto-connects + the fresh ticket re-aims
  the redial (record upsert), first sighting asks
  ("Add this Contact?") then registers into the directory doc and
  connects; answering side — invite alert registers on accept, decline
  closes nothing-registered. The unified paste lives in Connections
  ("Paste a ticket..."); Add Contact shows the address-book roster;
  the manual contact-card generator is gone (cards travel live, so its
  prekey-snapshot hook moved onto successful exchanges: paste-connect
  and warm re-dial call `spawn_vault_snapshot`). Directory record schema
  v3: `ticket` replaces `contactCard`/`connectionCard` (field rename;
  the doc content re-mints on existing vaults' next boot — prototype
  rows only). Verified: full crate suite green (34; the Q5-a restart
  test extended with a ticket parse-back assertion) + the ported
  two-peer dial-test `dial_flow_two_peer_gate_admits` —
  ticket → verified handshake → card exchange → **bilateral Admin
  grants after the exchange** → invite gate admission → stable
  sessions. **Runtime hand verification (two peers, GUI) still to be
  done by Nick — note the ANSWERING side's record holds no ticket (that
  side never receives one; re-dial from that side waits for item C or a
  symmetric ticket exchange).**

**A. Ticket + consent (port `ywur`+`unyw`+`xvrl`+`suwl`).** One ticket:
`keyhive_id` + endpoints. Paste flow: known → immediate dial + endpoint
refresh; unknown → consent alert → register + dial. Answering flow:
session-up handshake → `InviteRequest` oneshot → alert → Yes: register
(including the contacts/0 card exchange so grants work) / No: connection
closed. The `galvanized/contacts/0` protocol composes onto the existing
single Iroh endpoint (a second `ProtocolHandler` alongside the
subduction handler; the endpoint already serves one ALPN today —
`set_alpns` becomes a two-entry list).

**B. First-class address book (port the Contacts UI of 001/002).**

**First slice LANDED (2026-12-05, D1-a/D3 ruled — DECISIONS 2026-12-05):**
directory schema v4 (`petname`/`phone`/`email`/`notes` fields; read is
field-tolerant so v3 docs adopt unchanged); per-contact connection state
from the existing connect/disconnect channels (two states; dial-in-flight
arrives later); `add_contact_view` → `address_book_view` — pressable rows
(status dot + petname → display name → short key + state label, the `open_doc`
navigation pattern) with `open_contact: Signal<Option<String>>` and a
drill-in page stub (Back, identity full-key copy, live state, ticket
presence) that replaces the roster while open, as 002 rules. The full page
body (notes editor, petname actions, redial, remove, shared-documents
section) is the next slice.

**Page body LANDED (2026-12-05, same day):** the ruled per-contact page in
full — identity + full-key [Copy]; their-ticket [Copy] + [Redial]
(`spawn_dial_and_bookkeep`: ONE bookkeeping source for the paste flow, the
boot redial, and the page — re-aims stored tickets, tracks reachability,
re-seals the vault after exchanges); petname [Set]/[Remove] on the record
field (Set replaces, Remove writes empty — display falls back); private
metadata editor (phone/email/notes — `write_through_input`: every change
writes the directory doc immediately, upsert keeps the rest; inputs seeded
from the record snapshot and read untracked so typing never rebuilds the
page under itself); shared-documents probe (read-only, 002 mechanics 9:
effect + `access_for_doc` over the doc list, writes guarded to the still-
open contact, cleared on close); Remove Contact (confirm dialog →
`revoke_member_everywhere` — NEW on `KeyhiveHandle` — failures surfaced,
removal continues; `DirectoryBinding::remove_contact` (idempotent doc-op);
record, petname and metadata go together; vault snapshot re-sealed; page
closes). The page reads the record snapshot untracked (KNOWN_TRAPS:
tracked record reads would rebuild the metadata inputs under every
keystroke); live pieces (connection state, shared docs) are reactive
closures. Petname/namestore reads (`petnames_view`, doc-list petname
decoration) got the signal-copy-out-of-Stored fix — pins now update the
rows live.
Rows (status dot + display name / petname / short key + state), press →
per-contact page: identity (full key + Copy), their card [Copy],
connection line (endpoint address as just another field, like a phone
number) + [Redial], petname assignment (`~/contacts/...` in the synced
namestore), and metadata fields (phone/email/notes). The endpoint field
supports multiple stored addresses (relay + direct lines; a rotated
endpoint = a new value).

**C. Endpoint identity — persist, rotate, notify: LANDED (2026-12-05,
D4/D5 ruled, see the decisions table; Nick's "phone number" model in
DECISIONS 2026-12-05).**
- **Default stable**: persist the Iroh `SecretKey` (32 bytes; the
  `EndpointId` is its public key) in the vault payload (encrypted at
  rest, rides the existing snapshot/reseal path, exactly like the
  special-doc anchors). Boot binds with it → the same "phone number"
  across sessions until rotated.
- **Rotate**: an explicit action (contact-page settings row / Settings
  tab) that mints a NEW secret as "pending"; it applies at the next
  launch (endpoints bind their key at `bind()`), after which the known
  contacts learn the new address through the first successful exchange
  and the notify pass (below). Rotation invalidates the old ID.
- **Notify contacts of a new address**: on boot after rotation, dial
  every address-book contact at their last-known endpoint and run the
  contacts/0 exchange with the new endpoint's card — "here's my new
  number" — best effort (offline contacts learn on the next live
  exchange or when ticket flow resumes). The automatic offline channel
  is ticket 001 decision 1's **iroh-gossip discovery** (ruled:
  opt-in, off by default, encrypted) — a separate later ticket if
  wanted (D5).

**Landed shape (2026-12-05):** the secret rides the vault payload as
`endpoint_secret` + a queued `endpoint_next` (serde-defaulted — legacy
rows deserialize); boot resolves it (mint-and-record on first boot,
promote-and-clear a queue, or bind the stored secret) and reseals
immediately so a quick exit can't re-mint the number. The dashboard's
Connections section shows the endpoint id and a **"Get a New Address"
button** that queues a rotation and reseals at once (D5's
explicit-only ruling). The contacts/0 exchange is now **symmetric**:
each side sends its keyhive card AND its current `ConnectionCard` line;
known contacts get their stored ticket re-aimed automatically, a first
sighting's line is stashed until the invite consent, and the answering
side of ANY introduction now holds a redialable ticket (supersedes the
"answering side never receives a ticket" note above). Redial failures
surface on the dashboard as "not reachable — they may have a new
address — exchange tickets again". Tests: `endpoint_id_is_stable_across_restart`,
`endpoint_rotation_applies_at_next_boot`, vault round-trip
`endpoint_secret_and_rotation_survive_reopen`, and the two-peer dial
test extends to assert the bi-directional line trade. GUI smoke by Nick
remains.

**D. Persistence carrier for the address book (D1 — decision).**
Candidates:
- (a) **Directory doc fields** (recommended): `ContactRecord` gains
  `display_name` (exists), card/ticket line, endpoint values, and the
  metadata fields. One owner-only E2EE doc, already synced across
  devices, already re-materialized at boot, already the Q5-a ruled home
  for "per-contact records (identity hex, connection card bytes for
  re-dial, display name/petname cross-reference)". Private-at-rest
  via the vault only if the archive is; content is E2EE in transit.
- (b) **`yto`'s per-Contact local Automerge docs** (the 2026-11-24
  ruling): a local doc per contact, never published, petname in the
  namestore. Maximal privacy at rest on THIS device, but not
  multi-device, and it re-introduces a per-contact doc registry that
  ticket 008's Q4/Q5 rulings declined ("no cutouts", the directory doc
  IS the registry).

**E. UI shape (D3 — decision).** Tabs (Contacts / Documents / Settings,
as ruled in 001 and built at `yto`) vs grafting the address book into
the current single-page dashboard. The tab split is the ruled direction
("supersedes the single-page dashboard") but is a bigger UI change on
top of today's dashboard code. **LANDED 2026-12-10** (commit
`444f6655`): the three-tab split, with the address book + contact page
+ connections re-homed under the Contacts tab; hover popups remain.

**F. Card string/binary shape (D2 — decision).** Adopt `yto`'s
`ConnectionCard { keyhive_id, endpoints }` and move prekey material to
the contacts/0 exchange (recommended — one card kind, smaller tickets),
which RETIRES the current tree's contact-card-bytes-in-card (and the
directory doc's `contact_card_hex` field folds into the exchange) — or
keep the current tree's bytes-embedded card (larger tickets, no extra
protocol needed for grants... except the ANSWERING side never receives
the dialer's bytes today, which is exactly the gap contacts/0 fills).

## Decisions for Nick

| # | Decision | Options |
|---|----------|---------|
| D1 | Address-book carrier | (a) directory doc fields ★recommended (newer 008 Q5-a ruling; multi-device ready) vs (b) per-Contact local docs (`yto` 2026-11-24 ruling, not multi-device) vs (c) both (metadata local-only, registry in directory) — RULED 2026-12-05: (a); petname = record field (no per-contact anchor to pin) |
| D2 | Ticket shape | `yto`-style `{keyhive_id, endpoints}` + contacts/0 card exchange ★recommended (one kind of ticket — matches the ask) vs current bytes-embedded card (keep `contact_card_hex` semantics) — RULED: landed as the former with A (2026-12-03) |
| D3 | Navigation | Three tabs (ruled in 001, built at `yto`) ★recommended vs graft into current single-page dashboard first — RULED 2026-12-05: three tabs; the bridge + rows land on the dashboard first and re-home under the tab split |
| D4 | Endpoint secret persistence home | vault payload field ★recommended (encrypted, rides reseal) vs plaintext file in the data dir (simpler, weaker) — RULED 2026-12-05: vault payload |
| D5 | Rotation + notify scope | (a) persist + explicit rotate + best-effort dial-notify ★recommended now / (b) also build iroh-gossip discovery now / (c) rotation later — RULED 2026-12-05: (a), rotation explicit-button-only (no auto-rotation), notify via the now-symmetric contacts/0 exchange |
| D6 | Port mechanics | fresh implementation on the current tree (reconciled, ★recommended — the trees diverged at `zyvw`) vs cherry-picking `yto` commits and resolving onto the current tree — in effect: A/C/B landed as fresh reconciled ports |

## Porting inventory (what actually moves)

- `galvanized/contacts/0` protocol (`contacts.rs` protocol half:
  `CardResponder`, `exchange`, frame helpers) + its composition into
  `SyncHandle` (`connect_from_card`, card-shape change, `set_alpns`
  two-entry, the `on_invite` gate in `SubductionHandler::accept`)
- `InviteRequest` gate + `ConnState`/status bridge (`on_connected`,
  `on_disconnected`, per-contact state map — unify with today's
  `connected_peers` signal)
- UI: tabs, address-book rows, add-contact ticket input with consent
  alert, per-contact full page (incl. metadata fields + Copy actions),
  invite alert
- The two-peer dial test (from `pkol`)
- D1/D2 reconciliation against the directory doc + namestore

## Out of scope (staying by prior rulings)

iroh-gossip discovery (ticket 001 decision 1 — separate ticket if D5(b)),
Contact removal flow beyond revoking grants + unpinning (at `yto`:
unregister exists), persistence of per-Contact docs as published docs
(never — notes stay private), multi-device endpoint sharing.
