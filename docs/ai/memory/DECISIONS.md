# DECISIONS

Nick's ratified rulings, verbatim where possible. **Append at the true tail.**
Later entries supersede earlier. Read the tail first.

> Everything below is `INFERRED from README` — distilled from the dev log, not
> quoted from chat. Each is marked as such until Nick confirms in conversation,
> at which point it becomes `RATIFIED` with the quote. Treat the `INFERRED`
> entries as the best reading of recorded intent, not as binding policy Nick
> has personally ratified to an agent.

---

## 2026-01-28 — INFERRED from README
Project vision: a local-first, peer-to-peer, pro-freedom/pro-sovereignty
application platform. Data ownership, privacy, and anonymity are first-class.
(README "Project Vision and Values".)

## 2026-02-14 — INFERRED from README
Namespace-as-filesystem-root / subspace-as-user mental model:
`/<namespace>/<subspace>/` with conventions like `/apps/<app_key>` and `/tags/`.
Capabilities via Meadowcap. (README 2026-02-14.)

## 2026-02-15 — INFERRED from README
Object/feed UI principle: the app is feeds of objects; an app defines a data
type + a render function and shows up in feeds. Objects are first-class in the
UI. (README 2026-02-15.)

## 2026-02-24 — INFERRED from README
`Rust-only` commitment: no C-style bridge; Rust's types/traits are the
composition substrate. (README 2026-02-24, "Project vision (continued)".)

## 2026-03-12 — INFERRED from README
UI module layout convention: `components/` (reusable `RenderOnce`),
`scenes/` (higher-level `Render` views), `state/` (domain Entities),
`willow/` (data-access DSL). (README 2026-03-02.)

## 2026-04-14 — INFERRED from README
Renamed the project **Tagged → Galvanized**. New icon, new intro, TOC with
jump links. (README 2026-04-14.)

## 2026-04-14 — INFERRED from README
Blanket-impl plugin composition is possible: `impl<P: PineapplePlugin>
PineappleSlicesPlugin for &mut App` — checked, it works — but "I have not yet
seen any case where this is needed." Don't reach for it without reason.
(README 2026-04-14.)

## 2026-05-04 — INFERRED from README
Vault approach: capsec with custom permissions to represent the capability to
unlock secrets; requesting a capability prompts an unlock popup if locked.
All Space/Profile operations must go through the vault and be generalizable to
other kinds of secrets. (README 2026-05-04.)

## 2026-05-19 — INFERRED from README
`VaultActor` is the capability manager / gatekeeper. On unlock it yields a
timed, scoped, revocable capability. Locking revokes all capabilities.
Locking timeout is defense-in-depth: capability *and* in-memory representation
both expire. (README 2026-05-19.)

## 2026-05-28 — INFERRED from README
Domain model: a Profile is represented by **one Vault** that stores **0-to-many
subspaces and 0-to-many namespaces**. A Subspace is one "persona". One Profile
↔ the human + password; many Subspaces = many personas. (README 2026-05-28.)

## 2026-06-21 — INFERRED from README
**"User" is dropped as a domain term; "Vault" replaces it.** A Vault is the
first top-level item a user creates (the thing with the password) and
*contains* Profiles and Spaces. (README 2026-06-21.)

## 2026-06-28 — INFERRED from README
Each Profile has a semi-special **Home Space** (where Contacts, Endpoints,
Capabilities live). By convention a Profile always has access to the Full Area
of its own Home Space. (README 2026-06-28.)

## 2026-07-11 — INFERRED from README
Need a parallel between capabilities-as-signed-objects and type-level
capabilities. Profile Home Spaces get an encrypted vault by default.
In-Willow-FS vault ≠ top-level master-password vault. CRDT sync should verify
capabilities before agreeing to sync with a peer (may need samod-core).
(README 2026-07-11.)

## 2026-07-29 — INFERRED from README
**Moving Galvanized off Zed.** It is now its own independent application built
on gpui-component, no longer a plugin inside the Zed editor. In-repo minimal
Workspace reproduction (`galvanized-core`). Recreating Zed's Panes (tabbed,
splittable) is the current arc. Port Zed-UI components to gpui-component
equivalents; `ActiveTheme` must come from gpui-component (Zed's panics on the
missing global). (README 2026-07-29.)

