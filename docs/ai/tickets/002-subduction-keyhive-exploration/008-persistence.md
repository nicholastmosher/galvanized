# 008 — Persistence: survive a restart

**Status:** IN_PROGRESS — Q1–Q5 CONFIRMED (2026-11-28). Landed through
2026-12-05: `galvanized-vault`, `galvanized-store`, the NSH wrapper
(create/unlock screens, sync handle over StoreBundle, startup sweep,
live-sync heads loop, snapshot hooks), per-peer dev data dirs, immediate
boot, and the namestore + directory documents; headless restart tests
green. Root cause of the doc-vanishing fix 2026-12-03 (KNOWN_TRAPS).
Remaining: runtime multi-peer restart smoke, Q2 compact cadence,
namestore-driven remote fetch triggers, bookmarks/display-name/record
deletion (status per STATE and the arc INDEX).
**Depends on:** 007 (E2EE — DONE; its deferred "restart re-insertion" item
lands here). Shapes, and is shaped by, Onomancy 002 (the namestore/doc-
listing question) and the vault (identities).

> Everything in `galvanized-nsh` dies on restart: the **identity itself**
> (a fresh `MemorySigner` every launch), the SUK event store, certificates
> and CGKA trees, the sedimentree blob store, all documents, the namestore,
> and every connection card. This ticket makes the node durable using
> upstream building blocks that already exist and are exercised by the
> subduction CLI — the arc's work is mostly **assembly**, with two
> architecture-shaped decisions (identity vault; namestore/cards).

## Investigation findings (the building blocks already exist)

All citations RELAYED from a read-only investigation; spot-checkable at the
given paths.

1. **Sedimentree blob store — two drop-in `Storage<Sendable>` backends.**
   `subduction_redb_storage::RedbStorage` (Sendable+Local via
   `#[future_form]`, storage.rs:31–33) implements the full 19-method
   `Storage` trait with **atomic `save_batch`** (single redb txn; external
   blobs fsynced before the txn; crash leaves orphan blobs only) and
   content-addressed blob files over a 16 KiB inline threshold; on-disk:
   `root/sedimentree.redb` + `root/blobs/{bucket}/{digest}`. CLI precedent:
   `MetricsStorage<RedbStorage>` (metrics wrapper optional, handler.rs:83).
   `sedimentree_fs_storage::FsStorage` (Sendable+Local) is flat-file CAS
   with careful fsync ordering, **non-atomic save_batch**, and equivocation
   collapse (lowest-digest representative; redb returns all representatives).
   Effort to adopt: **trivial** — type-alias swap + builder arg.
2. **SUK event store — copy the CLI's `FsKeyhiveStorage`.** `KeyhiveStorage`
   is a 6-method trait (storage.rs:79–120: archives keyed by a peer-derived
   id, events keyed by BLAKE3 of event bytes). The only in-crate impl is
   `MemoryKeyhiveStorage`; the CLI's `FsKeyhiveStorage`
   (`subduction_cli/src/keyhive.rs`, ~150 lines, no extra deps,
   `KeyhiveStorage<Sendable>` only — ✓ our form) lives outside the crate:
   `root/{archives,ops}/<hash>.bin`, tmp+rename writes. Restore =
   `KeyhiveProtocol::ingest_from_storage()` — **archives first, then
   events**; undecodable entries are logged, skipped, and KEPT on disk.
   Archive cadence is configurable (`with_archive_threshold`) and
   `compact()` consolidates (deleting superseded archives/events but never
   pending/undecodable ones). The CLI never sets either — galvanized wires
   one. Effort: **mechanical** (copy + wire).
