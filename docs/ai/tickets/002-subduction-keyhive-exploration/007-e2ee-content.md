# 007 — E2EE content: seal at publish, decrypt at render

**Status:** DONE — all items implemented (2026-11-28) and **runtime-verified
by Nick's four-peer smoke**: A/B/C/D; A→C Edit grants decrypt+render; A→B
Relay syncs-but-no-render (by design); the **true relay hop** — D granted
Edit, fetched **through B only**, and decrypted (B relayed ciphertext it
cannot read); revocation-window semantics per Q5.
**Depends on:** 004/005/006 (change-level sync + SUK + read-time
enforcement — all DONE). Pairs with 005 as the second big upstream-alignment
arc.

> Today every sedimentree blob is a **plaintext** automerge change chunk.
> Transport-level access control (fetch ≥ Relay, put = requestor ≥ Relay)
> and the 006 render filter enforce who can move and render data — but the
> bytes on the wire, in storage, and in any relay's memory are readable by
> anyone holding them. This ticket adopts keyhive's E2EE content machinery:
> automerge change data is **sealed per block with CGKA group keys**, the
> sedimentree carries ciphertext, and only members holding Read-and-above
> content keys can decrypt. That makes `Power::Relay` finally mean what
> upstream promises: *a relay carries ciphertext it cannot read* (proven in
> upstream's `readers_get_cgka_state_through_a_relay` e2e test).

## The situation (pre-E2EE)

Per the 005/006 arc: policy gates are `KeyhivePolicy` (fetch ≥ Relay, put
= requestor ≥ Relay) and the 006 read-time filter (authors < `Edit` stall
their causal future at render). Two gaps:

1. **Confidentiality.** Any storage backend, relay, or wire observer sees
   document content. `MemoryCiphertextStore` exists in the `Hive`'s `C`
   slot but nothing writes to it — encrypt/decrypt are simply unused.
2. **Enforcement depth.** The filter is a *policy* gate over signed
   publisher identity. Under E2EE it remains the write-permission gate
   (see §6 below — BeKEM/CGKA does **not** enforce Edit), but the transport
   gains real confidentiality, and revocation gains forward secrecy
   (revoked members lose future group secrets).

## What upstream provides (investigation, code-read)

Keyhive at `4fab17b`, keyhive_core 0.12.3. Citations RELAYED from a
read-only investigation; spot-checkable at the given paths.

1. **Seal/open APIs** (keyhive_core/src/keyhive.rs:1783–1838, 1928–1970):
   - `try_encrypt_content(doc, content_ref: &T, pred_refs: &[T],
     content: &[u8]) -> EncryptedContentWithUpdate<T>` — seals ONE block
     (one payload + its ref + its predecessors). **Not** document-level.
   - `try_decrypt_content(doc, &EncryptedContent<T>) -> Envelope<T, Vec<u8>>`.
   - `EncryptedContent` (keyhive_content/src/encrypted.rs:95–112): a clear
     header (`content_ref`, `pred_refs`, group-secret ids) + encrypted
     (XChaCha20-Poly1305) chunks; the envelope carries the keys of the
     listed ancestors (causal encryption — opening a block retro-enables
     ancestors).
   - `EncryptedContentWithUpdate.update_op: Option<Verified<CgkaOperation>>`
     — a key rotation op the write may require (typically after membership
     changes); it is an event that MUST be published like any other.
2. **No "SealedContent"** — the type trio is
   `EncryptedContent` / `EncryptedContentWithUpdate` / `Envelope`.
3. **The CiphertextStore is an arrival buffer, not storage** —
   `try_encrypt_content` writes *nothing* to it; the trait
   (keyhive_content/src/store.rs:47–65) is read-and-ack only, and
   `mark_decrypted` DELETES from `MemoryCiphertextStore` (store.rs:344–348).
   Nothing in keyhive persists ciphertexts (archive carries
   certs/ops only, keyhive_core/src/archive.rs:40–47). The application owns
   durability.
4. **Content ref = plaintext identity.** `T: ContentRef` is caller-supplied
   (key derivation input + store index); the ciphertext's own identity is
   `EncryptedContent::digest()` = hash of the KHE bytes — "identifies these
   bytes, not the content" (encrypted.rs:204–208). The store maps
   ref → *multiple* digests (re-encryption under new keys is expected).
   ⇒ **CommitId stays the automerge change hash.** The ciphertext bytes
   become the commit's BLOB (whose `BlobMeta.digest` is the ciphertext
   hash — separate). Sedimentree's own docs agree: `CommitId` is
   user-supplied, "typically the hash of the underlying document change",
   unlike the blob digest (sedimentree_core/src/loose_commit/id.rs:6–15).
   Upsstream's convention uses `blake3(plaintext)` as the example ref, and
   subduction_keyhive binds `ChangeId = CommitId` precisely so watermarks
   name sedimentree commits (change_id.rs:3–5).