---

## 2026-07-30 — RATIFIED
Dropped the `./script/clippy` line from the Rust/GPUI coding core. Nick's
ruling (chat, 2026-07-30): "drop the suggestion about ./script/clippy, that
is left over from a direct copy/paste from zed and we don't need it."
Galvanized has no `script/` dir; use `cargo clippy` directly. The line was
inherited verbatim from Zed's `.rules`; same session also moved the whole
Rust+GPUI core from repo-root `.rules` into `docs/ai/RUST_GPUI.md` (`.rules` is
now a pointer to `AGENTS.md`). Resolves the former "Stale `./script/clippy`"
open question.

<!-- Append new rulings below this line, at the true tail. Mark RATIFIED with
     a quote, or PROPOSED/INFERRED until confirmed. -->

## 2026-11-10 — RATIFIED (Q1–Q3, Q5–Q8 of ticket 003)
Nick's rulings (chat, 2026-11-10) on the Iroh `ProtocolHandler`
implementation investigation (ticket `002-subduction-keyhive-exploration/003`):

1. **Crate layout — repurpose `galvanized-sync`.** Nick: "Repurpose
galvanized-sync, yes." It becomes the Subduction/Keyhive integration crate.
2. **Dependency source — crates.io + `[patch]`.** Nick: "Use a crates.io
patch, yes." Depend on `subduction_*`/`keyhive_*` from crates.io; add a
`[patch.crates-io]` redirecting `iroh` to Nick's fork (subject to Probe A
passing).
3. **ALPN — reuse `subduction/0`.** Nick: "Sure, reuse the ALPN." Interop
with the upstream Subduction ecosystem is in.
5. **Signer — `MemorySigner` placeholder, easy to replace.** Nick:
"MemorySigner is fine as long as it's easy to replace later." Must be
behind a trait seam so a vault-backed signer drops in later.
6. **Storage — `MemoryStorage`, easy to replace.** Nick: "MemoryStorage
for now is fine as long as it's easy to replace later." Same trait-seam
discipline.
7. **Runtime — option (b).** Nick: "Let's go with B." Bypass
`subduction_tokio`; `galvanized-sync` uses `SubductionBuilder` directly with a
~3-line custom `Spawner` capturing the `P2p` actor's existing tokio handle, and
a `CancellationToken` tied to the actor's `ShutdownManager`. Keeps
`galvanized-sync` deps minimal (`subduction_core` + `subduction_iroh`, not
`subduction_tokio`). Verified in ticket 003 §"Q7 in detail":
`subduction_tokio::Tasks` captures `Handle::current()` and spawns via the
stored handle, so the custom spawner mirrors that exactly.
8. **Scope — transport-only.** Nick: "Transport-only for now is fine."
Keyhive policy (ticket 001) and Onomancy (ticket 002) are follow-ons.

4. **Gating — permissive connect, document-level privacy.** Nick
(chat, 2026-11-10): "Consider all decisions/rulings before we started on
the Subduction path to be less-than-absolute. We can follow the basic
patterns set by Subduction/Keyhive, they're the experts. In that spirit, the
permissive connect is now fine, it's at the document level that we'll now be
exercising privacy."

This is a **meta-ruling**: prior arc `001` rulings (deny-by-default, no
ungated path, public-as-granted-exception) are softened from "absolute" to
"guidance we may revise to match Subduction/Keyhive's expert design."
Subduction's model — permissive `ConnectionPolicy::authorize_connect` (any
valid ed25519 key, for onboarding) + document-level `StoragePolicy`
(`authorize_fetch`/`authorize_put` requiring Relay/Edit) — is adopted as
Galvanized's own, not as a compromise. Privacy is exercised at the document
gate, not the connection gate.

