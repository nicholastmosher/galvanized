# Tickets — NSH UI Flows

**Standing:** Active

Streamline the NSH prototype's UI into distinct user flows, replacing the
single-page dashboard. Two primary flows: Contacts & Connections, and
Documents & Permissions.

> **Port note (2026-12-03).** This arc was developed in the `yto`
> workspace (based pre-005): tickets 001/002 below are verbatim copies of
> that arc's tickets, including Nick's rulings. `000-000`-era context and
> the implementation branch of the arc (the `galvanized/contacts/0`
> protocol, combined tickets, tab navigation, two-peer dial test) live at
> rev `ytolosvy`. The current tree has since diverged heavily (tickets
> 005–008: SUK event sync, E2EE content, vault persistence, directory +
> namestore docs, immediate boot). Ticket 003 scopes re-porting the arc's
> ideas onto the current tree and reconciling them with the newer rulings.

## Statuses

Defined canonically in the folder convention
([`../000-initial-design/INDEX.md`](../000-initial-design/INDEX.md),
"Status legend").

## Dependency graph

```mermaid
graph TD
    T1[001: contacts / connections / documents flows]
    T2[002: contact full page]
    T3[003: one-ticket contacts + endpoint identity]
    T4[004: contact gossip discovery]
    T5[005: document share view]
    T6[006: share invite protocol]
    T7[007: notifications inbox]
    T8[008: doc name via onomancy petname]
    T9[009: periodic redial + dial button]
    T10[010: UI design-system overhaul on NSH 0.8.x]
    T11[011: RichEditor-backed block editor]

    T1 --> T2
    T2 --> T3
    T1 --> T4
    T3 --> T4
    T3 --> T5
    T3 --> T6
    T10 --> T11
    T5 --> T6
    T6 --> T7
    T3 --> T9
    T3 --> T10
    T3 --> T13
    T13[013: Iroh LAN dialing via mDNS address lookup]
```

## Tickets

| ID  | Title | Status | Depends on |
|-----|-------|--------|------------|
| 001 | Contacts, Connections & Documents: domain model and user flows | REFINED (all 5 decisions ruled by Nick; implemented at `yto`) | — |
| 002 | Contact full page (address book view + per-contact page) | IN_PROGRESS (implemented at `yto`; pending hand verification) | 001 |
| 003 | One ticket: combined contact/connection flow + first-class contacts + endpoint identity on the current tree | IN_PROGRESS — **A LANDED 2026-12-03** (one ticket `{keyhive_id, endpoints}`, consent both sides via InviteRequest+alert, `galvanized/contacts/0` exchange on one endpoint, unified paste flow, two-peer dial test `dial_flow_two_peer_gate_admits` green incl. bilateral grants); **C LANDED 2026-12-05** (endpoint secret persisted in the vault payload, explicit Get-a-New-Address rotation button, symmetric contacts/0 endpoint-line exchange, answering side now holds a ticket, unreachable contacts surfaced); **B LANDED 2026-12-05** (schema v4 + status bridge + pressable rows + the FULL per-contact page: ticket copy/redial via unified dial bookkeeping, petname set/remove, private metadata editor, shared-docs probe, Remove Contact with revoke-all; Stored-read fix for the petname reads); **D3's three-tab split LANDED 2026-12-10** (commit `444f6655` — Contacts/Documents/Settings tabs in `dashboard_view`, address book + contact page + connections re-homed under the Contacts tab). Remaining: hover popups + Nick's GUI verification | 001, 002 (ideas), 008 (tree) |
| 004 | Contact gossip discovery (encrypted endpoint re-learning over iroh-gossip) | DRAFT — **TABLED by Nick 2026-12-11** ("I was imagining the libp2p DHT style gossip in order for that to work. Might revisit later"; same-day research: iroh has no peer-assisted bootstrap/DHT — relays + DNS address lookup, gossip topics need out-of-band bootstrap ids); the 2026-12-10 ruled design stays on record for revisit | 001, 003 |
| 005 | Document share view (paired contacts + inline Relay/Read/Edit/Admin) | REFINED (Nick ruled all questions in chat 2026-12-11: Admin-only sharing, offline "next connect" copy + live row updates, public out of scope, pending state in directory fields, save model A — one-Save diff; ready to pick up) | 003 |
| 006 | Document share side-channel protocol + invite acceptance | REFINED (one-frame flow ruled 2026-12-11: ONE request frame carrying the doc anchor; accept = recipient adds the anchor to its local store to sync; grant commits at save, no v1 back-channel — nodded via Nick's "Good."; ready to pick up) | 003, 005 |
| 007 | Notifications inbox | REFINED (all 5 questions ruled in chat 2026-12-11: sealed keyhive-doc storage; alert + durable record; two initial producers; Unread → Read (archive) → Deleted, durable until explicit delete, no auto-trim; a notifications tab — tab split verified live in-tree; ready to pick up) | 006 |
| 008 | Document name at creation (Onomancy petname) | DRAFT — **re-ruled** 2026-12-11: name = an Onomancy petname edge in the owner's namestore pinned at creation (`NameStoreBinding::pin`); supersedes the same day's doc-carried-metadata ruling and restores the 002/009 namestore model for docs; the 006 knock-on
(share-frame name field) **answered** 2026-12-11 — the frame carries
the anchor only; awaits review (name required at creation) | 003 |
| 009 | Periodic contact redial + explicit dial button | DRAFT | 003 |
| 010 | UI design-system overhaul on NSH 0.8.x (theme tokens, shared `ui/` layer, motion, stable shell) | REFINED (Nick ruled all 5 questions 2026-12-12: 0.8.1 · own theme, dark + orange accent · base rev `nuu` post-fleet-merge · sidebar workspace at desktop widths · error norms/toasts; signed off same day — ready to pick up) | 003 |
| 011 | RichEditor-backed block editor over the synced documents (own session, PM-JSON codec, margin handles) | DRAFT | 010 |
| 013 | Iroh LAN dialing via mDNS address lookup (direct same-network pairing instead of relay-only; drafted as 012, renumbered 013 — concurrent 012 collision) | DECIDED (Nick ruled all 4 questions 2026-12-13: relay stays as fallback; mDNS opt-in/off by default; UI in ticket; per-platform gating) | 003 |

## Relationship to other arcs

- **Builds on `002-subduction-keyhive-exploration`.** The prototype has
  working keyhive identity, cards, document creation, p2p sync, live
  editing, access control, and (2026-12-03) vault persistence + the
  synced namestore/directory documents. This arc reorganizes those
  capabilities into user-facing flows.
- **Touches `OPEN_QUESTIONS.md`'s Contacts-as-locked-app and Discovery
  items.** Contacts are a Keyhive identity (not an endpoint).
  Connections are Iroh endpoint links. The ticket exchange is the
  current discovery mechanism; Onomancy petnames are the local naming
  layer; iroh-gossip discovery (ticket 001 decision 1, ruled
  off-by-default) is now scoped as ticket 004 (design ruled
  2026-12-10, DRAFT).
- **Supersedes the single-page dashboard.** The current prototype had
  all functionality on one scrollable page; this arc splits it into
  navigable flows (Contacts / Documents / Settings tabs). The tab
  split landed on the current tree 2026-12-10 (003/003 item D3,
  commit `444f6655`).