5. **Per-change granularity is the intended shape.** Blocks are sealed
   one-ref-at-a-time with `pred_refs` = the plaintext deps; the causal
   walk (`try_causal_decrypt`, store.rs:99–130) reconstructs chains. Keys
   derive per block: BLAKE3(`group_secret ‖ pred_refs ‖ content_ref`) —
   same group secret reused across writes; per-block uniqueness comes from
   the ref-mix (keyhive_core/src/cgka.rs:103–128).
6. **CGKA ops travel as events.** `add_member` triggers
   `issue_implied_cgka_ops` (adds readers holding a prekey + key proof;
   readers are ≥ Read only — `keyhive.rs:1163–1179`); the per-agent event
   feeds (`events_for_agent` / `all_agent_events`, keyhive.rs:2263–2286,
   :2673–2746) include CGKA ops for "every document the agent stands over,
   relays included" — relays see signed opaque ops, never the secrets.
   Decrypt-after-suk-sync is proven upstream:
   `readers_get_cgka_state_through_a_relay` (e2e.rs:231–271) and
   `late_reader_decrypts_after_membership_churn` (protocol.rs:3842–3908).
   Galvanized's SUK port already gossips and ingests these events.
7. **Revocation & retention.** Writes after a revocation rotate keys, so a
   revoked member can't decrypt NEW content while pre-revocation ciphertext
   stays decryptable (keyhive_basic example: still opens v2, refuses v3).
   Retroactive secrecy is the watermark/retention layer's job — which
   requires **real content heads**: docs created with the `[0u8;32]`
   placeholder head never get useful watermarks (see Q3).

## The designed flow for galvanized

```
publish (delta-only, per keystroke):
  am change chunk ──try_encrypt_content(doc, ref=change_hash, preds=deps)──▶
      EncryptedContent (+ update_op if key rotated)
      blob := KHE bytes            [durable: sedimentree blob store]
      LooseCommit { head = change hash ⟵ UNCHANGED, parents = deps ⟵ UNCHANGED }
      update_op ─▶ hive event store ─▶ SUK gossip (existing)

fetch (render path):
  verified blob (ciphertext) ─▶ decode ─▶ try_decrypt_content / causal keys ─▶
      plaintext change chunks ─▶ [author filter, 006] ─▶ topological render ─▶ merge
```

Roles stay distinct: the **sedimentree blob store is the durable ciphertext
home**; the hive's `MemoryCiphertextStore` is an arrival buffer for
undecryptable ciphertexts (re-insert from blobs after restart;
`mark_decrypted` deletes — never treat it as a cache of record).
`published_heads` bookkeeping (004-2) is unaffected: automerge heads are a
plaintext-domain concept. The 006 filter and delta publishing are
unaffected: transport parents = automerge deps = `pred_refs`, one domain
throughout.

## Decisions for Nick

**Ruled 2026-11-28: Q1 (per-change blocks), Q2 (CommitId = automerge
change hash), Q5 (upstream posture accepted). Pending confirmation:
Q3, Q4 — elaborations delivered below.**

- **Q1 — Encryption granularity — RULED (2026-11-28): (a) per-change
  blocks.** "Per-change as recommended."