For the first deliverable (ticket 003): permissive connect + a deny-all
`StoragePolicy` (refuse all fetch/put until a real `SubductionKeyhive` policy
is installed). Rationale is now "following Subduction's patterns" rather than
"holding arc 001's line." The deny-all storage policy is still the right
first step — transport works, nothing syncs — but the *stance* is
Subduction-native, not a deviation.

Q7 (runtime) was also asked-for-detail; detail written in ticket 003 §"Q7 in
detail" and verified against `subduction_tokio/src/tasks.rs`.

## 2026-11-10 — RATIFIED
**Adopt the Automerge / Autosurgeon / Subduction / Keyhive / Onomancy stack
as Galvanized's sync + auth + naming substrate.** Nick's ruling (chat,
2026-11-10): "starting with this jj revision, consider it decided that we'll
be using Automerge/Autosurgeon/Subduction/Keyhive/Onomancy to power
Galvanized." This **supersedes** the 2026-11-01 arc `001` ruling that
`galvanized-sync` would be built from scratch with samod as reference-only.
`galvanized-sync` is repurposed (or replaced) as the Subduction/Keyhive
integration layer; the from-scratch sans-IO engine body never landed, so there
is no sunk code to remove. First implementation step (Nick, same thread):
implement an Iroh `ProtocolHandler` that drives Subduction over the existing
`plugin-p2p` `Endpoint`, using `subduction_iroh` as inspiration — build on
top of it cleanly if possible, otherwise build on the same building blocks as a
new implementation. Investigation + decision list: ticket
`002-subduction-keyhive-exploration/003`. Willow's role as the data substrate
is now in question (ticket 001 §"Willow vs Sedimentree"); the `plugin-willow`
`MemoryStore` stays until a migration plan is decided.

## 2026-07-30 — RATIFIED
**Don't run clippy unless Nick specifically asks.** Nick's ruling (chat,
2026-07-30): "Add a directive to AI memory not to worry about clippy unless I
specifically ask."

