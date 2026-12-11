# 009 — Periodic contact redial after unlock + explicit dial button

**Status:** DRAFT
**Depends on:** 003/003 (dial bookkeeping + address book — landed)

## Why

Nick (2026-12-11): on startup, after unlock, peers should periodically try
to re-dial contacts they know; plus a button that explicitly attempts a
dial on press. Today the redial happens **once per session**: unlocking
runs the warm re-dial sweep over the directory (`spawn_session_boot`,
`lib.rs:581-606` — "dial every directory contact that stored a connection
card. Best-effort"), and the per-contact page has a [Redial] button
(`ui/mod.rs:1247`). Missing: any *recurring* cadence — a peer who comes
back online mid-session stays unreachable until each contact is redialed
by hand — and a bulk dial-now affordance on the Connections view. No
periodic task exists in `galvanized-nsh` (searched 2026-12-11: no
`tokio::time::interval` or similar anywhere in the crate).

## Current state (anchors — re-derive before leaning on)

- Boot sweep: `lib.rs:581-606` (per record: parse the stored ticket →
  `spawn_dial_and_bookkeep`); unreachable contacts collect into
  `redial_unreachable` (`lib.rs:704-708`) and surface on the dashboard
  ("not reachable — they may have a new address — exchange tickets
  again").
- Unified bookkeeping funnel: `spawn_dial_and_bookkeep`
  (`ui/mod.rs:2178+`) — re-aims stored tickets, tracks reachability,
  re-seals the vault after exchanges. Any new dial path must reuse it
  (that is its named purpose).
- Per-contact Redial: `ui/mod.rs:1247` (contact page body).
- Connection state per contact: the status bridge landed with
  003/003 item B (two states; dial-in-flight "arrives later");
  richer telemetry (rates/latency/sparkline) is 002/010's separate,
  REFINED ticket.
- The discovery ticket 003/004 has its own ruled cadence (boot +
  jittered periodic sweeps for endpoint **re-learning**, contacts
  without a live connection). This ticket is the plain dialing
  complement for contacts we still hold stored tickets for, and
  deliberately does not touch 004's protocol, its opt-in toggle, or
  its crypto.

## Proposal

1. **Scheduler.** A periodic task spawned alongside the boot redial in
   `spawn_session_boot`: every interval (propose 60 s ± jitter,
   mirroring 004's ruled sweep shape), sweep the directory for contacts
   with a stored ticket and no live connection (the status bridge /
   `connected_peers` signal) and dial them through
   `spawn_dial_and_bookkeep` — the boot sweep's exact body, re-run on a
   cadence; zero new bookkeeping.
2. **Failure cadence.** Failed dials stay in the loop at the same slow
   cadence; no per-failure backoff in the first slice (a dial is one
   QUIC connect attempt), beyond skipping contacts with no stored
   ticket. 004 floated redial-failure-triggered discovery queries and
   excluded them from its first slice — the exclusion carries here.
3. **Explicit dial button.** "Dial all" / "Connect now" on the
   Connections view (next to the endpoint id, where the
   `redial_unreachable` copy lives) runs one sweep immediately
   (same code path); the per-contact [Redial] stays as-is.
4. **Lifecycle.** The task lives inside `spawn_session_boot`'s runtime
   and dies with the session; while locked there is no session and
   hence no task. Honest note: periodic dialing tells peers you paired
   with that you are online — the same visibility the boot redial
   already has; no new consent surface is proposed.

## Design questions for Nick

1. **Cadence + jitter** — 60 s ± jitter fine, or shorter (some
   sessions will be short-lived)?
2. **Button placement** — Connections view (proposal) or address book?
3. **Copy update** — once periodic redial exists, does the
   `redial_unreachable` dashboard text need rewording ("exchange
   tickets again" remains the discovery story; "they may have a new
   address" stays true)?

## Verification

- `cargo fmt / clippy / test -p galvanized-nsh`.
- Headless: two-peer — pairs established; B drops its connection
  mid-session (endpoint unchanged); within one cadence A re-dials and
  reconnects without user input; the button forces an immediate sweep;
  a contact with no stored ticket is never dialed.
- Runtime: Nick's two-peer smoke — connect/disconnect transitions
  keep matching the status bridge; screenshots.