- **Q2 — CommitId domain — RULED (2026-11-28): confirmed upstream
  constraint.** "Confirm as recommended." `CommitId` remains the automerge
  change hash; the ciphertext's own digest is separate so re-encryption
  after membership changes doesn't churn refs or watermarks.

- **Q3 — Real content heads — RULED pending elaboration
  confirmation.**

  **Elaboration (2026-11-28):**

  *Why the placeholder exists.* Documents are minted with
  `generate_doc(delegations, initial_heads: NonEmpty<ContentHeads>)` — the
  API requires at least one content head even for a document with zero
  content. A freshly created automerge document has **zero** changes, so
  there is literally no change hash to seed with; `[0u8;32]` was our
  stand-in. The document identity (DocumentId) is unaffected — this is
  purely about the *content-watermark* chain.

  *What heads do.* Every revocation event carries a `ContentHeads` watermark
  (`RetentionWatermark = ContentHeads<ChangeId>`): a "content is retained
  up to here" pointer used in the materializer to keep a revoked author's
  pre-revocation commits valid. Concretely: `set_content_heads(doc, heads)`
  (keyhive_core keyhive.rs:1747–1762) records the current heads, and later
  revocation events name them down the SUK gossip so every replica can
  decide "post-watermark commits by the revoked author don't count".

  *What breaks without real heads.* With a `[0u8;32]` watermark, all the
  retention machinery is inert: watermark comparisons never match real
  change hashes, so post-revocation behavior degenerates to our current
  all-or-nothing causal-stall stance. Fine for transport gates, useless for
  the watermark layer once E2EE lands.

  *The mechanics, precisely — and the creation-time wrinkle.* Real change
  hashes exist only once the document has seen its first automerge change.
  Two-phase seeding:

  1. **Creation:** the anchor commit published by the empty-document
     create path (blake3 of the anchor blob — a real, existing transport
     commit in the sedimentree) seeds `initial_heads`. That names "no
     content yet" with a commit that actually exists, rather than
     `[0u8;32]`. (If we later stop publishing anchors, fall back to
     `set_content_heads` at first edit instead.)
  2. **Every successful publish:** `set_content_heads(doc,
     real automerge heads)` — hangs off the same place we advance
     `published_heads` (004 item 2), so the two books move together.

  *Implementation:* mechanical — anchor-seed at creation, one
  `set_content_heads` call per successful publish, remove the placeholder
  where observable. No UX change.

  *Edge cases.* (a) A doc where the only content is the anchor: watermark
  names the anchor — revocations then cover everything (there is nothing
  else) ✓. (b) Concurrent editors: `set_content_heads` takes the local
  automerge heads — under a CRDT merge all replicas converge to the same
  head set, so watermarks converge too ✓. (c) Failed publishes: heads only
  advance after `Ok` ✓ (same rule as 004).

  **Recommendation: adopt the two-phase seeding above (anchor-seed at
  creation + set_content_heads per successful publish).**

  *Confirm and this lands with P0.*