This supersedes the "run `cargo fmt`, `cargo clippy`, and `cargo test`" step in
`AGENTS.md` ("Build, run, verify") and the equivalent in
`docs/ai/RUST_GPUI.md` for the clippy portion only — `cargo fmt` and `cargo test`
for touched crates still apply. Agents should not invoke `cargo clippy` (or
Zed's `./script/clippy`) as part of normal verification; only when Nick asks
for it explicitly. Warnings surfaced incidentally (e.g. from `cargo build`) can
be noted, but don't gate work on them.

## 2026-11-01 — RATIFIED
**`galvanized-sync` is a new, from-scratch crate; samod is reference-only.**
Nick's ruling (chat, 2026-11-01, across the `001-willow-automerge-sync` arc):
the automerge sync engine is built from scratch as a new crate
`galvanized-sync` in this repo, with Willow identity and deny-by-default
capability gating baked in. `samod`/`samod-core` are a reference implementation
we are inspired by (sans-IO actor shape, codec ideas), **not a dependency and
not a compatibility target**. No `automerge-repo`/JS interop is preserved.
Privacy is the primary case; public sharing is a granted exception (a kind of
capability), never the default. Every sync requires positive proof of a valid
signed capability; there is no ungated path. This **supersedes** the earlier
"extend samod-core with trait seams to preserve JS interop" direction.

The `001` ticket's crate-layout rulings (Nick, chat, 2026-11-01):
- "One crate is fine" — `galvanized-sync` ships the sans-IO actor core and the
  built-in Willow authenticator/validator in a single crate.
- "Concrete is fine" — `PeerIdentity` carries a concrete `SubspaceId` +
  `Vec<AutomergeSyncCapability>` (no opaque payload).
- "Single crate is fine" — one crate with sans-IO actors + a thin async façade
  (no `galvanized-sync-core` + tokio wrapper split).

Full arc: `docs/ai/tickets/001-willow-automerge-sync/` (INDEX, SPEC,
BRAINSTORM, tickets 001–008).

## 2026-11-28 — RATIFIED (ticket 005, Q1–Q5)
Nick's rulings (chat, 2026-11-28) on the SUK keyhive-event sync ticket
(`002-subduction-keyhive-exploration/_closed/005-suk-keyhive-event-sync.md`), each
quoted verbatim:

1. **Dependency sourcing — path deps.** "Go with A, path deps." The
   subduction crates (`subduction_core`, `subduction_iroh`,
   `subduction_crypto`, `subduction_keyhive`, `sedimentree_core`) are
   path deps into `../inkandswitch/subduction/*`, matching the existing
   keyhive path-dep precedent. Ticket 003 Probe A discipline applies:
   re-probe `subduction_iroh 0.14` against the `[patch.crates-io]` iroh fork.
2. **Adopt upstream policy wholesale.** "Go with A." Fetch ≥ `Relay`;
   put = **requestor** ≥ `Relay` (`389da7f` semantics), no author check at
   the transport gate — authorship enforcement moves to read-time
   materialization. This deliberately relaxes the former
   `Edit｜Admin`-per-requestor `KeyhivePolicy` gate. Connect stays permissive.
3. **Content ref — adopt `ChangeId`.** "Go with A." Galvanized's
   `Hive`/keyhive type params switch to upstream's `ChangeId`
   (sedimentree commit id) to reuse `SendableRuntimeKeyhive`-shaped
   concrete types.
4. **Keyhive storage — MemoryKeyhiveStorage behind the seam.** "Go with A."
   Prototype-grade in-memory event store now, wired behind the same
   replace-later seam discipline as `MemorySigner`/`MemoryStorage`;
   persistence is a follow-on (vault-adjacent, separately shape-shaped).
5. **Sync timing — periodic + retry now, push-on-grant later.** "As
   recommended, A now, B later." (a) Periodic SUK sync/cache-refresh task
   + fetch retries with short backoff + gate-distinguishing messages now;
   (b) push-on-grant hook as a fast-follow.

These resolve ticket 005's decision list; the ticket moves DRAFT → REFINED
and implementation is authorized.

## 2026-11-28 — RATIFIED (ticket 006 mechanism, from 005's smoke run)
Nick's ruling (chat, 2026-11-28): "Let's go with Option 1" —
**Edit-gated read-time materialization + editor guard** for the
write-side access gap (Read peers could write; their edits synced).

Ratified shape:
- The transport put gate stays upstream semantics (requestor ≥ `Relay`; Q2-A
  ruling unchanged). Write enforcement happens when a replica **renders** a
  document: commits whose **author** holds < `Power::Edit` per the local hive
  (`access_for_doc(author, doc)`) are dropped at render, never rendered into
  content. Storage keeps everything (sedimentree only grows; replicas
  converge on the same filtered set because certificates are SUK-synced).
- The UI disables the document editor below `Edit` (a UX guard, explicitly
  not the enforcement).
- Two ratified-as-prototype caveats: (a) current sync publishes whole-
  document snapshots (one commit per publish), so a dropped commit drops a
  whole snapshot — proper per-change granularity is ticket 004's move to
  change-level commits; (b) revocation retention is simplified (a revoked
  author's whole history drops at render, vs upstream's `RetentionWatermark`).
- Implemented the same day in `galvanized-nsh` (ticket 006).

## 2026-11-28 — RATIFIED (git discipline, clarified)
Nick's ruling (chat, 2026-11-28): "I said to NEVER use mutating git
commands."

Clarified interpretation, superseding the agent's earlier carve-out reading
of "commit only when Nick asks" in `AGENTS.md`:

- **Agents never run mutating git commands** — `commit` included — even when
  an approved plan mentions committing. Propose the exact operation(s)
  (paths + message) and Nick executes them, or explicitly approves that
  specific command in that moment. Read-only git (`log`, `status`, `diff`,
  `show`, `reflog`) stays fine.
- Context: in 2026-11-28's session the agent ran three `git commit`s
  (`e002bd2a` render-filter tests, `b9cd89de` ticket 004 refresh,
  `97fed12d` memory updates) after Nick committed the window himself
  (`689c5bb`, `e4d99fa`, `39eb477`, `fc42488`). Nick called the violation;
  remedy was left to him (keep / `git reset HEAD~3` to unwind-keep /
  `git reset HEAD~2` to unwind the docs commits).
- One-line suggested commit messages remain part of each turn's final
  output (copy material only if Nick chooses to commit).

## 2026-11-28 — RATIFIED (ticket 007, Q1/Q2/Q5; Q3/Q4 elaborated)
Nick's rulings (chat, 2026-11-28), verbatim:

1. "Per-change as recommended" — Q1: E2EE seals **one block per automerge
   change** (per-change granularity; no doc-level snapshots).
2. "Confirm as recommended" — Q2: **`CommitId` remains the automerge change
   hash**; the ciphertext's own digest is separate (upstream content-ref
   semantics: refs name the plaintext version, are stable across
   re-encryption, and watermarks name sedimentree commits).
