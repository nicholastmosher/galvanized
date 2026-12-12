# 006 — Document share side-channel protocol (single request frame)

**Status:** REFINED — flow re-ruled in chat 2026-12-11 (ONE request frame
carrying the doc anchor, ticket-like; accept = B adds the anchor to its
local store to sync) and the two defaults nodded by Nick's "Good." the
same day (grant commits at request-save; no v1 back-channel — Ruling 6).
Security review carried by those chat rulings; ready to pick up.
**G1 ruled later the same day (Nick, "as you recommend"): the frame's
`doc_name` field is dropped — the frame carries the anchor only**
(003/008's petname re-rule removed the carried-name premise; the
recipient names their own held copy).
**Depends on:** 003/003 (the contacts/0 side-channel pattern + invite gate
— landed), 003/005 (the Share action that fires requests)
**Blocks:** 007 (the inbox the request lands in)

## Why

Nick (2026-12-11): sharing a document must **not** require copy/pasting a
ticket. The contact-connect flow already proved the pattern — a
side-channel protocol (`galvanized/contacts/0`) composed onto the one
shared Iroh endpoint — and sharing needs the equivalent: **one request
from A to B that carries the automerge document anchor like a ticket
would**; when B accepts, it adds the anchor to its local store and syncs.

Why not rely on ambient grant propagation alone: after `add_member`, the
grant reaches a connected peer through the SUK keyhive-event sync (002/005)
and their later fetches authorize against it — but if the peer is offline
at share time, they silently discover the doc at some future connect, with
no notification, no consent moment. This ticket makes the share an
explicit, accepted event; the acceptance gate is the recipient's decision
to hold and sync.

**Privacy/security posture, up front — waits for Nick before
implementation.** The request frame discloses a document's existence and
its anchor to the recipient across the network; it must authenticate the
sharer (recipients refuse forged/unknown senders), stay point-to-point
(nothing rides a broadcast), and the acceptance gate must be a real
consent decision, in the spirit of the contacts `InviteRequest` gate.

## Rulings (Nick, 2026-12-11, in chat — supersession trail)

1. **Channel trust — ruled: keep the protocol independent.** Signed
   frames + recipient-side directory verification over a new ALPN; the
   share protocol does not ride the contacts/0 session.
2. *(First ruling of the day, now superseded within it: a two-step
   sequence — request, then an acceptance-triggered anchor frame.
   Kept for the record; read for context, not for work.)*
3. **Re-ruled (the current shape): the share flow is ONE request frame
   from A to B carrying the automerge document anchor like a ticket
   would; when B accepts, it adds the doc anchor to its local store to
   sync.** The anchor travels in the first frame; there is no
   acceptance-triggered second frame.
4. *(First ruling of the day, now superseded: Naming — the frame's
   name field reads the doc's carried name (documents carry a name
   metadata field, synced with the doc). Superseded 2026-12-11, later
   the same day: 003/008 re-ruled to Onomancy petnames, then G1 —
   Nick, "as you recommend" — dropped the name field entirely; the
   frame carries the anchor only. Read for context, not for work.)*
5. **Pending-delivery state — ruled: directory fields** (Nick,
   2026-12-11): A-side undelivered share requests ride a
   pending-shares field on the contact's `ContactRecord`; the
   003/009 dial sweep delivers them and clears entries on success.

## Proposal

1. **Share-request frame (one frame, ticket-like)** (sharer →
   recipient):
   `{ version, invite_id, sharer_identity, doc_anchor
   (automerge:<bs58check>), access_granted, timestamp }`. **The frame
   carries no doc name** (G1, Nick 2026-12-11: field dropped — the
   recipient names their own held copy after accepting; per 003/008's
   petname re-rule). Signed by the sharer's vault-payload signing key (it
   already flows into `SyncHandle::create`); the recipient verifies
   against the directory record for that identity and **a request from
   an unknown identity is refused without registering anything** — the
   same try-the-directory shape the ruled gossip design performs
   (003/004). The anchor rides the frame the way a `ConnectionCard`
   carries an endpoint line: self-contained and one-shot. `invite_id`
   is for idempotency (a re-delivered frame must not duplicate an
   inbox record or a hold), not for receipt matching.
