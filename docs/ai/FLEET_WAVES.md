# Fleet waves — live implementation plan

**Standing:** Active — this is the working plan for the agent fleet working the
open tickets in `tickets/002-subduction-keyhive-exploration` and
`tickets/003-nsh-ui-flows`. **Maintained in place** (edited, not appended);
updated in the same edit as each landing note or gate answer; trimmed to
landing notes when the fleet completes.

> **Resume protocol (fresh session).** Boot per [`AGENTS.md`](../../AGENTS.md)
> → read [`memory/STATE.md`](memory/STATE.md) (its "Fleet waves"
> section points here) → this file → per the [`/flow`
> skill](../../.agents/skills/flow/SKILL.md): name yourself from the ticket kebab
> name, claim `worktrees/<name>/`, work there only, `jj describe`/`commit`
> progress, auto-harvest at task end. Coordination artifacts (tickets, memory)
> are Nick's to edit; request updates through him.

## Current wave view

| Group | Agent name | Tickets | Primary territory | Wave | Gate | Status |
|---|---|---|---|---|---|---|
| A | `vault-ceremony` | 002/011 → 002/012 | `galvanized-vault` + vault/Settings UI | 1 | — | not started |
| B | `iroh-bandwidth-telemetry` | 002/010, then 002/008 remainder | `sync.rs`, `contacts.rs`, new tracker module, contacts-pages UI | 1 | — | not started |
| C | `share-flow` | 003/005 → 003/006 → 003/007 | new shares module, `lib.rs`, `directory.rs`, Documents tab | 1 | — | not started |
| D | `doc-naming` | 003/008 | `onomancy.rs` bindings + Documents tab | 2 | G2 | not started |
| E | `redial-cadence` | 003/009 + 003/003 hover popups | `lib.rs` boot sweep + Connections UI | 2 | G3 (hover popups: none) | not started |
| ~~F~~ | `gossip-discovery` | 003/004 | — | — | — | **Tabled** (Nick, 2026-12-11; see Logs) |

Wave 1 = three parallel agents, zero gates. Wave 2 launches per gate answers;
F removed from scope.

## Group briefs

### A · `vault-ceremony` — 002/011 (change password) → 002/012 (recovery)

Sequence within one workspace; 012 composes 011's re-seal.

- **Territory:** `crates/galvanized-vault/` wholesale (`vault.rs`,
  `crypto.rs`, plus a new recovery module); vault create/unlock screens +
  Settings tab in `crates/galvanized-nsh/src/ui/mod.rs`.
- **011 work (ruled 2026-12-11):** `Vault::change_password(&self, vault_id,
  current, new) -> Result<UnlockedVault, _>` — open with `current`
  (`WrongPassword` on miss), decode, **fresh salt per change** (ruled), seal
  under new, `UPDATE` the row in a sqlite transaction so a crash never leaves
  the row unreadable by either password; **return a new migrated
  `UnlockedVault`** (ruled) and the UI swaps its `vault_session` atomically.
  Settings → "Change password": confirm-current / new / confirm-new, the
  create screen's two-field + reveal idiom; strength prompt deferred (ruled).
  Extend the `boot_after_unlock` restart-test shape: change → snapshot →
  reopen with new password (old fails).
- **012 work (ruled 2026-12-11):** in-row dual seal — second
  `(salt2, nonce2, ciphertext2)` pair co-sealed by every `store_snapshot`
  (recovery seal key derived once per unlock, cached beside the session key,
  zeroized on drop); exported kit = versioned self-sufficient JSON enveloping
  the **full `VaultPayload`** (in-band Argon2id params, fresh salt, GCM-SIV
  nonce, AAD = version string, `created_at`, verifying key + fingerprint
  display); phrase = random-rendered, never user-chosen, ≥6-word entropy
  floor (7–8 rendered), canonical form, reject non-canonical input; minting
  and rotation are password-gated; creation ceremony (shown once, copy/export,
  confirmation gate; "skip — password-only" opt-out) + Settings retro-fit
  wizard; unlock-screen "Forgot password?" restore (only when a second seal
  exists) → phrase + kit-or-row → verifying-key check → new password → fresh
  row + fresh salt → boot re-materializes special docs. Password change is
  orthogonal to recovery (re-seals only the primary seal; kits stay valid).
  **Implementation-time check:** stale-archive CGKA semantics in
  `keyhive_core` before the restore UI lands — if stale kits are unsafe,
  restore warns rather than silently proceeding.
