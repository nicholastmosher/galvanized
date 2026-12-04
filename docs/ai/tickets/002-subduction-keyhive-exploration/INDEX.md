# Tickets — Subduction + Keyhive exploration

A research/exploration arc, not an implementation arc. The single ticket here
surveys the Ink & Switch **Keyhive** + **Subduction** Rust stack and frames the
strategic question for Nick: does Galvanized adopt it as the
auth + sync + E2EE substrate, superseding the in-flight hand-rolled
`galvanized-sync` (arc `001`) and the Willow-based data model?

> This arc **does not change any code**. It is a briefing plus a set of
> decisions for Nick. Per `AGENTS.md`, the call is shape-shaped and
> security-shaped — it is Nick's, not the agent's. Nothing here is a ruling
> until Nick ratifies it (then it moves to `DECISIONS.md`).

## Why a separate arc

Arc `001-willow-automerge-sync` is RATIFIED (Nick, 2026-11-01): build
`galvanized-sync` from scratch, samod as reference only, deny-by-default,
Willow identity + capabilities. This arc surfaces new evidence — a
pre-alpha but real, Rust, Ink-&-Switch-maintained implementation of exactly
that problem space — that may change the build-vs-adopt calculus. It does
**not** assume the answer; it lays out what was found and what it would cost
to adopt, then asks Nick.

## Status legend

- `DRAFT` — written, awaiting Nick's feedback.
- `DECIDED` — Nick has ruled on the core question; follow-on implementation
  tickets may still be DRAFT.
- `REFINED` — Nick signed off the shape; ready to pick up.
- `IN_PROGRESS` — being implemented.
- `BLOCKED` — waiting on a decision or another ticket.
- `DONE` — implemented & verified.

## Tickets

| ID  | Title | Status | Depends on |
|-----|-------|--------|------------|
| 001 | Subduction + Keyhive exploration & adoption decision | DECIDED (Nick ruled "use the stack") | — |
| 002 | Onomancy name system investigation | DRAFT (blocked: Nick) | 001 (soft — naming sits on Keyhive) |
| 003 | Iroh `ProtocolHandler` for Subduction: implementation investigation | DONE (probe + handler landed; re-pinned post-pull) | 001 |
| 004 | Live-document sync over Subduction: signal-driven reconcile/hydrate | DONE (items 1+2 landed + jitter fix; optionals declined w/ findings) | 003; pairs with 005/006 |
| 005 | SUK keyhive-event sync in `galvanized-nsh`: grants travel, fetches authorize | DONE (implemented + runtime-verified by Nick, 2026-11-28) | 003; unblocks 004 |
| 006 | Write-side access enforcement: Edit-gated materialization + editor guard | DONE (implemented + runtime-verified by Nick, 2026-11-28) | 005 |
| 007 | E2EE content: seal at publish, decrypt at render | DONE (implemented + runtime-verified by Nick, 2026-11-28, incl. true relay hop) | 004/005/006 |
| 008 | Persistence: survive a restart | IN_PROGRESS (pure crates + NSH wrapper + startup sweep landed; headless restart tests green; doc-persistence root cause fixed 2026-12-03; boot materialization immediate same day; namestore + directory docs landed same day; multi-peer restart smoke + Q2 compact cadence remain) | 007; pairs with Onomancy 002, vault |

> Note: `004-domain-modeling.md` (UX & domain-model brainstorm, DRAFT) exists
> in this folder but is not listed here; numbering currently has two `004`s.
> Ticket 005 takes the next free number; 006 covers the write-side gap found
> in 005's runtime smoke (Read peers could write), ruled Option 1 on
> 2026-11-28 (read-time Edit-gated materialization + editor guard).

## Relationship to other arcs

- **Supersedes-or-coexists-with `001-willow-automerge-sync`.** If Nick rules
  "adopt Subduction/Keyhive," arc `001` is either dropped or heavily
  reshaped (the from-scratch engine becomes a thin Galvanized-specific layer
  over `subduction_core` + `keyhive_core`). If Nick rules "stay the course,"
  this arc closes as research-only and `001` proceeds unchanged.
- **Touches `000-initial-design` T2/T4.** The Willow FS object binding
  (`Willowize`/`EntryHandle`) and the capability-gated automerge shared
  objects both assume Willow as the substrate. Adopting Subduction replaces
  that substrate and re-opens those designs.
- **Touches the data model in `plugin-galvanized`**
  (`Vault`/`Profile`/`Space` ↔ Willow `Subspace`/`Namespace`). Keyhive's
  identity + document model is a different shape; the mapping is an open
  question (see ticket 001 §"Identity & data-model mapping").
- **Ticket 002 (Onomancy) touches `OPEN_QUESTIONS.md`'s Discovery item and
  the Contacts-as-locked-app item.** Onomancy is the Ink & Switch name
  system layered on Keyhive: petnames (`~/…`, local/private), doc anchors
  (`automerge:…`, self-certifying/shareable), and DNSSEC-rooted names
  (`@host/…`, public/optional). It is a candidate answer to "how do users
  find each other without a central controller" and a natural shape for
  Contacts (a petname = a local name for a remote identity doc). Read
  ticket 002 before revisiting the Discovery or Contacts open questions.
