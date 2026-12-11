# 006 — Document share side-channel protocol (invite + acceptance)

**Status:** DRAFT — privacy/security-shaped; implementation awaits Nick's
review of the protocol shape
**Depends on:** 003/003 (the contacts/0 side-channel pattern + invite gate —
landed), 003/005 (the Share action that fires invites)
**Blocks:** 007 (the inbox the invite lands in)

## Why

Nick (2026-12-11): sharing a document must **not** require copy/pasting a
ticket. We already proved the pattern with the contact-connect flow — a
side-channel protocol (`galvanized/contacts/0`) composed onto the one
shared Iroh endpoint — and sharing needs the equivalent: **a protocol that
performs, between paired peers, the exchange of a document anchor**, plus
an explicit accept step at the recipient.

Why not rely on ambient grant propagation alone: after `add_member`, the
grant reaches a connected peer through the SUK keyhive-event sync (002/005)
and their later fetches authorize against it — but if the peer is offline
at save time, they silently discover the doc at some future connect, with
no notification, no consent moment, and no acknowledgement to the sharer.
This ticket makes the share an explicit, accepted event.

**Privacy/security posture, up front — waits for Nick before
implementation.** A share invite discloses a document's existence and its
anchor across the network; the channel must authenticate the sharer
(recipients refuse forged invites), stay point-to-point (nothing rides a
broadcast), and the acceptance gate must be a real consent decision, in
the same spirit as the contacts `InviteRequest` gate.

## Current state (anchors — re-derive before leaning on)

Re-derived 2026-12-11 against the default worktree.

- The side-channel pattern to copy:
  `crates/galvanized-nsh/src/contacts.rs:38`
  (`ALPN = b"galvanized/contacts/0"`), `66` `CardResponder::accept`,
  `149-150` the outbound `exchange` dial; composition via
  `sync.rs:815` `set_alpns(vec![subduction ALPN, contacts ALPN])` and
  the ALPN-routed accept loop `handle_incoming` (`sync.rs:1432`).
- The consent-gate pattern: `InviteRequest` (`sync.rs:469`), sent from
  the subduction handshaker (`sync.rs:589`), drained in
  `spawn_session_boot`/`App` (`lib.rs:752`, `784+`) into an alert
  dialog; acceptance registers the contact (003/003 item A, landed).
- Outbound dial bookkeeping every new send path should funnel through:
  `spawn_dial_and_bookkeep` (`ui/mod.rs:2178+`) over `SyncHandle::dial`
  (`sync.rs:916`).
- Fetch-by-anchor exists on the Documents tab — "Paste a doc anchor to
  fetch (automerge:...)" → `fetch_document_with_retry`
  (`ui/mod.rs:1808-1854`). An accepted invite would drive the same
  hold/fetch materialization deliberately, instead of a user pasting an
  anchor.
- The share surface that fires invites: 003/005's Share view save.

## Proposal

A third ALPN rides the same endpoint — name picked at implementation
(e.g. `b"galvanized/shares/0"`, mirroring `galvanized/contacts/0`);
responder peer of `CardResponder`, routed by `handle_incoming`.

1. **Invite frame** (sender → recipient):
   `{ version, sharer_identity_hex, doc_anchor (automerge:<bs58check>),
   access_granted, suggested_petname (optional), timestamp/id }`. The
   sender signs the frame with their vault-payload signing key (it
   already flows into `SyncHandle::create`); the recipient verifies
   against the directory record for that identity and **an invite from
   an unknown identity is refused without registering anything**. This
   try-the-directory verification is the same cheap shape the ruled
   gossip design performs (003/004).
2. **Sending.** On Share save (003/005), for each granted contact dial
   their stored ticket through `spawn_dial_and_bookkeep` and send the
   frame. Unreachable recipient → the grant stands (it propagates
   passively at their next connect) and the UI shows the invite as
   pending; the invite retries at the next sweep (rides 003/009 or the
   next Share save).
3. **Receiving.** The responder verifies + matches a known contact,
   then hands the invite up the same drain/alert path as
   `InviteRequest` (`lib.rs:752/784`) — with 007, the canonical landing
   becomes the inbox instead of a bare, transient alert.
4. **Accept / decline.** On accept: drive the existing fetch-by-anchor
   materialization for that doc (`ui/mod.rs:1808-1843`) and mark it
   shared-in; the access the recipient's hive already knows (grant
   event arrived) or is about to learn is displayed from
   `access_for_doc`. If no grant event has arrived yet (sharer saved
   while offline), the doc shows as **pending** until it does. On
   decline: nothing registered, nothing fetched — the recipient never
   pulls content for a doc they declined (INFERRED from 002/005
   "fetches authorize": content arrives only via the recipient's own
   fetch).
5. **Receipt (optional slice).** Acceptor's accept/decline may ride the
   same protocol back so the Share view can show
   `sent / accepted / declined` per row.

## Design questions for Nick

1. **Channel trust** — frame-signing by the sharer key with
   directory-based recipient verification (this proposal), or ride the
   contacts/0 session so the established card exchange is the auth
   layer? The former keeps the protocol independent; the latter
   minimizes new wire surface.
2. **Grant-before-anchor timing** — an accepted invite for a grant not
   yet arrived binds a doc the recipient cannot yet fetch (pending
   state, proposal) vs. sending the invite only after `add_member`
   round-trips on a live connection. Which?
3. **Petname suggestion** — carry the sharer-suggested petname in the
   frame for a one-tap "pin as <petname>" on accept (composes 008)?
4. **Receipt channel** — in the first slice or deferred?

## Verification

- `cargo fmt / clippy / test -p galvanized-nsh`; frame unit tests:
  round-trip, forged-signature rejection, unknown-identity rejection,
  timestamp staleness.
- Headless e2e in the `dial_flow_two_peer_gate_admits` shape: A invites
  paired B → B accepts → B's list gains the doc and content
  materializes; decline → nothing registered/no fetch; forged
  third-party invite → refused. Compile note: jj workspaces under
  `worktrees/` cannot load the cargo workspace (003/004's finding) —
  first compile in a build-capable workspace.
- Runtime: two-peer GUI smoke; offline-then-online invite delivery (B
  boots, invite in inbox, accept, doc appears); light/dark screenshots.