- **Verify:** vault-crate round-trips (old pw → `WrongPassword`, new opens,
  payload byte-equality; snapshot after change requires new pw; refused
  change leaves row untouched); orthogonality (after 011 change, phrase seal
  + kits still open; dual seal current again on next snapshot); restore
  rejects tampered version/AAD and verifying-key mismatch; forgotten-password
  restart test (row-second-seal + kit-file variants); UI smoke + light/dark
  screenshots.

### B · `iroh-bandwidth-telemetry` — 002/010, then 002/008 remainder

- **Territory:** `crates/galvanized-nsh/src/sync.rs` (the four dial/accept
  sites), `contacts.rs` (exchange dial), a new tracker module in
  `galvanized-nsh`, contact-page/Connections readout rows in `ui/mod.rs`.
  With F tabled, `sync.rs` is B's alone.
- **010 work (all questions ruled 2026-12-10):** `ConnTracker` registry of
  live `Connection` clones keyed (remote `EndpointId`, ALPN), fed from the
  four sites, entries dropped on `closed()`; 1 s sampler (ruled) polling
  `stats()`, diffing → per-(peer, ALPN) rates + cumulative wire totals; RTT
  from `PathStats.rtt`, direct vs relay shown separately; 60-sample ring per
  contact (ruled) for the sparkline; snapshot parallel to the existing
  `connected_peers` bookkeeping. Readout: per-contact rows on the existing
  contacts pages — rate + totals + latency line, per-ALPN breakdown
  available; no dedicated tab (ruled). Debug cross-check: tracker totals ≤
  `Endpoint::metrics().socket` counters. Free extras where trivial
  (`bandwidth_estimate`, MTU, `cwnd`, `lost`). Scope galvanized-nsh only
  (ruled); no new deps; strictly on-device — no off-device export is a
  separate security-shaped decision, not this ticket.
- **008 remainder:** Q2 compact cadence — `with_archive_threshold` +
  periodic `compact` wired beside `ingest_from_storage` in the keyhive
  ingestion path; headless scaffolding for the multi-peer restart smoke.
  The runtime smoke itself (per-peer dirs `--peer <label>` /
  `GALVANIZED_PEER`, crash-kill variant, relay-peer restart) is Nick's.
- **Verify:** tracker tests (register → sample → diff → close-drop; invariant
  vs `SocketMetrics`); headless two-endpoint smoke (serving side nonzero
  `udp_rx.bytes` on the right (peer, ALPN) key; dialing side nonzero
  `udp_tx.bytes`); runtime: readout concentrates on the subduction-ALPN row
  after a typed change + refetch, numbers spot-checked against OS traffic,
  latency line live; off-device audit (diff introduces no send/upload calls);
  light/dark screenshots of the rows.

### C · `share-flow` — 003/005 (view) → 003/006 (protocol) → 003/007 (inbox)

One sequential chain in one workspace; 006 depends on 005, 007 on 006.

- **Territory:** new share-protocol module in `galvanized-nsh` (ALPN
  `b"galvanized/shares/0"` — proposed, non-blocking), `keyhive.rs` (reuse
  `add_member` / `revoke_member` / `access_for_doc` /
  `revoke_member_everywhere` — no new API), `lib.rs` (accept/drain wiring;
  new inbox sealed keyhive doc via `ensure_special_documents`; route the
  contacts `InviteRequest` drain through the inbox so first-sighting invites
  are never lost), `directory.rs` (pending-shares field, schema v4 → v5),
  `ui/mod.rs` Documents tab (Share view) + tab strip + notifications tab /
  inbox / archive views.