- **Q4 — CGKA reader availability — RULED pending elaboration
  confirmation.**

  **CGKA, defined and with background (2026-11-28):**

  CGKA = **Continuous Group Key Agreement** — the family of protocols
  (TreeKEM and descendants) that lets a *set* of peers maintain a shared
  secret that changes as the set changes, without a central server and
  without re-keying pairwise with every member on every membership change:

  - **Group secret** — one key all current members derive. Content is
    encrypted with a key derived FROM it (per block, mixed with refs —
    keyhive: BLAKE3(`group_secret ‖ pred_refs ‖ content_ref`)).
  - **Key tree (ratchet)** — members are leaves of a binary tree; changing
    the set means changing a path in the tree, so an add/remove costs
    O(log n) re-keys instead of O(n) pairwise messages. That scaling plus
    the no-coordinator property is why a local-first p2p stack wants CGKA
    rather than per-peer keys.
  - **BeeKEM** — keyhive's specific scheme (the `beekem` crate), a variant
    of TreeKEM adapted for decentralized multi-writer groups (any member
    can perform the re-key, not a designated admin).
  - **Operations = events.** Every set change is a *signed operation* in
    a content-addressed chain: **Add** (new member's leaf: carries an
    *invitation* — the current group secrets wrapped to the new member's
    key, which is exactly why newly granted readers can decrypt content
    written BEFORE they joined), **Update** (re-key; issued when a write
    happens after membership churn), **Remove** (evict a member who no
    longer holds ≥ Read — "read hygiene": a writer REFUSES to encrypt to
    a group containing a non-reader, `EncryptError::CgkaMemberLacksRead`).
    These ops are the `Event::CgkaOperation` events galvanized's SUK arm
    already gossips and ingests; replicas replay them to rebuild the tree.
  - **Prekey + key proof** — the entry ticket for being *added*: a
    contact card publishes a prekey (one-time-ish leaf secret) plus a
    signed op proving it. The granter needs both to mint the Add op —
    otherwise the reader is silently skipped and "joins at the next
    write".
  - **Rotation at membership churn** — after an Add/Remove, the next write
    derives a new group secret, so (a) removed members lose access to
    *future* content, and (b) newly added members reach content through
    the invitation + the envelope's ancestor keys.

  *Where the limits are (from the Q5 investigation):* group keys are
  symmetric — holding them means you could also encrypt; so CGKA enforces
  confidentiality and membership (Read-boundary), **not write-permission**
  (Edit remains a materializer/transport gate — ticket Q5, ruled). And
  nothing retro-revokes: keys distributed before a revocation keep opening
  old blocks.

  *Galvanized-specific mechanics:*
  - The contact card a peer shares IS their prekey op — receiving it is
    what makes them "addable" to a doc's CGKA group. Our UI order (cards
    before grants) already satisfies the precondition.
  - If a replica granter lacks the prekey+proof, the add is *silently
    skipped* (upstream behavior) and the member joins at the next write.
  - On restart, our MemoryKeyline/MemoryKeyhiveStorage lose all events —
    the SUK sync repulls the full event set from connected peers, and CGKA
    state rebuilds by replay. Acceptable for the prototype; the persistence
    arc owns durable key state.

  **Recommendation: keep the flow as ruled-adjacent — contact cards before
  grants (UI already does), warn loudly when a grant skips a CGKA add, and
  add the smoke check "a granted Read peer decrypts pre-existing content".
  Durable CGKA state belongs to the persistence arc.**

  *Confirm and this lands with P0.*

## Decisions for Nick

*Q5 — RULED:* 

- **Q5 — Enforcement split — RULED (2026-11-28): accept the upstream
  documented posture.** "Follow Automerge's security posture" — recorded
  as: no retroactive revocation (pre-revocation ciphertext stays readable;
  the watermark materializer governs), ciphertext clear headers expose the
  change DAG (refs, predecessors) but not content, `Read` members can
  encrypt (group keys are symmetric) and **Edit enforcement stays with the
  transport gates + the 006 render filter** — no custom retro-re-key
  scheme on top, matching upstream's documented behavior.
  *(Interpretive note: "Automerge's" read as the upstream-documented
  posture — keyhive/subduction's own security properties — rather than a
  custom galvanized scheme.)*

## Implementation plan (after Q3/Q4 confirmation) — status

1. **P0 (S/M) — Seed + heads.** LANDED: `create_document(&[seed_heads])`
   seeds `generate_doc` with the anchor commit id (Q3 two-phase anchoring:
   blake3 of the fresh doc's blob at creation — the UI creates the
   DocHandle first so its save() defines the anchor); real automerge heads
   recorded via `set_content_heads` after every successful publish.
2. **P0 (M) — Seal at publish.** LANDED: `publish_document`'s full and
   delta paths seal each change via `try_encrypt_content(doc, ref =
   change hash, pred_refs = deps, bytes = change chunk)`; the blob is the
   ciphertext's KHE encoding; commit head/parents stay in the automerge
   domain (Q2); rotation `update_op`s are recorded in the hive and gossip
   via SUK automatically; `set_content_heads` advances on success.
   *Correction from the smoke (2026-11-28): the anchor is **sealed** like
   every other blob now — an unsealed plaintext anchor failed
   `EncryptedContent` decode at render and broke never-edited fetches.
   `seal_anchor` replaces `empty_anchor` (removed).*
