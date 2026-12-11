# Tickets — Galvanized foundation

**Standing:** SUPERSEDED by the Subduction/Keyhive adoption (rule
`002/001`, ruling 2026-11-10) — all of this arc's tickets live in
`_closed/`.

This directory holds the work units for the current arc: building the
foundation (Vault → capabilities → Willow FS → p2p messaging → automerge
gating → Contacts app) that the rest of the platform stacks on.

> **This arc is SUPERSEDED (recorded 2026-12-10).** The 2026-11-10
> adoption ruling (`002/001`; DECISIONS same day) replaced the Willow-based
> foundation design with the Subduction/Keyhive stack, and the vault
> foundation landed through `002/008` (`galvanized-vault` /
> `galvanized-store`, 2026-12-03). Rows are kept for the record; each
> points at what replaced it.

Each ticket is a self-contained markdown file. Read the ticket before
picking up the work; the "Current state" anchors are load-bearing and
re-derive line numbers before you lean on them.

## Folder convention

Tickets live in **ordered subfolders**, one folder per arc/phase, so the
full set reads in execution order both across folders and within each:

```
docs/ai/tickets/
  000-initial-design/
    INDEX.md
    001-vault-capability-foundation.md
    002-willow-fs-object-binding.md
    ...
    _closed/
      <terminal-status ticket files, in YYY sequence>
  001-<next-arc-description>/
    INDEX.md
    001-<ticket-name>.md
    ...
    _closed/
```

Rules:

- Folder name: `XXX-brief-description/`, where `XXX` is a zero-padded
  arc sequence number. `000` is the initial design arc; later arcs
  increment (`001`, `002`, …).
- Ticket file name: `YYY-<ticket-name>.md`, where `YYY` is a zero-padded
  **per-arc** sequence that restarts at `001` in each arc folder and gives
  intra-folder order. The file prefix is independent of the folder prefix —
  e.g. `003-nsh-ui-flows/004-contact-gossip-discovery.md`.
- Drop legacy ticket IDs (e.g. `T1`, `T2`) from filenames; the descriptive
  name plus the `YYY` prefix is the identifier. Existing `T1`…`T8` IDs may
  still appear inside ticket bodies and the dependency graph as logical
  references.
- Each arc folder gets its own `INDEX.md` with the dependency graph and
  status table for that arc. The top-level `tickets/` directory holds
  no ticket files directly — only arc folders.
- Each arc `INDEX.md` opens with a one-line standing declaration under
  the title: `**Standing:** Active`, or `**Standing:** SUPERSEDED by
  <pointer>` — the arc-level analogue of ticket statuses.
- Every `YYY-<ticket-name>.md` file in an arc appears in its INDEX
  status table, at the arc root or under `_closed/` alike — no unlisted
  strays. Arc-supporting non-ticket docs (`BRAINSTORM.md`, `SPEC.md`)
  are allowed alongside, without `YYY` names.
- `YYY` prefixes are unique per arc across the root and `_closed/`
  combined (closed ticket numbers are never reused); a collision is
  fixed by renumbering the stray to the next free number and updating
  its references in the same edit.
- A ticket's ID is its arc-qualified short number (`002/008`); prose
  references (`Depends on:`, `Blocks:`, landing notes, crossing arcs)
  use that ID, optionally glossed with the ticket's name. Paths are
  pure location and never the sole identifier in prose.
- Terminal statuses (`DONE`, `SUPERSEDED`, `DECLINED`) live under the
  arc's `_closed/` directory — and so does a `DECIDED` ticket whose
  deliverable was the ruling itself (its implementation lives in
  follow-on tickets). The move into `_closed/` happens in the same edit
  that records the terminal status. `_closed/` files are kept forever
  and read for context, not for work. Closed rows carry a `_closed`
  tag in the INDEX ID cell (`| 003 _closed |`).
- When starting a new arc, create `XXX-brief-description/` with an
  `INDEX.md` and add tickets as `YYY-<ticket-name>.md` starting at `001`.
- New tickets are commonly filed through the project's `/ticket` agent
  skill (`.agents/skills/ticket/`), which follows this convention: it
  routes the work, picks the arc and name, writes the ticket as
  `DRAFT`, and syncs the arc `INDEX.md` in the same edit.

## Working order & dependencies

