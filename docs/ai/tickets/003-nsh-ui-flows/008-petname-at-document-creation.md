# 008 — Petname required at document creation (anchor demoted)

**Status:** DRAFT
**Depends on:** 003/003 (this tree's Documents tab — landed), 002/008 (the
synced namestore doc + `NameStoreBinding` — landed)
**Blocks:** — (006 consumes this for the share-invite petname suggestion)

## Why

Nick (2026-12-11): the UI should **require** assigning a petname when a
document is created, and the user should not typically need to interact
with the anchor name at all. This is exactly the Onomancy model this repo
adopted (002/002; 002/009's "Name a document"): the shareable anchor is
the free, self-certifying `automerge:<bs58check>` id minted by creation;
the user-facing name is a petname edge in the synced namestore
(`~/<name>`).

Today creation is a zero-interaction button — "Generate Document"
(`ui/mod.rs:1659-1732`) mints, publishes, and appends the **raw anchor**
to the list. The list does show a petname over the anchor when one exists
(`ui/mod.rs:1776-1780`), but pinning is manual, through the Documents
tab's Petnames section (`ui/mod.rs:833-837` → `petnames_view`,
`ui/mod.rs:1874+`), typed as an anchor string plus a petname — the flow
Nick wants retired.

## Current state (anchors — re-derive before leaning on)

- Creation: `ui/mod.rs:1659-1732` (button → two-phase anchor seeding →
  `create_document` (`keyhive.rs:264`) → publish → list row), and
  `create_document_returns_doc_id` / the seeding rationale in
  `documents_view`'s comment block.
- Namestore: `NameStoreBinding::pin/unpin` (`onomancy.rs:119/137`);
  `parse_segments` (`onomancy.rs:233`) rejects empty, `.`/`..`,
  `/#`-carrying segments; entries rehydrate the signal on every write.
  The namestore doc is minted/adopted at boot (002/008 Q5-a) and can
  legitimately not be bound yet early in a session
  (`PinError::NotReady`).
- Label decoration: `ui/mod.rs:1776-1780`; Petnames management UI:
  `ui/mod.rs:833-837`, `1874+`.
- Collision semantics: `PetnameStore::pin` at an occupied path
  overwrites the edge (INFERRED from onomancy_automerge semantics —
  verify during implementation); the current UI has no duplicate
  warning.

## Proposal

1. **Creation flow.** "Generate Document" opens a small prompt
   (existing alert-dialog/prompt idiom): petname field + Create +
   Cancel. On Create, run the existing two-phase mint, then immediately
   `namestore.pin(<petname>, anchor)` before the row is appended — the
   row's label is the petname from its first frame.
2. **Validation.** Validate with `parse_segments` while typing (inline
   error: invalid segment). Duplicate-path warning on submit (see
   question 3) rather than silent overwrite.
3. **Honest fallback.** If the namestore is not bound yet
   (`PinError::NotReady`) or the pin errors for another reason, create
   the document anyway, surface the naming failure, and leave the row
   anchor-labeled with a "unnamed" hint — naming must never lose
   identity work. (The petname write is the only step that is
   retryable, via the Petnames section.)
4. **Anchor demotion.** The row keeps a small anchor affordance
   (copy button in the row's reveal) for the flows that still need a
   raw anchor — fetch-by-anchor (`ui/mod.rs:1808-1813`) and hand-off
   in tickets 005/006. Heading copy changes from "Generate a new
   document by anchor:" to naming-first. The Petnames section remains
   as advanced management (rename/unpin).
5. **Required posture.** Per Nick the field is required: the prompt
   blocks until a valid petname is given (no empty-skip default) —
   with the NotReady path above as the honest degraded case, not a
   silent skip.

## Design questions for Nick

1. **Strictly required?** Blocked prompt with a required field (this
   proposal) vs. suggested-but-skippable. Confirm the former.
2. **Prompt shape** — dialog now vs. a dedicated creation screen when
   the three-tab split lands (003/003 item D3). Fine to start with a
   dialog?
3. **Collision** — pin-overwrite (current semantics) silently renames
   the previous doc's edge; block with a warning instead? What copy?

## Verification

- `cargo fmt / clippy / test -p galvanized-nsh`; unit tests:
  pin-then-label round trip, the NotReady fallback leaves the doc
  created and un-named, invalid segments surfaced in the prompt.
- Headless: extend the restart-test shape (`boot_after_unlock`) — a
  created doc + petname survive reopen (the namestore doc is vaulted;
  its pointer rides the payload).
- Runtime: create → the row shows the petname immediately; rename and
  unpin round trip; light/dark screenshots.