- **005 work (all ruled 2026-12-11):** [Share] next to the document title;
  **Admin-gated** (rendered only for Admins via the landed
  `recompute_can_edit` pattern; non-admins see it disabled/hidden); rows for
  every directory record — petname → display name → short key left, picker
  over `None / Relay / Read / Edit / Admin` prefilled from `access_for_doc`;
  self row fixed Admin; **save model A** (ruled): pickers edit freely over
  dirty state, one Save re-reads `access_for_doc` and applies the whole diff
  (per-row `add_member` / `revoke_member` + 006 request frames) with one
  commit per changed row (membership/keymint write + wire frame + one vault
  re-seal); unsaved-changes indicator + close-without-saving guard;
  commit-time re-read so a stale diff never clobbers a concurrent admin
  change. Offline copy (ruled): "takes effect on their next connect", rows
  update live when the connection lands (fed by the landed connection-state
  channels). Pending-delivery state lives in directory fields (ruled): a
  pending-shares field on the `ContactRecord` (schema v5) holds that
  contact's undelivered share requests `{invite_id, doc_anchor, access}`;
  the 003/009 dial sweep delivers and clears them.
- **006 work (ruled: one-frame flow, 2026-12-11):** ONE request frame
  sharer → recipient: `{version, invite_id, sharer_identity, doc_name,
  doc_anchor, access_granted, timestamp}`, signed by the vault-payload
  signing key; recipient verifies against the directory record and **refuses
  an unknown identity without registering anything**; `invite_id` is for
  idempotency (re-delivery duplicates neither an inbox record nor a hold).
  `add_member` commits at request-save (grantees passively receive via SUK
  event sync when connected); the consent gate rides the `InviteRequest`
  drain/alert path — with 007 the canonical landing is the inbox. Accept =
  recipient **adds the anchor to its local store** (the Documents tab fetch
  flow's registration path; fetch waits/retries until the grant
  authorizes) and syncs; decline = nothing (no record, no hold, no fetch).
  No v1 back-channel (ruled): A's rows show `shared` / `pending
  (unreachable)` from local delivery bookkeeping. Privacy posture (ruled
  via chat): independent protocol, signed frames + directory verification,
  point-to-point. The frame carries **no doc name** (G1, ruled 2026-12-11: anchor only; the
  recipient names their own held copy).
- **007 work (all ruled 2026-12-11):** inbox record `{id, kind, payload,
  arrived_at, read, status}` — `kind` a data-driven string-tag enum
  (starts: share-invite); **storage: sealed keyhive doc** (the directory-doc
  precedent — owner-owned, synced, re-materialized at boot); **retention:
  durable until explicit delete — no auto-trim**; states Unread (visible,
  newest first) → Read (hidden; dedicated archive view) → Deleted (only
  exit); acting on a record (share-invite accept/decline, contact invite)
  marks it read and keeps the outcome in its status; alerts still fire
  (both — record outlives the dialog, closing the missed-alert race); a
  notifications tab with an unread badge joins the landed `Tab`
  { Contacts, Documents, Settings } split.
- **Verify:** grant-diff application tests beside the member tests in
  `keyhive.rs`; frame unit tests (round-trip, forged-signature rejection,
  unknown-identity rejection, timestamp staleness, `invite_id` idempotency);
  headless e2e in the `dial_flow_two_peer_gate_admits` shape: A shares
  (grant committed, frame sent) → B accepts → B's store holds the anchor →
  content materializes via the authorized fetch; decline → nothing; forged
  third-party request → refused; inbox: record round-trip, unread counting,
  state machine, archive filtering, restart survival (special-doc sweep +
  reseal); runtime two-peer GUI smokes incl. deferred accept across a
  restart; light/dark screenshots.

### D · `doc-naming` — 003/008 (re-ruled: Onomancy petnames)

- **Territory:** `onomancy.rs` (`NameStoreBinding::pin`/`unpin` — existing),
  Documents tab creation + labels + rename in `ui/mod.rs`; the Petnames
  section keeps its document-edge role.
- **Gate:** G1 (share-frame name field) + G2 (name required at creation).
- **Work (per the 2026-12-11 re-rule):** "Generate Document" opens a prompt
  (name field + Create + Cancel); Create runs the existing two-phase mint,
  then **pins the name via `NameStoreBinding::pin(<name>, doc_anchor)`**.
  Labels already read namestore edges (landed behavior) — the ticket's
  remaining delta is prompt + pin + rename. Renaming = pin the anchor at
  the new path and unpin the previous edge (replace-on-assign semantics,
  as ruled for contact petnames). Unnamed docs fall back to the anchor
  with an "unnamed" hint. The row keeps a copy-anchor affordance
  (fetch-by-anchor, the share frame). Dissolved: duplicate names and
  recipient alias (per-observer naming is native).
- **Verify:** pin-at-creation unit test (edge lands in namestore, row label
  updates live), rename round trip (old edge unpinned, new label live),
  unnamed fallback; headless `boot_after_unlock` shape (created doc + its
  petname edge survive reopen); runtime create → row shows petname, rename;
  light/dark screenshots.

### E · `redial-cadence` — 003/009 + the hover-popups remainder of 003/003

- **Territory:** `lib.rs` (`spawn_session_boot` — the periodic sweep
  inside the session runtime; dies with the session), `ui/mod.rs`
  Connections section (dial button) + address-book rows (hover cards).
- **Gate:** G3 for the redial slice; hover popups are startable now.
- **Redial work (three questions open — G3):** periodic task beside the
  boot redial: every interval (proposed 60 s ± jitter), sweep the directory
  for contacts with a stored ticket and no live connection (status bridge /
  `connected_peers`) and dial through `spawn_dial_and_bookkeep` (the boot
  sweep's exact body — zero new bookkeeping); failed dials stay in the
  loop, no backoff; a "Dial all" / "Connect now" button on the Connections
  view runs one sweep immediately; per-contact [Redial] stays. Honest note
  (recorded): periodic dialing tells paired peers you are online — the same
  visibility the boot redial already has. With 003/004 tabled, the
  unreachable-contact story is the ticket exchange alone, so the
  "exchange tickets again" copy question gains weight.
- **Hover popups:** port the ruled hover-card pattern (003/002 mechanics
  item 8: name as a `hover_card()` trigger showing truncated full key +
  live connection status) onto the re-homed address-book rows — **verified
  absent from `ui/mod.rs` today**; `nsh-base` 0.5.1 `HoverCard`; consider
  re-adding the yto-era headless probe-test shape
  (`tests/hover_card_probe.rs` pattern). Per-row shared-docs count stays
  omitted (the probe is page-scoped; rides 005's documents work).
- **Verify:** fmt/clippy/test `-p galvanized-nsh`; headless two-peer (B
  drops its connection mid-session; within one cadence A re-dials without
  input; the button forces an immediate sweep; contacts with no stored
  ticket never dialed); runtime connect/disconnect transitions matching the
  status bridge; screenshots.

## Shared-file hazard map

| File | Groups | Rule |
|---|---|---|
| `ui/mod.rs` | all five | Partitioned by region: vault screens/Settings (A), contact-page telemetry rows (B), Documents tab share/inbox/tab-strip (C), Documents tab naming (D), Connections/hover rows (E). Land + rebase between adjacent-region groups. |
| `lib.rs` | C, E | Different functions (special-docs wiring / boot sweep). Low risk; rebase when the first lands. |
| everything else | single-owner | `galvanized-vault` → A; `sync.rs` + `contacts.rs` → B; new shares module + `directory.rs` → C; `onomancy.rs` bindings → D. (Updated 2026-12-11: F's `sync.rs` splice and vault-payload field are gone with the tabling.) |

## Gates log

| Gate | Question | State |
|---|---|---|
| G1 | **Share-frame `doc_name` field** (003/006 ruling 4's premise was removed by the 003/008 re-rule): (a) sharer's petname rides the frame; (b) **recommended: drop the field** — anchor only, recipient names the held doc themselves (native petname semantics, minimal frame); (c) name as inbox display hint, never persisted. Filed as 003/008 design question 1. | **RESOLVED 2026-12-11 — Nick ruled "as you recommend": option (b), the frame carries the anchor only** (recorded on 003/006 as the superseding note on its ruling 4; 003/008's question 1 marked answered). | RESOLVED |
| G2 | **Name required at creation?** Confirm the prompt is mandatory (Create disabled until named) or skippable → unnamed doc. 003/008 design question 2. | OPEN |
| G3 | **003/009 cadence + placement + copy:** 60 s ± jitter fine/shorter; "Dial all" on the Connections view vs address book; reword the unreachable-contact copy ("exchange tickets again" now the only re-discovery story). | OPEN |
| G4 | **Pre-flight cargo-in-workspace check** (the only Wave-1 operational risk): the 2026-12-10 finding recorded in 003/004 + 003/006 says jj workspaces under `worktrees/` couldn't load the cargo workspace at all ["workspace-relative path deps resolve two levels above the repo root only from the default checkout"]. The current root `Cargo.toml` carries only git-pinned patch entries, so the original cause may be gone — re-verify, don't assume. Test: one scratch jj workspace → `cargo check -p galvanized-nsh --lib`. Mutates shared jj state → needs Nick's explicit go. Fails → root-cause fix (build-config shaped, no shim) becomes a small unblock item for every group; passes → correct the finding in both tickets. **RESOLVED 2026-12-11 — Nick tested directly: `cargo check` runs from a worktree workspace; the 2026-12-10 finding is obsolete** (corrected in 003/004 + 003/006). | RESOLVED |

Resolved same-day (2026-12-11, recorded in tickets + arc INDEXes): 003/008
mechanism re-ruled to Onomancy petnames; 003/004 tabled (below).

## Verification & landing protocol (standing, applies to every group)

- Per-flow skill: each agent works only in `worktrees/<name>/`, runs
  `cargo fmt` / `cargo clippy` / `cargo test` for touched crates from its
  own workspace (`-p galvanized-vault` / `-p galvanized-nsh`), `jj
  describe`/`commit` progress as units complete, auto-harvests learnings
  at task end, and never pushes.
- Two-peer headless tests ride the `#[ignore]`-gated real-relay shape
  (`dial_flow_two_peer_gate_admits`, `sync.rs`) and are run explicitly.