3. **Keyhive archive = the capability snapshot.** `Archive` (KHIV/format 4)
   carries the replica's **share/prekey secret pairs**, known individuals,
   per-document state **including `content_keys`** (so `known_decryption_keys`
   are archived, NOT memory-only — galvanized's keyhive.rs doc comment is
   stale on this), all CGKA ops, the full keyline certificate set, and
   pending events. `Keyhive::try_from_archive(archive, signer, …)` rebuilds
   a whole replica: verifies + re-inserts certificates, rebuilds each doc's
   CGKA from archived ops, restores content keys. Secrets are written via
   `encode_zeroizing` (the subduction adapter already does, native.rs:244).
   **The archive binds to the signer** (refuses an archive whose id ≠ the
   signer's verifying key) — identity durability is a hard precondition.
4. **What upstream does NOT persist:** the **signing key** (archive binds
   to it — vault territory), **connection cards** (Iroh EndpointAddrs;
   though the remote's *contact card* prekey op IS persisted as a SUK
   event, restoring identities/prekeys), and the automerge documents
   themselves (by design: docs **re-materialize** from the durable blob
   store — `fetch_document` decrypts + renders; `published_heads` resets
   by design so the next local edit republishes full history under the
   local signature, which the 006 materializer accepts).
5. **Plugin-vault (galvanized, old era)** — crypto: Argon2(password) +
   AES-256-GCM-SIV, zeroized buffers; sqlite `vaults` table (vault_id,
   metadata, encrypted_vault, wrapped vault-encryption key, salt);
   `VaultActor` (tokio/flume, **no gpui** — gpui appears only in lib.rs
   globals + the unlock window); unlock mints capsec/Willow capability
   tokens with TTLs (the capsec/galvanized-cap machinery is the old-era
   part). Reuse verdict: the actor/db core lifts with small edits (drop
   the cap minting or keep it as the future cap boundary); the unlock UX
   (GPUI window) would be replaced by an NSH screen anyway. A
   **fresh minimal vault** (~130-line encryption.rs + a sqlite/file blob +
   `MemorySigner::from_bytes` restore, no capsec) is also cheap.

## The designed warm-restart flow (upstream-complete, galvanized gaps marked)

```
Launch → unlock identity (vault → signer bytes → MemorySigner::from_bytes)   [GAP: vault]
       → Keyhive::try_from_archive(signer, archive)  or  generate+ingest     [upstream ✓]
       → KeyhiveProtocol over FsKeyhiveStorage; ingest_from_storage()        [upstream ✓]
       → Subduction over RedbStorage (blobs/commits/fragments persist)       [upstream ✓]
       → per known sedimentree id: fetch_document → decrypt → render → merge [existing path ✓]
       → re-dial known peers from stored connection cards                    [GAP: no plumbing]
       → namestore doc restored/published → doc list + anchors               [GAP: shaping]
```

## Decisions for Nick

- **Q1 — Sedimentree backend.** (a) `RedbStorage` (atomic batches, single
  file + blob dir, returns all equivocation representatives) vs (b)
  `FsStorage` (flat CAS files, non-atomic batch, deterministic
  lowest-digest collapse). **Recommend (a) RedbStorage** — atomic
  `save_batch` is the simpler durability story for live per-keystroke
  publishing, and it's the CLI-exercised path.
- **Q2 — SUK event store.** (a) Copy the CLI's `FsKeyhiveStorage` into
  `galvanized-nsh` (`root/{archives,ops}`), wire
  `with_archive_threshold` + a periodic `compact` cadence, vs (b) ask
  upstream to promote it into `subduction_keyhive` first. **Recommend
  (a) copy now** (~150 lines, zero new deps), upstream promotion as a
  separate ask.
- **Q3 — Identity vault (security-shaped).** Direction ruled: "A-lite
  sounds good", with the mandate to **critically re-examine the problem**
  first. The exercise and refined design below; **confirmation pending**.

  ### Q3 — the critical exercise

  **Restate the problem.** "A password-manager-like interface, with the
  experience of password-unlocking a vault with the user's content in it,
  where behind the scenes the vault really only encrypts the private key(s)
  to the real content stores." First question: what is actually secret at
  rest on disk? Inventory at post-007:

  | At-rest item | Secret? | Protected already? |
  |---|---|---|
  | Sedimentree blobs (automerge data) | YES (E2EE'd) | ✓ ciphertext by design |
  | CGKA operations | YES (secrets encrypted to members) | ✓ safe at rest |
  | Certificates / contact cards | public-ish (peer-visible anyway) | no need |
  | **Identity signing key** | YES — root of ALL authority | ✗ |
  | **Keyhive archive: prekey/share secrets, content keys** | YES — decrypts everything | ✗ (if archived plaintext) |
  | SUK events | contain only the above safe forms | ✓ (once archives live in the vault) |

  So the vault's actual job is narrow and clean: **protect two things — the
  Ed25519 signing key and the keyhive archive snapshot (prekey secrets +
  content keys).** It is genuinely *smaller* than a password manager: no
  user-item plaintext, no per-entry crypto. And it is what makes every
  OTHER store safe at rest: ciphertext blobs are already E2EE'd, events are
  safe as long as the archive never sits beside them in plaintext.

  **Plugin-vault element-by-element, keep/drop:**
  - **Argon2(password) → AES-256-GCM-SIV, zeroized buffers — KEEP** (proven,
    tuned; reuse `encryption.rs` as-is).
  - **Wrapped vault-encryption-key indirection — DROP (for now).** It buys
    password changes without re-encrypting the payload and multiple
    unlockers; but our payload is ~two small blobs and re-encryption is
    cheap, so direct encryption with the Argon2 key is simpler. (Revisit
    if/when multiple unlock factors arrive.)
  - **sqlite multi-vault registry — KEEP the shape, minimal now.** The
    product story is vault-first (DECISIONS 2026-06-28: one Vault contains
    the user's profiles/spaces), so a `vaults` table with one row per
    identity leaves multi-vault room without building it. Sqlite also gives
    crash-safe single-row upserts. Alternative "just one encrypted file"
    is simpler but loses the registry the multi-vault future wants.
  - **VaultActor (tokio/flume, session keys in memory, lock = drop) —
    KEEP the concept**, minus TTL'd capsec/Willow minting for now (the
    capability boundary is a future layer; the unlock session here just
    holds the decrypted keying material).
  - **Unlock window (GPUI) — DROP**, replaced by an NSH-native unlock screen
    at launch (create vault on first run / unlock on later runs).

  **Alternatives considered:**
  - **OS keychain** (Keychain/Secret-service/DPAPI): no password UX to
    build, OS-hardened — but platform-divergent across our three targets,
    and it binds identities to the machine account, which breaks the
    portable, user-owned vault story (copying a vault between machines).
    Keep as a possible future convenience unlock, not the primary.
  - **Hardware-backed keys** (Secure Enclave / TPM non-extractable Ed25519):
    the strongest at-rest story, but keys can't be extracted (breaks the
    portable vault and the dalek-based keyhive plumbing), and it is
    per-platform work. Future exploration; doesn't fit this arc.
  - **File permissions only** (chmod 600): defeats the password-manager
    promise and the threat model outright. No.
  - **Encrypt every store file with the vault key** (wrap FsKeyhiveStorage
    + redb files too): more uniform, but the vault would have to be
    unlocked for background sync writes, and locked-state semantics get
    murky. The inventory shows the secret-bearing set is exactly {signing
    key, archive} — wrapping those two is sufficient and much simpler.

  **Refined design (a-lite, recomposed from the exercise):**
  - `vaults.sqlite` (`dirs::data_dir()/galvanized-nsh/`): one row per
    identity — `vault_id` (= the keyhive identity), Argon2 salt, wrapped
    payload. Payload (decrypted) contains: the **Ed25519 signing key** and
    the **keyhive archive snapshot** (`encode_zeroizing` bytes — prekey
    secrets + content keys + certificates + pending events).
  - **FsKeyhiveStorage persists only EVENTS** (certs/CGKA ops/prekey ops —
    safe at rest); the archive snapshot lives *only inside the encrypted
    vault*. On restart: unlock → `MemorySigner::from_bytes` →
    `Keyhive::try_from_archive(archive)` → event replay from
    FsKeyhiveStorage covers everything after the snapshot.
  - **Snapshot cadence:** archive snapshots are re-exported+re-encrypted at
    membership changes and on lock/exit (relaxed OK — events are the source
    of truth; the one sharp edge is prekey ROTATIONS: prekey *secrets* exist
    only in the latest archive, so a rotation without a snapshot loses that
    prekey secret permanently — snapshot immediately after contact-card
    generation, too).
  - Unlock = session in memory; lock = drop session; engine starts only
    after unlock (signing requires it anyway). Auto-lock timer: deferred
    nicety. Password change: re-encrypt the payload (cheap). Wrong-password
    attempts: no rate limiting server-side to worry about — local Argon2
    cost is the limiter.

  **Open to veto, one more time:** this deliberately keeps "vault" as a
  user-facing concept (password → unlocks the keying material) while the
  heavy machinery (item storage, capabilities) is deferred. If Nick would
  rather defer ALL vault work and run unprotected-until-persistence-completes
  (identity regenerated per launch — no continuity), the rest of 008
  (Q1/Q2/Q4/Q5 landing) can proceed first; identity continuity would
  however invalidate the restart-materialization tests, so 008 as scoped
  assumes this vault ships in the same arc.
- **Q4 — Startup doc materialization.** (a) Drive a fetch sweep at startup
  over `Subduction::sedimentree_ids()` (each: `fetch_document` → decrypt →
  render → DocHandle, exactly the live path), vs (b) persist a separate doc
  registry. **Recommend (a)** — the doc list is derivable
  (`sedimentree_ids()`; anchor == sedimentree id by construction, and the
  anchors were pushed into `doc_anchors` from `create_document`/fetch);
  a registry would duplicate state to keep in sync.
- **Q5 — Namestore, doc-list anchors, and connection cards — RULED (2026-11-28):
  option (a), no cutouts.** "Let's not cut corners, let's go with A and work
  out all the details of building apps on Onomancy." The app-on-Onomancy
  details, as ruled:

  **Two special Keyhive documents, built through the same app-doc path:**

  1. **The namestore doc** (onomancy-canonical): petname segments → doc
     anchors, via `PetnameStore` exactly as `NameStoreBinding` does today —
     but created through `create_document(&[seed])`, sealed, published, and
     synced like any app document. Its anchors give the **document list**
     (the petname → anchor entries ARE the doc registry), so restart doc
     materialization becomes: load the namestore doc → its entries drive
     the fetch sweep (Q4's `sedimentree_ids()` remains the completeness
     backstop).
  2. **The directory doc** (new, app-level): the durable home for everything
     that has no upstream plumbing — per-contact records (identity hex,
     **connection card bytes** for re-dial, display name/petname
     cross-reference) and app bookmarks. Single-member (or owner-only)
     sealed doc, same publish/materialize path.

  **Why this is coherent:** both docs are owned by the user's identity, so
  they're sealed to the CGKA group of one (the founder) — they sync
  E2EE across a user's OWN devices for free (multi-device-ready by
  construction), and they re-materialize locally from the durable blob
  store after restart, exactly like every app document (004 machinery).
  No new storage format, no new code path beyond treating them as first
  documents at startup.

  **Consequences:** the app's restart UX = unlock → engine → materialize
  namestore + directory docs (they're sedimentree docs → `sedimentree_ids()`
  sweep finds them) → doc list from namestore entries → re-dial directory
  contacts. The old UI-session-only `doc_anchors`/`contacts` signals become
  views onto these two docs. Onomancy 002 (scope ruling) then inherits a
  WORKING namestore-in-sync instead of needing to invent one.

