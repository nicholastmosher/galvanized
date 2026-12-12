# 005 — Document share view (paired contacts + inline access assignment)

**Status:** REFINED — all design questions ruled by Nick in chat
2026-12-11 (see Rulings); ready to pick up
**Depends on:** 003/003 (address book + paired contacts + endpoint identity — landed)
**Blocks:** 006 (the Share action this ticket's view drives)

## Why

Nick (2026-12-11): every document gets a **Share** operation. Share pulls
up the list of paired contacts and a view to assign each one the
document's access level — Relay / Read / Edit / Admin — inline, then save.
Example: open document Z, press Share, Alice's contact shows up, I set
her to Edit and save.

The capability machinery already exists end-to-end; what is missing is
entirely UI:

- Granting works at the API level —
  `KeyhiveHandle::add_member` (`keyhive.rs:283`) + `revoke_member`
  (`keyhive.rs:299`) + the query `access_for_doc` (`keyhive.rs:310`).
  Levels come from `keyline::power::Power`, rendered by `power_label`
  (`ui/mod.rs:1630-1639`). Write-side enforcement is landed (002/006)
  and grants travel between peers via the SUK keyhive-event sync
  (002/005: "grants travel, fetches authorize") — so saving an access
  change for a paired, connected contact propagates with no new
  protocol; 006 adds the active, accepted invitation on top.
- No member-management UI exists. The only access surface today is the
  per-contact page's **read-only** shared-documents probe
  (`ui/mod.rs:712`, hydrated into the `shared_docs` signal,
  `lib.rs:713-717`) — it lists which docs the contact can reach but
  says nothing about changing it. New documents are minted owner-only
  (`ui/mod.rs:1659-1732`); nothing user-driven grants a third contact
  access to a specific doc.

## Current state (anchors — re-derive before leaning on)

All re-derived against the default worktree, 2026-12-11.

- `crates/galvanized-nsh/src/ui/mod.rs:1641-1651` — `documents_view`
  signature; `1655-1732` — the one-click "Generate Document" button
  and the doc list (label = petname when pinned, else the raw
  anchor). No Share entry; `open_doc` navigation opens the editor.
- `crates/galvanized-nsh/src/keyhive.rs:283` `add_member(member_hex,
  doc_hex, power)`, `299` `revoke_member`, `310` `access_for_doc`,
  `328` `revoke_member_everywhere`.
- `crates/galvanized-nsh/src/ui/mod.rs:64-92` — `recompute_can_edit`,
  the existing per-doc `access_for_doc`-in-effect pattern to copy.
- Directory of paired contacts: `crates/galvanized-nsh/src/directory.rs:56-66`
  (`ContactRecord`: `identity_hex`, `ticket`, `display_name`,
  `petname`, private metadata) — the share list is this roster.
- The contacts-exchange demo grants every paired contact nothing by
  default post-pairing beyond the bilateral Admin of the two-peer
  dial test (`dial_flow_two_peer_gate_admits`, `sync.rs:2232+`);
  there is no per-doc grant UI behind it.

## Proposal

1. **Entry point.** The open-document screen gains a **[Share]**
   action next to the document title, opening a share view for that
   doc id.
2. **Share view.** Rows for every record in the directory doc, in the
   address-book row shape: petname → display name → short key on the
   left; a picker over `None / Relay / Read / Edit / Admin` pre-filled
   from `access_for_doc`; **Save** applies the diff — `add_member`
   for changed/new grants, `revoke_member` for rows dropped to None.
   The self row is fixed Admin. **Admin-gated (ruled 2026-12-11):**
   the surface renders only when the viewer holds Admin on the doc;
   non-admins see Share disabled/hidden.
3. **Save mechanics.** One async task applies the grants, surfaces
   per-row failures on `error_msg`, and re-seals the vault snapshot
   afterwards (`spawn_vault_snapshot`, `lib.rs:218`) — minting
   membership rotates document keys (CGKA ops), which
   `documents_view` already snapshots after creation
   (`ui/mod.rs:1687-1693`). **A grant saved while the peer is offline
   takes effect on their next connect** via SUK event propagation
   (002/005) — say that honestly in the UI; 006's invite is the
   active path.
   > **Updated by 006's ruled one-frame flow (Nick, 2026-12-11):**
   > save performs the whole share per row — `add_member` commits at
   > save and a single request frame (carrying the doc anchor) goes
   > out; B's accept, on its side, adds the anchor to its local store
   > to sync. A's rows show `shared` + `pending (unreachable)`
   > locally; no accept/decline back-channel in v1 (006 default,
   > pending Nick's confirm in its design questions).
4. **Reuse only.** Directory reads, power labels, error surfacing,
   the `recompute_can_edit` effect pattern; no new protocol in this
   ticket (006 is where the wire work lives).

## Rulings (Nick, 2026-12-11, in chat)

1. **Who may share — ruled: only Admins.** An Edit user cannot pass
   Edit to another user (they have no grant power without Admin); same
   for Read. Share renders only for Admins — self-access resolved
   through the landed `recompute_can_edit` effect pattern
   (`ui/mod.rs:64-92`); non-admins see the disabled/hidden surface.
2. **Offline semantics — ruled: "takes effect on their next connect"
   stands as the copy, and rows must update live when that connection
   happens** — a `pending (unreachable)` row flips to `shared` when
   the request frame actually delivers on a later dial, fed by the
   connection-state channels 003/003 item B landed (no back-channel
   implied).
3. **Public access — ruled out of scope** (the earlier flagged
   separate decision from 002/009).
4. Contact-page removal stays `revoke_member_everywhere` (`keyhive.rs:
   328`) — untouched by this view.
5. **Pending-delivery state — ruled: tracked in directory fields**
   (Nick, 2026-12-11): a pending-shares field on the contact's
   `ContactRecord` (INFERRED shape, schema bump v4 → v5) holds that
   contact's undelivered share requests — one entry per request
   `{invite_id, doc anchor (hex), access}`; the 003/009 dial sweep
   delivers them and clears the entry on success. Rides the landed
   directory-doc plumbing (sealed keyhive doc, synced,
   re-materialized at boot).
6. **Save shape — ruled: model A, one Save applying the per-row
   diff** (Nick, 2026-12-11). Pickers edit freely over a dirty
   state; **Save** re-reads `access_for_doc`, then applies the diff
   as a sequence of per-row `add_member`/`revoke_member` plus the
   006 request frames, and re-seals the vault snapshot once. Ground
   rule both options shared: one commit per changed row = a
   membership/keymint write + (for grants) the wire frame + the
   re-seal — a real network/key event, and revocation stops only
   *future* sync/decrypt (002/005-006). Worked example (doc Z;
   Alice=Edit, Brooke=None, Casey=None; flick Alice→Read,
   Brooke→Edit, Casey→Admin, then reconsider Casey→None): model A's
   flicks are inert until Save — closing without saving (the
   "discard changes?" guard) changes nothing; Save applies all
   three deltas in one pass with one keymint cycle + one re-seal,
   frames out together. Model B (commit-per-row) declined: it
   commits Casey's revoke at the mis-flick (undo = fresh grant +
   another rotation + revoked→re-granted churn on their side) and a
   slip on the self row self-revokes Admin instantly, potentially
   locking the view being edited. Mitigations A needs: an
   unsaved-changes indicator + close-without-saving guard, and the
   commit-time access re-read so a stale diff never clobbers a
   concurrent change by another admin. Honest tradeoff accepted:
   model B would have been snappier for the single-change case
   (flick, done); the extra Save press buys the safety/per-save-cost
   win.

## Design questions for Nick

None open — all ruled in chat 2026-12-11 (see Rulings; the
save-shape elaboration and worked example are recorded there).

## Verification

- `cargo fmt`, `cargo clippy -p galvanized-nsh`,
  `cargo test -p galvanized-nsh` (grant-diff application logic beside
  the existing member tests in `keyhive.rs`).
- Headless: extend the two-peer dial-test shape — A shares doc X to
  paired B at Edit; B's hive shows the grant via event sync; B writes
  and A sees the edit; A downgrades to Read; B's write path refuses
  (002/006 editor guard).
- Runtime: two-peer GUI smoke of the Share view; light/dark
  screenshots (arc 003 rule).
