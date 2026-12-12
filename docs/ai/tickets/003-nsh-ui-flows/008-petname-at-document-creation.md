# 008 — Document name at creation (Onomancy petname in the namestore)

**Status:** DRAFT — **re-ruled by Nick in chat 2026-12-11:** the name is an
**Onomancy petname edge in the owner's root namestore** (`NameStoreBinding::pin`
at creation), not document-carried metadata. This supersedes this ticket's
earlier same-day ruling (doc-carried metadata name), restoring the
namestore-petname model 002/009 proposed. Mechanism detail awaits review
(Design questions below).
**Depends on:** 003/003 (this tree's Documents tab + DocBinding — landed)
**Blocks:** — (no formal blocks; 003/006's frame name field depends on a
re-ruled decision here — see Design questions)

## Why

Nick (2026-12-11): each document gets its name assigned at creation —
the user should not need to interact with the anchor name.

Under the re-rule, a document's name follows the **Onomancy petname
layer** (002/002): a name for a document is a local, signed edge in the
owner's root namestore document, resolving `~/<name>` → the doc's
`automerge:<bs58check>` anchor. Each holder names their own view of the
docs they hold (native Onomancy semantics — per-observer); a held-but-
unnamed doc shows its anchor with an "unnamed" hint. The anchor stays
untouched as the shareable, self-certifying identifier.

**Ruling trail (superssession record):**

1. *First draft* (this ticket, 2026-12-11 morning): name = petname edge
   written via `NameStoreBinding::pin` at creation.
2. *Ruled same day*: name = a metadata field in the documents themselves,
   synced with the doc — superseded the namestore model for docs.
3. ***Re-ruled same day (current)***: back to Onomancy petnames in the
   namestore; the doc-carried-metadata mechanism is out. The first
   draft's mechanism stands again.

## Current state (anchors — re-derive before leaning on)

- Creation: `crates/galvanized-nsh/src/ui/mod.rs:1659-1732` —
  zero-interaction "Generate Document" (two-phase anchor seeding →
  `create_document` (`keyhive.rs:264`) → publish → an anchor-labeled
  row).
- Labels: the current tree **already reads namestore edges**
  (`ui/mod.rs:1776-1780`) through `NameStoreBinding` (`onomancy.rs:119`
  `pin`) — the re-ruled labeling mechanism is landed behavior; the
  ticket's remaining delta is the creation prompt + pin + rename
  affordance.
- The Documents tab's Petnames section (`ui/mod.rs:833-837` →
  `petnames_view`, `ui/mod.rs:1874+`) edits those edges and keeps its
  document-edge role under the re-rule (the earlier metadata ruling's
  open question about the namestore's remaining role dissolves).
- Fetch-by-anchor (`ui/mod.rs:1808-1813`) and the 006 share flow still
  need the raw anchor; the row's anchor affordance stays.

## Proposal (per the re-ruled mechanism)

1. **Creation flow.** "Generate Document" opens a prompt: name field +
   Create + Cancel (name required per Nick's original ask — confirm in
   Design questions). Create runs the existing two-phase mint, then
   **pins the name**: `NameStoreBinding::pin(<name>, doc_anchor)` — the
   first draft's mechanism, unchanged.
2. **Labels + fallback.** Doc-list rows read namestore edges as today;
   unnamed docs (legacy, or a skipped name) fall back to the anchor
   with an "unnamed" hint — naming must never lose identity work.
3. **Rename.** Pin the doc anchor at the new path and unpin the
   previous edge — the replace-on-assign semantics ruled for contact
   petnames (003/002 mechanics item 7) applied to doc edges. An
   ordinary namestore write; synced through the namestore doc's landed
   sealed-doc plumbing.
4. **Anchor affordance.** The row keeps a small anchor copy button for
   fetch-by-anchor and 006's invite flow; naming never displaces the
   anchor.

Dissolved questions (from the metadata ruling's list — non-issues under
petnames): duplicate names (one owner's namestore paths are distinct; a
path pins to one doc — two owners may name the same doc differently,
which is the point); recipient alias (naming is per-observer natively).

## Design questions for Nick

1. **006 knock-on (needs a ruling):** 003/006 ruling 4 reads the share
   frame's name field off "the doc's carried name (documents carry a
   name metadata field, synced with the doc)" — a premise the re-rule
   removes. Options:
   - (a) frame carries the *sharer's* petname for the doc at share time
     (per-sharer, honest; a local label travels the wire);
   - (b) **recommended**: drop the name field — the frame carries the
     anchor only; the inbox/accept flow shows the anchor and the
     recipient names the doc themselves (native petname semantics,
     minimal frame);
   - (c) keep a name in the frame purely as an inbox display hint
     (never persisted).
   This ticket's implementation is independent of the answer; 006's
   slice is where it lands.
2. **Name required at creation?** Confirm the prompt is mandatory
   (Create disabled until named), or skippable with an unnamed doc.

## Verification

- `cargo fmt / clippy / test -p galvanized-nsh`; unit tests: pin at
  creation (edge lands in the namestore, row label updates live),
  rename round trip (old edge unpinned, new label live), unnamed
  fallback label.
- Headless: the restart test shape (`boot_after_unlock`) — a created
  doc and its petname edge survive reopen (namestore doc is sealed and
  synced via the landed special-doc sweep).
- Runtime: create → the row shows the petname immediately; rename
  round trip; light/dark screenshots.