## Implementation plan (after Q3 refined-design confirmation)
## Implementation plan (after Q3/Q4 confirmation) — status

> **Framework-separation rule (Nick, 2026-11-28):** every component is
> built as a **pure Rust core crate** with a **thin NSH wrapper layer**, so
> the code survives future framework changes. Landed as two new crates:
> `crates/galvanized-vault` (identity vault; zero NSH deps) and
> `crates/galvanized-store` (durable storage assembly; zero NSH deps);
> `galvanized-nsh` owns only the wrapper (unlock screens, wiring into
> `SyncHandle`/`KeyhiveHandle`).

1. **P0 (S) — Data dir.** LANDED in `galvanized-store::paths`:
   `data_dir()` + `StoreBundle::open(root)` creating `sedimentree.redb`
   (Q1 RedbStorage), `.keyhive/{archives,ops}` (Q2 FsKeyhiveStorage copy),
   and the `vaults.sqlite` path (Q3).
2. **P0 (S/M) — Swap storage.** Ready: `NshStore` becomes `RedbStorage`
   (Sendable-compatible) via `StoreBundle`; wiring lands with the nsh
   wrapper step.
3. **P0 (M) — SUK store.** LANDED in `galvanized-store::fs_keyhive_storage`:
   `FsKeyhiveStorage` (KeyhiveStorage<Sendable>, from the CLI,
   Q2) + 4 storage tests. Wiring: `KeyhiveProtocol` over it +
   `ingest_from_storage()` at startup + archive threshold/compact cadence
   — lands with the nsh wrapper step.