2. **Grant commit.** "A shares to B with a permission" is one act:
   `add_member` executes at request-save (INFERRED natural reading of
   the one-frame ruling — see Design question 1 for the nod). The
   grant reaches B passively via SUK keyhive-event sync (002/005) when
   the peers connect; **B's consent gate governs whether B holds and
   syncs, not whether A granted.**
3. **Consent gate.** The responder matches a known contact and verifies
   the signature, then hands the request up the same drain/alert path
   as `InviteRequest` (`lib.rs:752/784`) — with 007, the canonical
   landing is the inbox. B sees "<contact> requests to share a
   document with you (<access>)" — the inbox display shows the anchor
   (G1: the frame carries no name); after accept, B names their own
   held copy per the petname re-rule.
4. **Accept = hold locally.** B adds the doc anchor to its local store
   — the same registration path the Documents tab's fetch flow
   populates today (`ui/mod.rs:1808-1854`; exact plumbing confirmed at
   implementation: the app's held-doc list plus the subduction
   sedimentree store, both landed) — and syncs: fetch through the
   authorized path, E2EE materialize (002/004/005/007). If the grant
   event has not yet synced when the accept happens, the fetch
   waits/retries until it authorizes. Honest note: A's passive grant
   event may already be (or later become) part of B's membership state
   even on decline — declining governs what B *holds*; a declined doc
   is simply never held or fetched.
5. **Decline = nothing.** No record, no hold, no fetch (002/005:
   content arrives only via the recipient's own fetch).
6. **Pending + states.** A-side: undelivered share requests ride the
   pending-shares field on the contact's directory record (ruled
   2026-12-11), cleared when the sweep (003/009) delivers them; rows
   show `shared` + `pending (unreachable)` locally — with no
   back-channel, A cannot see accept/decline (Ruling 6).
   B-side: unaccepted requests persist as inbox records (007) so a
   restart loses none.

5. **Pending-delivery state — ruled: directory fields** (Nick,
   2026-12-11): A-side undelivered share requests ride a
   pending-shares field on the contact's `ContactRecord`; the
   003/009 dial sweep delivers them and clears entries on success.
6. **Grant-commit placement + sharer feedback — ruled from the chat
   "Good." (2026-12-11) after the one-frame summary:** `add_member`
   commits at request-save ("A shares to B with a permission" is one
   act; B's consent gate governs holding/syncing, not granting), and
   **no back-channel in v1** — the protocol is one-way; A's rows show
   `shared` / `pending (unreachable)` from local delivery
   bookkeeping, an optional ACK slice later if accept/decline
   visibility is ever wanted. (The
   "Good."-as-nod reading was flagged in chat; correct this record
   if it misread.)

## Design questions for Nick

None open — grant-commit placement and sharer feedback are ruled
(Ruling 6); the ALPN name is non-blocking (propose
`b"galvanized/shares/0"` at implementation).

## Verification

- `cargo fmt / clippy / test -p galvanized-nsh`; frame unit tests:
  round-trip, forged-signature rejection, unknown-identity rejection,
  timestamp staleness, invite_id idempotency (re-delivery does not
  duplicate the inbox record or the hold).
- Headless e2e in the `dial_flow_two_peer_gate_admits` shape, per the
  ruled one-frame sequence: A shares (grant committed, frame sent) → B
  accepts → B's local store holds the anchor → content materializes via
  the authorized fetch; decline → nothing held, nothing fetched; forged
  third-party request → refused. Compile note: the 2026-12-10
  no-cargo-in-workspaces finding is **obsolete** (Nick verified
  2026-12-11: `cargo check` runs from a jj worktree workspace;
  fleet agents compile normally in their own worktrees).
- Runtime: two-peer GUI smoke; deferred accept (B boots later, request
  in the inbox, accept → hold → sync, survives restart via the 002/008
  store); light/dark screenshots.
