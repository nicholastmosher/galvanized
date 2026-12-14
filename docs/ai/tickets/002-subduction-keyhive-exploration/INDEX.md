# Tickets — Subduction + Keyhive exploration

**Standing:** Active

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

## Statuses

Defined canonically in the folder convention
([`../000-initial-design/INDEX.md`](../000-initial-design/INDEX.md),
"Status legend"). Arc note: `DECIDED` here means Nick ruled on the core
question — the follow-on implementation tickets (003–008) were filed
separately.

## Dependency graph

## Tickets

| ID  | Title | Status | Depends on |
|-----|-------|--------|------------|
| 001 _closed | Subduction + Keyhive exploration & adoption decision | DECIDED (Nick ruled "use the stack") | — |
| 002 | Onomancy name system investigation | DRAFT (blocked: Nick) | 001 (soft — naming sits on Keyhive) |
| 003 _closed | Iroh `ProtocolHandler` for Subduction: implementation investigation | DONE (probe + handler landed; re-pinned post-pull) | 001 |
| 004 _closed | Live-document sync over Subduction: signal-driven reconcile/hydrate | DONE (items 1+2 landed + jitter fix; optionals declined w/ findings) | 003; pairs with 005/006 |
| 005 _closed | SUK keyhive-event sync in `galvanized-nsh`: grants travel, fetches authorize | DONE (implemented + runtime-verified by Nick, 2026-11-28) | 003; unblocks 004 |
| 006 _closed | Write-side access enforcement: Edit-gated materialization + editor guard | DONE (implemented + runtime-verified by Nick, 2026-11-28) | 005 |
| 007 _closed | E2EE content: seal at publish, decrypt at render | DONE (implemented + runtime-verified by Nick, 2026-11-28, incl. true relay hop) | 004/005/006 |
| 008 | Persistence: survive a restart | IN_PROGRESS (pure crates + NSH wrapper + startup sweep landed; headless restart tests green; doc-persistence root cause fixed 2026-12-03; boot materialization immediate same day; namestore + directory docs landed same day; multi-peer restart smoke + Q2 compact cadence remain) | 007; pairs with Onomancy 002, vault |
| 009 | UX & domain-modeling brainstorm (renumbered from duplicate `004` on 2026-12-10) | DRAFT (brainstorm, not a spec) | 001 (adopt), 003 (landed) |
| 010 | Iroh bandwidth telemetry: per-protocol, per-peer bytes readable on-device | REFINED (Nick ruled Q1–Q4 + latency in chat 2026-12-10: per-contact rows with rates+totals, per-connection wire-bytes keyed by ALPN, 1 s tick + 60-sample sparkline, galvanized-nsh scope, RTT from `PathStats.rtt`; scope from the docs-verified iroh 1.5.0 API investigation same day) | 003 |
| 011 | Change a vault's password | REFINED (all 3 questions ruled in chat 2026-12-11: fresh salt per change; returns a new migrated `UnlockedVault` with explicit caller swap; strength prompt deferred; ready to pick up — 008's remaining multi-peer smoke is not a hard dependency) | 008 |
| 012 | Vault password recovery (forgotten password) | REFINED (mechanism ruled 2026-12-11: in-row dual seal + exported kit, both enveloping the full `VaultPayload` under a rendered random recovery phrase, ≥6-word entropy floor; password-gated minting, kits are permanent escrow, password change orthogonal to recovery; one non-blocking impl-time check — stale-archive CGKA semantics in keyhive-core; ready after 011) | 011 |
| 013 | libp2p experiment in galvanized-nsh (alternative peer-to-peer transport; revisit vehicle for 003/004's tabled discovery) | DRAFT — privacy/identity-shaped: Q2 (identity mapping) rules before implementation | 003 |
| 014 | Hexagonal architecture for Galvanized's p2p core (research + recommendation) | IN_PROGRESS (design ruled 2026-12-13 — substrate below the domain (B); incremental adoption confirmed, starting with Contacts; PeerTransport deferred until after 002/013; port traits live in `galvanized-domain`, adapters depend on it; the ticket is the scoping + implementation unit — stays open at the arc root until the work lands) | 003; pairs with 013 |

> Note: the brainstorm ticket formerly `004-domain-modeling.md` was
> renumbered to `009-domain-modeling.md` on 2026-12-10 to clear the arc's
> two-`004` collision. 006 covers the write-side gap found in 005's
> runtime smoke (Read peers could write), ruled Option 1 on
> 2026-11-28 (read-time Edit-gated materialization + editor guard).

```mermaid
graph TD
    T1[001: exploration and adopt decision]
    T2[002: Onomancy name system]
    T3[003: Iroh ProtocolHandler]
    T4[004: live-document sync]
    T5[005: SUK keyhive-event sync]
    T6[006: write-side enforcement]
    T7[007: E2EE content]
    T8[008: persistence]
    T9[009: domain-modeling UX]
    T10[010: iroh bandwidth telemetry]
    T11[011: change vault password]
    T12[012: vault password recovery]
    T13[013: libp2p experiment in galvanized-nsh]
    T14[014: hexagonal architecture research]

    T1 --> T2
    T1 --> T3
    T1 --> T9
    T3 --> T4
    T3 --> T5
    T3 --> T9
    T5 --> T6
    T4 --> T7
    T5 --> T7
    T6 --> T7
    T7 --> T8
    T3 --> T10
    T8 --> T11
    T11 --> T12
    T3 --> T13
    T3 --> T14
```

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
