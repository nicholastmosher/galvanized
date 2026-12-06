# Known traps

Gotchas with evidence. Read before touching the relevant area. Add as you hit
new ones; edit in place.

## Reading reactive state through a `Stored` is untracked — views must read the hoisted signal

**Evidence:** the address book roster (ticket 003 item B, 2026-12-05). It
read `directory.with(|d| d.contacts().get())` where `directory` is a
`Stored<DirectoryBinding>`: boot's `set_doc` → `rehydrate` → `contacts.set`
did notify, but nothing was listening — `Stored::with` runs its closure via
`with_untracked` (nsh-core `reactive.rs`: "a value … that is not reactive:
reading it subscribes nothing, changing it notifies nothing"), so EVERY
read through the binding — the first `when(!empty)` roster AND the rewritten
`dynamic` region — was inert. Nick saw only "No contacts yet…" after
exchanging a ticket. The documents list works because its list is carried
by the direct `doc_anchors` Signal (`Signal::get` tracks; `Stored::with`
does not). First suspect (nested `when(depth 2)`) was wrong: the mechanism
was never the nesting — it is the untracked read path, at any depth.

**Fix:** App hoists the reactive signals out of the binding at creation
(`contact_records`, `petname_entries`) and the UI reads those with
`.get()`; the Stored stays a write handle (`add_contact` etc. are
untracked by nature — rehydrate's `Signal::set` notifies the tracked
readers). The address book reads `records.get()` directly now. Same latent
bug: every reactive read through `namestore.with(...)` (petname rows,
pinned-petname display in the doc list) share this shape — fix on contact
when the per-contact petname actions land (002's next slice).

## A vault archive stale by one doc mint: the commits persist, the doc doesn't

**Evidence:** Ticket-008 restart window. A created document's sealed commits
land in `sedimentree.redb` immediately (`add_sedimentree` →
`store_sedimentree` — durable), but the document's **content keys reach the
next session only through the vault's archive snapshot** (`Keyhive::into_archive`
→ `VaultPayload.archive`). With the snapshot left stale (the create-time
empty archive), the restarted node enumerates the sedimentree id
(`sedimentree_ids` reads redb) yet `fetch_document` returns `None`: every
ciphertext parks (`try_decrypt_content` → `KeyNotFound`) and nothing renders.
The vault itself still creates/unlocks fine — the exact reported split
("vault persists, docs don't"). Locks the mechanism headlessly:
`sync::restart_tests::doc_commits_without_a_vault_snapshot_do_not_materialize`
(2026-12-03).

**Fix:** every hive mutation that mints keys must re-seal the archive.
`spawn_vault_snapshot` hooks now cover doc **creation** and **successful
auto-republish** (`crates/galvanized-nsh/src/ui/mod.rs`), alongside the
existing grants/contact-card hooks; the 20s fallback loop
(`SNAPSHOT_INTERVAL`) remains the backstop. `Keyhive::clone` is
`Arc`-shared state, so any of the app's hive clones sees the same keys.

## Grants alone don't admit members to the CGKA group — publish an edit after

**Evidence:** Three-peer smoke: B (Relay) and C (Edit) both failed to fetch
A's freshly created document. Two mechanisms: (1) a Relay member is excluded
from the CGKA group by design — its collected ciphertexts park
(`fetch: ciphertext parked; decryption keys not available yet`) and render
nothing, so a Relay fetch "failing" in the UI is correct; (2) an
Edit/Read member is admitted to the CGKA group only when the grantor's next
WRITE runs (`issue_implied_cgka_ops` at seal time) — a grant followed by no
edit never issues the Add op, so the member parks everything too. Also: the
anchor blob post-007 must be SEALED like every other blob (an unsealed
plaintext anchor fails `EncryptedContent` decode and gets dropped at
render). **Fix/flow:** publisher seals an edit AFTER each new grant;
anchors are sealed (all published blobs are ciphertext); fetch pokes the
SUK event sync and retries 5×1s. (2026-11-28.)

## Subduction fetch failures are indistinguishable — denied/absent/no-peers all surface as `Ok(None)`

**Evidence:** `fetch_blobs` maps every refusal to `Ok(None)`: the requester's
own outgoing `authorize_fetch` gate trips **before anything is sent**
(`subduction_core/src/subduction.rs:2376-2382` post-pull, comment: "A sync
request discloses the document ID and local inventory... gate every outgoing
round"); the server answers `SyncResult::Unauthorized` with empty heads
(`subduction_core/src/handler/sync.rs:808-838`); per-peer call errors and
zero-peer rounds are swallowed in the collecting path; `LoadError::Unavailable`
→ `Ok(None)` (`subduction.rs:1155-1187`). Receiver-side ingest drops items
silently when its own `authorize_put` denies. Debug-level trace lines are the
only signal: `policy rejected outgoing sync` (sending peer),
`policy rejected fetch request` (serving peer),
`peer reports we are unauthorized for sedimentree`.

**Fix:** never read `fetch_document`'s `Ok(None)` as "peer missing the doc."
Check the debug logs to learn which gate refused. Structural consequence: a
fetching peer whose local Keyhive doesn't know a document can NEVER fetch it —
keyhive state (delegations/CGKA ops) must reach it via the SUK event protocol
(`subduction_keyhive`), ported into `galvanized-nsh` on 2026-11-28
(ticket `002-subduction-keyhive-exploration/005`).

## Remote doc updates must CRDT-merge, never `replace_doc`

**Evidence:** Fast typing jittered and occasionally undid keystrokes.
Root cause: every heads notification — **including the echo of our own
publish** (the responder's heads ride our outgoing sync response) — drove
`fetch_document` → `replace_doc` in the live-sync loop. A keystroke typed
during the collect window is absent from storage, so the replace clobbered
it; it also reset `published_heads`, causing full-history republish churn.
**Fix:** `DocHandle::merge_remote` (CRDT `Automerge::merge`, heads-diff
detected — automerge's `merge` returns post-merge heads, NOT the added
changes); the live-sync loop coalesces heads notifications (drain 
channel per batch), refetches only the doc the notification names, and
merges; `replace_doc` remains only for initial materialization of a fetched
doc into an empty handle. (2026-11-28, 22 tests incl.
`merge_remote_preserves_in_flight_local_edits`.)

## crates.io + path dep for the same crate duplicates types — patch it

**Evidence:** pulling `subduction_*` as path deps (their manifests need
`keyhive_core 0.12.3` / `keyline 0.4.0` etc. from crates.io) while galvanized
depends on the *same versions as path deps* builds two copies of each crate.
Trait impls don't match across copies: `MemoryKeyline<...>: Keyline`,
`ChangeId: Encode`, `MemorySigner: Signer` all fail.
**Fix:** `[patch.crates-io]` entries in the workspace `Cargo.toml`
redirecting each keyhive-stack crate to the local checkout (alongside the
existing iroh fork patches) — added 2026-11-28, workspace compiles green.
The same rule applies to any future shared-stack dep: same version from two
sources means a patch, not a rebuild.
ported as of `a22483a`.

## Zed `ActiveTheme` panics under gpui-component
**Evidence:** README 2026-07-29; the Zed `ActiveTheme` trait depends on a Zed
global that Galvanized no longer installs.
**Fix:** import `gpui_component::ActiveTheme` and use `cx.theme().colors.*`.
grep for `zed::unstable::ui::ActiveTheme` / `ActiveTheme` from Zed before
assuming a theming call is safe.

## The `//` placeholder-line convention
**Evidence:** `crates/plugin-chat/src/lib.rs` and the README (2026-04-09 note).
Bare `//` lines keep `rustfmt` from collapsing fluent-builder chains.
**Fix:** don't "clean up" the `//` lines when you see them; preserve the style
in files that use it. (Also in [`CONVENTIONS.md`](../CONVENTIONS.md).)

## Wrong "add import" suggestion (`anyhow::Context` vs `gpui::Context`)
**Evidence:** README 2026-04-09. Code-action sometimes adds `anyhow::Context`
when `zed::unstable::ui::Context` (or `gpui::Context`) is what was meant.
**Fix:** when a context import lands, sanity-check it against what the call
site actually needs.

## `actions!` / `RegisterComponent` require `use …::self`
**Evidence:** README 2026-04-09 ("Misc notes").
**Fix:** `use zed::unstable::gpui::self` for `actions!`; `use
zed::unstable::component::self` for `RegisterComponent`. Watch for it when
adding actions or component previews.

## samod/automerge doc-id race
**Evidence:** README 2026-05-15. If both peers open a chat before the document
id is exchanged, they end up with two different docs.
**Fix:** reason about rendezvous ordering in any chat/connections work; don't
assume symmetric open is safe.

## `.with_document(..)` + `AutoCommit` misuse
**Evidence:** README 2026-05-01. The "samod not syncing" bug was a user error
mixing `.with_document(..)` with `AutoCommit`.
**Fix:** use them correctly (see `plugin-chat` for the working pattern:
`doc_handle.with_document(|am| { let mut tx = am.transaction(); … tx.commit();
})`).

## `cx.willow()` / `cx.vaults()` return `Task`s — don't `.await` on the foreground thread with a held borrow
**Evidence:** `crates/plugin-willow/src/lib.rs`, `crates/plugin-vault/src/lib.rs`
use `cx.background_spawn` and return `Task<…>`.
**Fix:** clone what you need, move it into the task, and re-enter state via
`entity.update(cx, …)` on the foreground. Never hold `&mut App` across an
`.await`.

## `_store_path` is unused (Willow is in-memory)
**Evidence:** `crates/plugin-willow/src/lib.rs:74` (`_store_path: PathBuf`).
**Fix:** don't assume data persists across restarts. If a task needs
persistence, flag it (see [`OPEN_QUESTIONS.md`](OPEN_QUESTIONS.md)).

## Observability layers are commented out
**Evidence:** `crates/app-galvanized/src/observability.rs:23-31` — OTLP and
Loki layers commented; only `fmt` active.
**Fix:** don't tell Nick "traces are in Grafana" — they aren't, until that's
re-enabled.

## `plugin-connections` / `plugin-theme-palette` are orphaned
**Evidence:** not present in `crates/app-galvanized/src/lib.rs`.
**Fix:** before depending on either, confirm with Nick whether it's alive.

## Unused crates: `unused_*` and dead branches
**Evidence:** `crates/unused_*` (iroh-automerge, libp2p-ui, willow-api-derive,
willow-rummager, csh-demo, misc). README 2026-04-26 notes an abandoned branch.
**Fix:** skip them; don't "revive" without Nick's sign-off.