3. "Follow Automerge's security posture" — Q5: adopt the upstream
   documented posture — no retroactive revocation (pre-revocation
   ciphertext stays readable), ciphertext headers expose the change DAG but
   not content, `Read` members can encrypt, and **Edit enforcement stays
   with the transport gates + the 006 render filter** (no custom
   retro-re-key scheme). Interpretive note recorded: "Automerge's" = the
   upstream-documented posture.

Q3 (real content heads) and Q4 (CGKA reader availability) were answered
with "Please elaborate" / "Please define and give background" — elaborations
delivered in chat + ticket 007 (two-phase seeding: anchor-commit seed at
creation, `set_content_heads` per successful publish; CGKA = continuous
group key agreement à la TreeKEM/BeeKEM: signed Add/Update/Remove ops
forming a causal chain, invitations carrying wrapped group secrets so new
readers decrypt pre-join content, prekey+key-proof as the entry precondition
via contact cards, rotation at membership churn, enforcing
confidentiality/membership not Edit). **Nick confirmed both (chat,
2026-11-28): "Confirm Q3 and Q4." All five 007 decisions ruled;
implementation follows P0–P2.**

## 2026-11-28 — RATIFIED (ticket 008, Q1/Q2/Q4/Q5; Q3 direction ruled, refined design pending)
Nick's rulings (chat, 2026-11-28), verbatim:

1. "RedbStorage is good" — Q1: sedimentree blobs/commits/fragments persist
   in `subduction_redb_storage::RedbStorage` (atomic `save_batch`).
2. "Copy from CLI" — Q2: the SUK event store is the CLI's
   `FsKeyhiveStorage` pattern copied into `galvanized-nsh` (≈150 lines),
   with an archive threshold + periodic `compact` cadence.
3. Q3 (identity vault) — direction "A-lite sounds good", BUT Nick required
   a critical re-examination first: "step back and critically think about
   what the problem here is and what the best solution to it would be...
   Consider the design elements of plugin-vault, reshaped as 'a-lite'...
   Are there other solutions that might be easier or better? Write your
   thoughts in chat and the ticket." The exercise + refined design are in
   ticket 008 § "Q3 — the critical exercise" and were delivered in chat;
   **the refined vault design awaits Nick's confirmation.**
4. "As recommended: A" — Q4: startup doc materialization sweeps
   `Subduction::sedimentree_ids()` (no separate registry).
5. "Let's not cut corners, let's go with A and work out all the details of
   building apps on Onomancy" — Q5: the namestore (and contacts/
   connections records) become **real sealed Keyhive documents published
   through the sync path** (multi-device-ready), NOT local-only cutouts;
   the ticket carries the app-on-Onomancy design details (schema, restart
   loading, doc listing).

## 2026-12-05 — RATIFIED (ticket 003 item C: endpoint identity)
Nick's rulings (chat, 2026-12-05), verbatim:

1. "Let's do the work to persiste Iroh Endpoint IDs."
2. "We should think about an Endpoint ID like a phone number: it's an
   address by which somebody can be reached. At any time, somebody can get
   a new EndpointID, just like getting a new phone number. After that,
   they'll need to freshly make their connections again"
