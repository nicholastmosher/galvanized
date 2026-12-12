# 008 — Document name at creation (carried by the doc, synced)

**Status:** DRAFT — shape ruled by Nick 2026-12-11: the name is a metadata
field in the documents themselves, so it carries/syncs with the doc like
any other content; detail awaits review
**Depends on:** 003/003 (this tree's Documents tab + DocBinding — landed)
**Blocks:** — (006's share invite displays the doc's carried name)

## Why

Nick (2026-12-11, ruled): each document gets its name assigned at
creation — the user should not need to interact with the anchor name —
and the name lives **in the document as a metadata field, so it carries
its name synced like anything else**. A shared document therefore arrives
named: every peer holding the doc sees the same carried name.

This supersedes two earlier sketches for document naming: the Onomancy
namestore model (002/009: doc name = petname edge in the owner's root
namestore) and this ticket's own first draft (write via
`NameStoreBinding::pin` at creation). The Onomancy **doc anchor**
(`automerge:<bs58check>`) is untouched as the shareable self-certifying
identifier — only the user-facing naming layer moves into the document.
Contact petnames (per-observer names for *contacts*, the directory field
plus the landed namestore writes) are unchanged; what remains of the
namestore doc is now an open question below.

## Current state (anchors — re-derive before leaning on)

- Creation: `crates/galvanized-nsh/src/ui/mod.rs:1659-1732` —
  zero-interaction "Generate Document" (two-phase anchor seeding →
  `create_document` (`keyhive.rs:264`) → publish → an anchor-labeled
  row).
- The typed doc surface a name field would ride: `doc_binding.rs`
  (`DocHandle`/`DocView`, whole-struct typed views).
- Today's labels read namestore edges (`ui/mod.rs:1776-1780`) through
  `NameStoreBinding` (`onomancy.rs:119` `pin`); the Documents tab's
  Petnames section (`ui/mod.rs:833-837` → `petnames_view`,
  `ui/mod.rs:1874+`) edits those edges.
- Fetch-by-anchor (`ui/mod.rs:1808-1813`) and the 006 share flow still
  need the raw anchor; the row's anchor affordance stays.

## Proposal (per the ruling)

1. **Doc name field.** A reserved metadata field on the document,
   written/read through the DocBinding layer, so it syncs with the
   document to every granted peer. The exact home is a small design
   point (Design question 1).
2. **Creation flow.** "Generate Document" opens the prompt: name
   field + Create + Cancel (required per Nick's original ask). Create
   runs the existing two-phase mint, then writes the name field; the
   row's label shows the carried name from its first frame.
3. **Labels + fallback.** Doc list labels read the carried name; when
   it is empty (legacy docs) or the write fails, the row falls back
   to the anchor with an "unnamed" hint — naming must never lose
   identity work.
4. **Anchor demotion.** The row keeps a small anchor affordance
   (copy button) for fetch-by-anchor and 006's invite flow; heading
   copy becomes name-first over anchor-first.
5. **Rename.** Editing the name is an ordinary doc write that syncs;
   the namestore Petnames section is no longer the mechanism for
   docs (Design question 4).

## Design questions for Nick

1. **Field home** — a typed root field on the doc (`DocView`) vs. a
   reserved DocHandle-level metadata key. Root field is
   INFERRED-preferred (it syncs as content and every peer reads it
   identically).
2. **Duplicate names** — two docs may now carry the same name; allow
   (the list can disambiguate with an anchor suffix on collision) or
   warn at creation?
3. **Recipient alias** — may a recipient privately alias a shared doc
   in their own list, or is the carried name authoritative
   everywhere? Propose: carried name authoritative; private alias a
   later want.
4. **Namestore's remaining role** — the Documents-tab Petnames
   section loses its document-edge role; retire the section, keep the
   landed namestore doc for contact aliasing only, or park the
   question until 006 lands?

## Verification

- `cargo fmt / clippy / test -p galvanized-nsh`; unit tests: name
  write/read round trip through the DocBinding layer, the empty/
  failed-write fallback labeling, rename round trip (label updates
  live).
- Headless: the restart test shape (`boot_after_unlock`) — a created
  doc and its carried name survive reopen; the two-peer path — a
  shared doc arrives on the grantee's list labeled with the carried
  name, no namestore involvement.
- Runtime: create → the row shows the name immediately; rename round
  trip; light/dark screenshots.