4. **P0/M (M) — Identity vault.** LANDED in `galvanized-vault` (Q3
   refined design, confirmed): crypto (Argon2id + AES-256-GCM-SIV,
   zeroized, session-key reseal), sqlite registry (`vaults` row per
   identity; create/unlock/exists), payload = signing key + keyhive
   archive snapshot; snapshot reseal via the unlock session. 7 tests.
   **The NSH wrapper LANDED (2026-12-03):** create/unlock screens over
   the vault (masked password inputs), `KeyhiveHandle::restore` via
   `try_from_archive`, snapshot hooks after grants/cards/doc-creation/
   successful republish + the 20s fallback cadence.
5. **P1 (M) — Startup sweep.** LANDED (2026-12-03):
   `spawn_session_boot` enumerates `sedimentree_ids()`, builds
   DocHandles from the durable blob store via `fetch_document`, and
   lists docs from the anchors it rebuilds. The live-sync heads loop
   (ticket 004, coalesce → per-doc refetch → `merge_remote`) was found
   dropped in the boot restructure (commit `420ab17f`) and restored.
   Made IMMEDIATE (2026-12-03, Nick's restart report: docs appeared
   5–10s late): the sweep uses `SyncHandle::materialize_local` —
   `load_and_watch`'s local replay stops at the `StorageChecked` scan
   marker (upstream contract: every on-disk item precedes it) instead of
   the live fetch's 5s peer-round window (`MATERIALIZE_COLLECT_WINDOW`,
   kept for live fetches; same filter → decrypt → causal-render
   pipeline) — and `SyncHandle::create` no longer awaits relay
   `online()` on the boot path (a detached task logs when online) so
   local materialization runs at disk speed. Headless restart tests
   exercise the boot primitive.