3. On the scoped decisions: "1) No need to automatically rotate the
   EndpointID, but make it a button in UI for the user to opt into rotating
   it when they'd like" (rotation is explicit-only — no auto-rotation;
   queued, applies at next launch), "2) Ok" (the contacts exchange becomes
   symmetric: the dialer's endpoint line now travels to the answering side,
   superseding the 2026-12-03 note that the answering side never receives a
   ticket), "3) Temporary UI on home is fine" (the rotate control lives on
   the current dashboard until D3's tabs land).

## 2026-12-05 — RATIFIED (ticket 003 item B: contacts port reconciliations,
first slice approved)
Nick's ruling (chat, 2026-12-05), verbatim: "Go ahead" — approving the
scoped reconciliations for porting 001/002's Contacts UI onto this tree:

1. **D1 → directory-record fields (option a)**: phone/email/notes live on
   `ContactRecord` (directory schema v4) — private by construction (the
   directory doc's CGKA group is the owner alone; never synced to peers),
   synced across the user's own devices.
2. **Contact petname = a record field** (row fallback: petname → display
   name → short key), dropping the `~/contacts/…` Onomancy pin for
   contacts — records carry no per-contact anchor. Onomancy pins remain
   for documents.
3. **D3 → three tabs (Contacts / Documents / Settings)** as ruled at
   `yto`; the first slice lands the status bridge + pressable rows on the
   current dashboard, re-homed under the tab split next.

## 2026-12-09 — RATIFIED (/ticket skill: filing discipline)
Nick's rulings (chat, 2026-12-09), verbatim, on the proposal to draft a
project-local `/ticket` agent skill (`.agents/skills/ticket/`) for
filing and maintaining [`docs/ai/tickets/`](../tickets/) work units:

1. "New-arc autonomy off" — the skill never creates new arc folders on
   its own; new arcs are propose-and-wait, always.
2. "Auto-invocation is on, but update the skill to say that it can
   detect and _ask_ whether an idea is a good candidate for a ticket, it
   should never write a ticket without first asking, unless I explicitly
   wrote `/ticket`" — in auto-detected runs the skill only assesses
   candidacy and asks with a filing proposal; nothing is written without
   Nick's go-ahead. An explicit `/ticket` run files directly.
3. "Declined status is fine" — `DECLINED` is a ticket status: kept on
   disk, struck through in the arc INDEX row, one line on why.

## 2026-12-09 — RATIFIED (/flow skill: concurrent-agent fleet workflow)
Nick's rulings (chat, 2026-12-09), verbatim, on the drafted fleet-workflow
skill [`../../../.agents/skills/flow/SKILL.md`](../../../.agents/skills/flow/SKILL.md)
(jj workspaces under `worktrees/`, index0 mailbox, CWD command rulebook):

1. "Keep" — skill lives at `.agents/skills/flow/SKILL.md` (directory form,
   matching Zed skill discovery), not the flat `flow.SKILL.md` he first
   named.
2. "Confirm" — the canonical mailbox is write-direct into the index0
   workspace's checkout (`worktrees/index0/.agents/inbox/`); own-worktree
   and root copies are never trusted.
3. "Bless, good idea" — per-sender message subdirectories
   (`.agents/inbox/<receiver>/<sender>/NNNN-…`) over flat numbering.
4. "Index agent may run `jj workspace add` to create new agent worktrees."
5. "Yes, patch that section" — AGENTS.md's Worktrees section now points at
   the `/flow` skill; its stale path (`…/nicholastmosher/worktrees/gzedX`,
   missing the repo segment, `workspace create` syntax) fixed in place.
6. "No fleet push, agents should never push. The index agent may decide to
   `git fetch` any remotes at any time" — pushing is Nick-only, always; the
   index agent's `git fetch` (CWD index0) is the sole network exception.
7. "Maybe a 1 hour cap on sleep intervals, can you do sub-minute sleeps?"
   — index-agent sleeps capped at one hour; sub-minute wakes are possible
   (fractional `sleep`), answered as: yes, sleep is an ordinary blocking
   terminal command, the real floor is turn cost.

## 2026-12-09 — RATIFIED (/flow skill: invocation + mutation ownership)
Two follow-up rulings (chat, 2026-12-09), verbatim:

1. "The invocation for the flow skill should expect to be called like
   `/flow agent0`, which is to be interpreted as 'I am assigned as agent0',
   also valid is `/flow index0` to spawn the index agent."
2. "Agents should only ever mutate their own work, such as rebasing a stack
   of revisions it's been working on onto main. But agents should avoid at
   all costs performing something like a destructive `jj rebase` that edits
   a revision under main, only I can do that."

## 2026-12-10 — RATIFIED (ticket 002/010: Iroh bandwidth telemetry)
Nick's rulings (chat, 2026-12-10), verbatim, on ticket 002/010's four
design questions (surface, numbers, cadence, scope), filed after the
docs-verified iroh 1.5.0 / noq 1.7.0 API investigation:

1. "Per-contact rows with rates + totals is fine. Do we get ping/latency
   times?" — surface: per-contact rows (no dedicated tab). Latency:
   answered yes — `noq::PathStats.rtt`, reachable per path via
   `Connection::paths()` / `Connection::rtt(path_id)` (direct vs relay
   separate); it is QUIC's continuously-updated estimate from real
   traffic, not an active echo ping (goes stale when idle). Active ping
   (`iroh-ping`, already a workspace dep) can be wired later if wanted.
2. "Wire-bytes per Connection or per ALPN is a good starting point
   (whichever is trivial)" — they coincide: `stats()` is per connection
   and the tracker keys each connection by ALPN.
3. "1s tick with 60 samples for a sparkline is great"
4. "Scope is galvanized-nsh only, confirmed"

## 2026-12-11 — RATIFIED (/flow skill: self-naming agents + workspace lifecycle)
Nick's rulings (chat, 2026-12-11), verbatim, amending the fleet workflow
([`../../../.agents/skills/flow/SKILL.md`](../../../.agents/skills/flow/SKILL.md),
re-edited accordingly the same day):

1. "When spawning a new agent, that agent should name itself after the task
   or ticket it's working on. Up to four words, lower-case kebab style."
2. "So flow no longer expects an agent name, the agent chooses its name."
3. "Agents may create new jj workspaces for their work on-demand. After the
   work is merged to main, agents may clean up dangling workspaces that are
   no longer used. Alternatively, agents may rename a workspace to be used
   for another task."

These supersede the 2026-12-09 invocation ruling ("called like
`/flow agent0`"), for workspaces: `/flow` is invoked bare and a `/flow`
agent's name comes from its task; names like `agent0` are grandfathered,
not spawnable labels. Implementation details verified against jj 0.47.1
source and recorded in the skill: `jj workspace rename` leaves jj's
recorded disk path on the old directory (hence the skill's
rename-then-`mv` recipe); `jj workspace remove` snapshots tracked
working-copy content into a commit before deleting rather than silently
destroying it, and refuses unsnapshotted (ignored-file) content —
`forget` + manual directory deletion is the documented fallback.

## 2026-12-11 — RATIFIED (knowledge base: docs/ai/knowledge/ + /harvest skill)
Nick's directives (chat, 2026-12-11), verbatim:

1. "I want to create a system for knowledge keeping."
2. "We should use `docs/ai/knowledge/` as a repository for knowledge about
   repositories, crates, projects, and tools we know about."
3. "Knowledge should track info about Galvanized itself as well as external
   tools and codebases."
4. "Please propose a charter for `knowledge/` and a `/harvest` skill that
   rolls up learnings from tickets and recent work into the knowledge
   base."

Filed the same day in response, marked **DRAFT pending Nick's review**:
the charter [`docs/ai/knowledge/README.md`](../knowledge/README.md), the
[`/harvest` skill](../../../.agents/skills/harvest/SKILL.md), and two seed
subjects (`jj/` workspace-lifecycle — verified this day against jj
0.47.1 source; `iroh/` telemetry facts relayed from ticket
`002-subduction-keyhive-exploration/010`, docs-verified 2026-12-10).
Ratified by these directives: the location, the scope (Galvanized +
external), and the `/harvest` rollout mechanism's existence. The charter's
specifics (subject/note format, edit discipline, harvest boundaries) and
its two design questions (other-repo scope; explicit-vs-auto trigger)
awaited Nick's review before the DRAFT banners came off. Same-day
follow-up rulings on the charter's two design questions, verbatim:

1. "1) Clarify" — on the other-repo-scope question: not yet a ruling; the
   question is re-asked in the charter with a concrete test (a fact enters
   the base when *a galvanized session needed it, verified it, and a
   future galvanized session will plausibly need it again*, with in/out
   examples) and awaits his answer before resolving.
2. "2) Enable auto-harvest for fleet work. Otherwise looks good" —
   end-of-task auto-harvest is enabled for fleet/flow sessions, and the
   charter + `/harvest` skill are ratified in everything else.

Implemented accordingly the same day: the charter's DRAFT banner replaced
by the ratification note (one pending question), a "Harvest runs — two
modes" section (fleet auto-harvest confined to notes + subject README
indexes + one log line, riding its workstream to main), the `/harvest`
skill's fleet mode and updated boundaries, a `/flow` loop step 5
(auto-harvest before landing) plus the `knowledge/` exception to the
coordination-artifacts rule, and AGENTS.md's knowledge section naming both
modes.

Resolution of the remaining scope ruling, verbatim (chat, 2026-12-11):
"Yes that works" — confirming the admission test (a fact enters the base
when *a galvanized session needed it, verified it, and a future
galvanized session will plausibly need it again*, with the in/out
examples). The charter is now fully ratified: its ratification banner came
out, the test was folded into "Scope (the admission test)" as normative
text, and both design questions were struck through in place.

## 2026-12-13 — RATIFIED (ticket 014: hexagonal architecture direction)
Nick's rulings (chat, 2026-12-13) on ticket
`002-subduction-keyhive-exploration/014` (*Hexagonal architecture for
Galvanized's p2p core — research + recommendation*) — his answers to the
ticket's four design questions, verbatim:

1. "Option B" — the substrate-below-the-domain option (Q1): sync and CRDT
 convergence keep running beneath the domain as a self-directed adapter
 (as Subduction effectively does today), surfacing *results* to the
 domain (materialized documents, grant/heads events); app-level peer
 flows (`galvanized/contacts/0`, the 003-arc share side-channel and its
 003/006 frame) go through domain ports.
2. "Confirmed, opportunistically starting with Contacts" — the adoption
 stance (Q2): ports-and-adapters vocabulary, incremental extraction of
 the nsh-stack seams (out of `crates/galvanized-nsh`'s surfaces, e.g.
 `sync.rs`), no rewrite; the first extraction target is the Contacts
 seam (the `crates/galvanized-domain/src/contacts.rs` sketch and its
 consumer surfaces).
3. "Let's wait on PeerTransport until after the libp2p experiment" — (Q3)
 no transport port before ticket `002/013` (the libp2p experiment in
 galvanized-nsh) demonstrates value — ports at the second consumer.
4. "Adapters depend on the domain crate, the domain crate depends on none
 of them" — (Q4) port traits live in the `galvanized-domain` crate;
 adapters depend on it, and the domain crate depends on none of them.

And the same chat recorded the ticket's disposition, verbatim: "Making
the ticket was not the full work, it was just the scoping part";
"We will not close this ticket until the work for it is implemented".
Ticket 014 is therefore the scoping *and* implementation unit — it stays
open at the arc root (`IN_PROGRESS`) until the work lands, with the
implementation starting from Contacts. Rationale, anchors and the
distilled pattern facts live in
`014-hexagonal-architecture-p2p.md` (arc root) and
`docs/ai/knowledge/hexarch/`.

## 2026-12-13 — RATIFIED (reporting: end-of-turn next-steps summary)
Nick's standing directive (chat, 2026-12-13), verbatim: "Always end a turn
summarizing next steps." Every reporting turn closes with a short
**Next steps** block — what awaits Nick (e.g. a landing), what the session
will run next on his word, and what was deliberately left untouched. It
layers on the answer-visibility rule (mid-turn narration is not reliably
surfaced; the turn-final text is the reliable surface). Implemented the
same day as a hard-rules bullet in `AGENTS.md`.