3. **P0 (M) — Decrypt at render.** LANDED: `fetch_document` decodes each
   verified blob as `EncryptedContent`, decrypts via the hive
   (`try_decrypt_content`) into the plaintext change chunk, then runs the
   existing author filter → causal render. Ciphertexts whose keys (or doc
   membership events) haven't arrived over SUK park in
   `SyncHandle.pending_ciphertexts` and retry on the next fetch of that
   document — `DecryptError::NotFound`/`KeyNotFound` park; hard failures
   log and stall causally (same deterministic-stall semantics as 006).
4. **P1 — Restart re-insertion.** DEFERRED to the persistence arc: with
   `MemoryStorage`/in-memory hives nothing survives a restart today, so
   there is nothing to re-insert; blob-backed persistence will bring the
   arrival-buffer refill with it.
5. **P1 (S) — Error surfacing.** LANDED: distinct lines for decrypt-
   parked (key not arrived), decrypt-dropped (hard failure), and the 006
   author-filter drop.
6. **P2 (M) — Tests.** LANDED:
   `keyhive::tests::e2ee_seal_travels_via_events_and_reader_decrypts` —
   seal pre- and post-membership-churn, CGKA ops ingest via the same
   `static_events_for_agent` surface SUK uses, reader decrypts BOTH eras,
   Relay member cannot decrypt, revocation window (post-revocation v3
   undecryptable, pre-revocation v2 still decryptable — Q5). 24 crate
   tests green; workspace clean.

## Verification

- Headless unit probes (in-crate): `e2ee_seal_travels_via_events_and_reader_decrypts`
  (seal → cross-replica op ingest → decrypt both eras; Relay excluded;
  revocation window); `render_accepts_zero_op_anchor_chunks`.
- **Runtime smoke script (three peers A/B/C + optional D), post-fixes:**
  1. A: create keyhive; copy connection card. B: paste A's card, connect
     (cards arrive with the connection card ✓). C: paste A's card, connect.
  2. A: generate document, then **edit it** (type title/body) — every
     keystroke seals + publishes a change block.
  3. A: open the doc, grant C **Edit** (paste C's identity hex),
     then **type one more keystroke** — the write admits C to the CGKA
     group (grants alone don't; see KNOWN_TRAPS). Watch for
     `sync: seal rotated the CGKA key` possibly.
  4. **C: fetch the document** — expect success within the 5×1s retries:
     doc appears **editable** (can_edit true), content = A's edits.
  5. A: grant B **Relay**; type one more keystroke (re-key; B is not
     admitted — excluded by design).
  6. **B: fetch** — expect the UI error "document not found..." **by
     design**: B holds no content keys, every block parks. Proof lives in
     logs: `fetch: ciphertext parked; decryption keys not available yet`
     per block — B is a functioning relay (carries ciphertext it cannot
     read).
  7. (Optional, exploratory) True-relay hop: fourth peer D dials **B
     only**; A grants D Edit and types once; D fetches from B and should
     decrypt. If B's policy view of D converges late, also connect D↔A.
  8. Revocation window: A revokes C, edits once more; C keeps the last
     decrypted content, new edits stay undecryptable (Q5 posture).
- **RUNTIME-VERIFIED (Nick, 2026-11-28, four peers A/B/C/D):** A→C Edit
  decrypts + renders ✓; A→B Relay syncs-but-no-render ✓ (by design);
  **true relay hop: A grants D Edit, D fetches through B ONLY and
  decrypts** — B relayed ciphertext it cannot read; SUK convergence
  reaches relay-borne peers ✓. Headless suite: 24 tests green (incl. the
  007 crypto story and the anchor-materialization pin; workspace clean).

## Out of scope

Ciphertext persistence migration (belongs to the persistence arc), UI for
key state, upstream-format migration for existing in-memory data
(prototype: clean break).
