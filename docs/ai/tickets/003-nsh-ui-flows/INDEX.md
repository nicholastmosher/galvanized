# Tickets — NSH UI Flows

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

## Status legend

- `DRAFT` — written, awaiting Nick's feedback.
- `DECIDED` — Nick has ruled; implementation tickets may follow.
- `REFINED` — signed off; ready to pick up.
- `IN_PROGRESS` — being implemented.
- `BLOCKED` — waiting on a decision or another ticket.
- `DONE` — implemented & verified.

## Tickets

| ID  | Title | Status | Depends on |
|-----|-------|--------|------------|
| 001 | Contacts, Connections & Documents: domain model and user flows | REFINED (all 5 decisions ruled by Nick; implemented at `yto`) | — |
| 002 | Contact full page (address book view + per-contact page) | IN_PROGRESS (implemented at `yto`; pending hand verification) | 001 |
| 003 | One ticket: combined contact/connection flow + first-class contacts + endpoint identity on the current tree | IN_PROGRESS — **A LANDED 2026-12-03** (one ticket `{keyhive_id, endpoints}`, consent both sides via InviteRequest+alert, `galvanized/contacts/0` exchange on one endpoint, unified paste flow, two-peer dial test `dial_flow_two_peer_gate_admits` green incl. bilateral grants); **C LANDED 2026-12-05** (endpoint secret persisted in the vault payload, explicit Get-a-New-Address rotation button, symmetric contacts/0 endpoint-line exchange, answering side now holds a ticket, unreachable contacts surfaced); **B's FIRST SLICE LANDED 2026-12-05** (schema v4 petname/metadata fields, status bridge, pressable rows, page stub; D1/D3 ruled); B remainder: full page body + tab split | 001, 002 (ideas), 008 (tree) |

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
  off-by-default) remains unimplemented.
- **Supersedes the single-page dashboard.** The current prototype has
  all functionality on one scrollable page. This arc splits it into
  navigable flows (Contacts / Documents / Settings tabs at `yto`).