- Landing is Nick's alone. After each landing: Nick's runtime smoke +
  light/dark screenshots per the arc rules; ticket + arc-INDEX status
  updates ride through Nick (the main session does them on request).
- Honesty bar per `AGENTS.md`: state EXECUTED vs RELAYED; never claim
  green not seen; every failure produces a visible artifact.

## Not planned (by ruling or nature) — don't assign agents

- **002/004 → `003/004` (gossip discovery)** — TABLED 2026-12-11, Nick:
  "I'm going to consider the 'contact-gossip-discovery' ticket as tabled,
  because I was imagining the libp2p DHT style gossip in order for that to
  work. Might revisit later." The same-day research finding (recorded in
  the ticket's status header; docs-verified for `iroh` 1.5.0 /
  `iroh-gossip` 0.103.0): iroh has **no libp2p-style peer-assisted
  bootstrap** — no DHT, peer routing, or peer-exchange; reachability comes
  from relay servers + DNS/pkarr address lookup, and iroh-gossip requires
  **out-of-band bootstrap EndpointIds** to join a topic (peers support
  each other only inside a joined topic). The ruled design (strategy (a),
  modular bootstrap trait) stays on record in the ticket for revisit.
- **002/002 (Onomancy investigation)** — DRAFT, blocked: Nick. If ever
  unblocked: a read-only agent reading the `onomancy` workspace, zero file
  conflict, produces a briefing/decision frame.