```mermaid
graph TD
    T1[T1: Vault as authority root + capability foundation]
    T2[T2: Willow FS object binding Willowize/EntryHandle]
    T3[T3: p2p message-passing framework]
    T4[T4: Capability-gated automerge shared objects]
    T5[T5: Contacts persistence ProfileID + EndpointId]
    T6[T6: Contacts auto-reconnect + ping]
    T7[T7: CapCell-aware view wrapper auto-hide on lock]
    T8[T8: Revisit schema management for Willowize]

    T1 --> T2
    T1 --> T4
    T1 --> T7
    T2 --> T5
    T2 --> T8
    T3 --> T4
    T3 --> T6
    T5 --> T6
```

- **T1** is the gate. Almost everything else consumes capabilities it
  standardizes. Do not start T2/T4 before T1's design is ratified.
- **T3** (p2p messaging) is shape-shaped (API surface); it needs Nick's
  ruling on the client/server trait shape before implementation.
- **T5** can proceed against the explicit `cx.willow()` API even before
  T2 lands, but should migrate to the `EntryHandle` seam once T2 is in.
- **T6** depends on T5 (persisted `EndpointId`) and benefits from T3
  (a clean ping request/response), but a minimal ping can be done on the
  existing contacts control stream if T3 is delayed.

## Status legend (canonical for all arcs)

- `DRAFT` — written, awaiting Nick's feedback.
- `REFINED` — Nick has signed off the shape; ready to pick up.
- `DECIDED` — Nick has ruled on the core question; follow-on
  implementation tickets may still be DRAFT.
- `IN_PROGRESS` — being implemented.
- `DONE` — implemented & verified.
- `SUPERSEDED` — replaced by later work or a ruling; kept on disk,
  struck through in the INDEX row, one-line pointer to what replaced it.
  Read for context, not for work.
- `DECLINED` — considered and rejected; kept on disk, struck through in
  the INDEX row, one line on why.

Arc INDEXes point here rather than duplicating the vocabulary. Blocking
is a qualifier, not a status: write the real status plus its reason
("DRAFT — blocked on Nick").

Location follows status: terminal statuses (`DONE`, `SUPERSEDED`,
`DECLINED`) — and decision-history `DECIDED` — live in the arc's
`_closed/`; every workable status lives at the arc root. The move is
part of the same edit as the status change.

## Open design questions surfaced by these tickets

Each ticket has a "Design questions for Nick" section. The ones that are
shape- or security-shaped must go to Nick before implementation per
`AGENTS.md`. Cross-cutting ones are also tracked in
[`docs/ai/memory/OPEN_QUESTIONS.md`](../../memory/OPEN_QUESTIONS.md) and
should move to `DECISIONS.md` once ruled on.

## Tickets

| ID  | Title                                          | Status   | Depends on     |
|-----|------------------------------------------------|----------|----------------|
| T1 _closed | ~~Vault as authority root + capability foundation~~ | **SUPERSEDED** (recorded 2026-12-10) — vault foundation landed via 002/008 (2026-12-03) on the adopted stack (002/001, 2026-11-10) | —              |
| T2 _closed | ~~Willow FS object binding (`Willowize`/`EntryHandle`)~~ | **SUPERSEDED** (recorded 2026-12-10) — Willow substrate replaced by the adoption (002/001); the seam question persists in OPEN_QUESTIONS | T1             |
| T3 _closed | ~~p2p message-passing framework~~ | **SUPERSEDED** (recorded 2026-12-10) — landed as the Subduction Iroh `ProtocolHandler` (002/003) | T1 (loose)     |
| T4 _closed | ~~Capability-gated automerge shared objects~~ | **SUPERSEDED** (recorded 2026-12-10) — first by arc 001, then by the adoption (002/001) | T1, T3         |
| T5 _closed | ~~Contacts persistence (ProfileID + last EndpointId)~~ | **SUPERSEDED** (recorded 2026-12-10) — contacts/0 + namestore/directory docs landed (002/008, 003/003) | T2 (soft)      |
| T6 _closed | ~~Contacts auto-reconnect + ping display~~ | **SUPERSEDED** (recorded 2026-12-10) — redial/reconnect bookkeeping landed via the contacts flows (002/005, 003/003) | T5, T3         |
| T7 _closed | ~~`CapCell`-aware view wrapper (auto-hide on lock)~~ | **SUPERSEDED** (recorded 2026-12-10) — capability-UI direction superseded by the adoption; interface work lives in 003-nsh-ui-flows | T1             |
| T8 _closed | ~~Revisit schema management for `Willowize`~~ | **SUPERSEDED** (recorded 2026-12-10) — directory schema v4 landed via 003/003 item B (2026-12-05) | T2             |