6. **P1 (M) — Namestore + directory as real docs (Q5-a).** LANDED
   (2026-12-03): both are real sealed app docs on the same path as any
   document (two-phase-seeded create + sealed-anchor publish + delta
   republish on local writes). Mint on first boot, adopt on restart;
   `ensure_special_documents` (lib.rs) owns the decision, and the
   vault payload records the pair's anchors (`namestore_doc` /
   `directory_doc`, serde-defaulted — old rows deserialize). Boot routes
   the two ids to their bindings (petnames UI + contacts/records),
   excluding them from the document list; doc-list rows now show a
   petname when one is pinned. Remote pushes merge via the live-sync
   loop (CRDT-merge); successful Connects record the full connection
   card for warm re-dial (auto re-dial after boot + manual records in
   the UI). Headless restart test
   `namestore_and_directory_persist_across_restart`. **Agent decision
   surfaced to Nick (2026-12-03):** boot identification via the vault
   payload anchors — chosen over content-marker scanning (fails closed:
   warn-and-degrade, never re-mint) and directory self-reference
   (pointer-less). Still open (by scope): namestore-driven remote fetch
   triggers, bookmarks, display-name UI input, record deletion.
7. **P2 (S) — Tests.** LANDED (2026-12-03): headless cross-restart tests
   in `sync::restart_tests` — `created_document_persists_across_restart`,
   `edited_document_content_persists_across_restart` (content keys
   restored via the vaulted archive; old ciphertexts decrypt), and
   `doc_commits_without_a_vault_snapshot_do_not_materialize` (pins the
   stale-snapshot failure mode this arc's smoke found). 27 nsh tests
   green; pure-crate tests 19 green.
8. **P2 (M) — Smoke.** Nick's session-1 runtime smoke: vault persist +
   unlock ✓; doc persistence ✗ — root-caused (stale archive snapshot
   window; see KNOWN_TRAPS) and fixed via the snapshot hooks. Nick's
   session-2 smoke: restart persistence ✓ and boot immediacy ✓ (after
   `materialize_local`). Remains: a multi-peer restart/kill smoke with
   the per-peer data dirs (`--peer <label>` / `GALVANIZED_PEER`), the
   crash-kill variant, and a relay-peer restart.

tickets/002-subduction-keyhive-exploration — arc INDEX updated; the
vault exercise + refined design are in § Q3; app-on-Onomancy details in
§ Q5.

## Verification

- Headless: restart round-trip test (above); `try_from_archive` restore
  test (content keys restored, old ciphertexts decrypt); RedbStorage
  durability across process sim (drop + reopen db). **LANDED
  2026-12-03** as `sync::restart_tests` (3 tests; need Iroh relay like
  the app).
- Runtime: restart smoke per the script, crash-kill variant, plus a
  relay-peer restart (relay keeps serving ciphertext). **Session-1 smoke
  found the doc-persistence gap** (fixed this window); re-run pending,
  with per-peer data dirs.
- Masked password inputs verified headlessly (nsh-core 0.5.1
  `masked`/`auto_fill` props; macOS maps `secure` to `NSSecureTextField`)
  — needs a runtime eyeball on the vault screen.

## Out of scope

Capsec/Willow capability minting (future boundary), OS keychain, doc-GC
for orphan blobs (noted: upstream has none), multi-device profiles.