- **002/009 (UX & domain-model brainstorm)** — awaits Nick's rulings on its
  eight open questions.
- **003/001 (domain model + user flows)** — the arc's design contract; no
  direct work.
- **003/002 (contact full page)** — agent work already landed via 003/003;
  only Nick's two-peer hand verification remains.

**Nick-side runtime queue (after landings):** GUI smokes + light/dark
screenshots per group; 002/008's multi-peer restart/kill/relay smoke; the
003/003 GUI verification (rides E's hover popups landing).

## Logs

- **2026-12-11 — plan filed.** Drafted in session by the main session from a
  full read of the open tickets in both arcs, grounded in the tree
  (`crates/galvanized-nsh`, `galvanized-vault`, `galvanized-store`), then
  revised twice before filing: 003/008 re-ruled to Onomancy petnames
  (ticket rewritten + INDEX synced); 003/004 tabled and removed from the
  plan (ticket status header carries the ruling + the iroh research
  finding). Wave 1 not started.
  - **2026-12-11 — gates G1 + G4 resolved.** G4: Nick ran `cargo check`
    from a jj worktree worktree successfully — the 2026-12-10
    no-cargo-in-workspaces finding is obsolete (corrected in 003/004 +
    003/006). G1: ruled "as recommended" — the share frame drops the
    `doc_name` field (anchor only; the recipient names their own held
    copy); recorded on 003/006 + 003/008. Wave 1 fully unblocked;
    not started.
