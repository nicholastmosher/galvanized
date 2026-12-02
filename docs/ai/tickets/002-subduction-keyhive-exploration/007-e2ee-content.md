# 007 — E2EE content: seal at publish, decrypt at render

**Status:** DRAFT — investigation complete (2026-11-28). Awaiting Nick's
ruling on Q1–Q5 before implementation.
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

- **Q1 — Encryption granularity.** (a) Per-change blocks (one sealed block
  per automerge change; matches upstream's intended model and our change-
  level commits; watermarks stay per-commit; recommended) vs (b) document-
  level sealed snapshots (coarser; breaks the causal-stall semantics the 006
  filter relies on). **Recommend (a).**

- **Q2 — CommitId domain.** Required by upstream's design: `CommitId`
  remains the automerge change hash (content ref identifies the plaintext
  version; the ciphertext digest is separate so re-encryption after
  membership changes doesn't churn refs or watermarks). The alternative
  (`CommitId := hash(ciphertext)`) breaks `EncryptedContent::digest`
  semantics, ref-derivation, watermark naming, and the causal envelope
  walk. **Recommend: confirm (a) — this is effectively a design constraint
  from upstream, surfaced for veto.**

- **Q3 — Real content heads.** `create_document`'s placeholder
  `[0u8;32]` head is replaced by real automerge change hashes
  (`generate_doc` seeds with the doc's first real change where available;
  `set_content_heads` after each publish so revocation watermarks name real
  commits). Without this, revocation retention does nothing meaningful.
  **Recommend: fold into the implementation (mechanical, no UX change).**

- **Q4 — CGKA reader availability.** A granted reader joins the CGKA group
  only if the granter holds the reader's prekey + key proof at grant time
  (our contact-card flow already guarantees this); otherwise the reader is
  silently skipped and "joins at the next write". **Recommend: keep the
  current UI order (contact cards before grants), log skipped-reader
  events loudly, and verify in the smoke that a granted reader decrypts.**

- **Q5 — Enforcement split after E2EE.** Confirmed upstream: **Read
  members can encrypt** (group keys are symmetric; there is no
  decrypt-only property), and **Edit is not enforced crypto-side** —
  write-permission stays with the transport gates (put = requestor ≥
  Relay) and the 006 render filter (authors < Edit stall causally). Relay
  members get no content keys ever (`readers()` excludes them) but do
  relay ciphertext and CGKA ops — this is exactly our `KeyhivePolicy`.
  Pre-revocation ciphertext stays decryptable post-revocation (no
  retro-revoke) — consistent with our watermark-approximate stance. Also
  note: ciphertext clear headers expose the ref DAG (which change, which
  predecessors) but not content. **Recommend: accept all three as the
  documented security posture of this arc.**

## Implementation plan (after rulings)

1. **P0 (S/M) — Seed + heads.** `create_document` keeps minting a doc id;
   real heads wired at first publish (`set_content_heads`); placeholder
   head removed where observable.
2. **P0 (M) — Seal at publish.** `publish_document` delta path: per change,
   `try_encrypt_content(doc, ref = change hash, pred_refs = change deps,
   bytes = change chunk)`; blob = KHE bytes; `update_op` recorded into the
   hive event store (SUK gossips it); the full-history path seals
   per-change identically.
3. **P0 (M) — Decrypt at render.** `fetch_document`'s collect loop: for
   each verified blob, decode `EncryptedContent`, decrypt via the hive
   (direct try, or causal from stored keys; undecryptable-but-authorized
   ciphertexts go to the arrival buffer for later key arrival, and stall
   causally in the rendered set — same deterministic-stall semantics as
   006, with decrypt-specific log lines).
4. **P1 (S) — Restart semantics.** On startup, re-insert stored blobs into
   the `MemoryCiphertextStore` (arrival-buffer role) so late CGKA keys can
   revive them; `known_decryption_keys` is memory-only and acceptable to
   lose (blobs persist).
5. **P1 (S) — Errors surfaced.** Distinguish decrypt failures from denial:
   render filter drops log `author < Edit`; decrypt failures log
   `KeyNotFound` (key not arrived yet) — distinct, per the error-visibility
   rule.
6. **P2 (M) — Tests.** Hive-level: seal → cross-replica op ingest →
   decrypt (mirror upstream `late_reader_decrypts_after_membership_churn`);
   Relay member cannot decrypt; pre-revocation content decrypts,
   post-revocation doesn't; round-trip seal/decrypt byte-path through the
   existing materializer.

## Verification

- Headless unit probes (Hive-level, in-crate): the seal/open round trip,
  CGKA-op travel via `KeyhiveAccess::event` APIs, Relay exclusion,
  revocation window.
- Runtime smoke (two peers): Read-granted peer decrypts + renders live;
  Relay-granted peer syncs ciphertext but cannot render (decrypt error
  lines); a post-grant edit round-trips after escalation. Revoke → new
  content undecryptable to the revoked peer; pre-revocation content still
  present (documented stance).

## Out of scope

Ciphertext persistence migration (belongs to the persistence arc), UI for
key state, upstream-format migration for existing in-memory data
(prototype: clean break).
