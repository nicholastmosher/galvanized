# 012 — Vault password recovery (forgotten password)

**Status:** REFINED — mechanism ruled by Nick in chat 2026-12-11 (see
Rulings); ready to pick up once 002/011 implements. One non-blocking
implementation-time check remains (Rulings, final item).
**Depends on:** 002/011 (the change/re-seal ceremony this composes)

## Why

Nick (2026-12-11): we need a recovery process for when a vault's password
is forgotten.

This is the hardest ask of the batch. The vault password protects the
identity's root of authority, and the stack's honest stance so far is
"lose the master password, lose the keys" — Keyhive explicitly has no
backup/recovery for the identity keypair (002/009's ARK relay), and the
password-manager mental model 002/009 ratified inherits exactly that.
**Any recovery mechanism therefore weakens the primary guarantee
(password-only access to the identity) and is a deliberate trade:
nothing is implemented here until Nick rules on the mechanism — ruled
2026-12-11, see Rulings. This ticket's job is to put the options and
their costs in one place.

## Current state (anchors — re-derive before leaning on)

- The protected material is the vault payload
  (`crates/galvanized-vault/src/vault.rs:36-55`): `signer_key`, the
  keyhive archive, the special-doc anchors, the endpoint secret —
  sealed by Argon2id → AES-256-GCM-SIV under the password
  (`crypto.rs:34-45`; `vault.rs:208-219`), in the device's sqlite row
  (`vaults.sqlite`, `vault.rs:114-115`).
- **No weaker-seal copy of anything exists today** (searched
  2026-12-11: `crypto.rs` carries exactly one seal/open path; no
  recovery file, no escrow field, no phrase in `VaultPayload`).
- The restore primitive that a recovery would target —
  `KeyhiveHandle::restore(signer_bytes, archive_bytes)`
  (`keyhive.rs:167-175`) — exists for *decrypted* material (the boot
  path uses it after unlock); recovery is about producing those bytes
  without the password.
- 002/011 (change password) is the complementary always-possible path;
  recovery is for the row you can no longer open.

## Options on the table (all INFERRED sketches — none chosen)

- **(a) Recovery file.** At creation (and a Settings retro-fit wizard for
  existing vaults), also write a `.recovery` file: the payload sealed
  under a distinct key derived from a user-held **recovery phrase**.
  Restore = load the file + phrase → `KeyhiveHandle::restore` → mint a
  fresh row. Self-sufficient off-device (the vault.db row is not
  required); losing the file costs nothing; the phrase must be stored
  by hand. Honest cost: the file is as brute-forceable as the row if
  the phrase is weak — the phrase's entropy is the protection.
- **(b) Dual seal on the row.** The row gains a second
  `(salt2, nonce2, ciphertext2)` pair: the same payload sealed under
  the recovery key. Recover = decrypt seal 2, restore, re-seal under a
  new password (composes 002/011). Compact, but the recovery secret
  opens ciphertext that lives beside it — fine only if the phrase is
  stored off-device anyway.
- **(c) Key-wrap inside the row.** Store the payload's current sealing
  key wrapped under a recovery-derived key. Password changes (011)
  re-wrap; recovery unwraps and re-seals. Simplest; weakest posture:
  row + phrase defeats the password. Preferable only if (a)'s file is
  refused.
- **(d) Social / sharded.** Split recovery material across paired
  contacts or K-of-N shares (over 006's authenticated side channel or
  offline). Resilient to device loss, but couples identity recovery to
  the contact graph and its own protocol — a separate arc, not this
  one's v1.

Privacy posture, honest: (a)/(b)/(c) transmit nothing ever — recovery is
a purely local ceremony; (d) moves identity-recovery material through the
network and other people, a categorically bigger decision.

## Recommendation (INFERRED — Nick rules)

Ship **(a) + (b) as one mechanism**: a user-held recovery phrase whose
derived key seals the payload — as an exported file (portable) and
optionally as the row's second seal (convenience). Ceremony: shown once
at creation with copy/export + a "write this down" confirmation gate;
retro-fit via Settings (composes 002/011's re-seal). Restore UX: the
unlock screen's forgotten-password link → phrase entry → identity
restored into a fresh row; endpoint secrets and anchors come back with
the payload (they are payload bytes today, `vault.rs:36-55` + recorded
`record_*` fields).

## Rulings (Nick, 2026-12-11, in chat)

**Mechanism — ruled: options (a) + (b) as one mechanism — in-row dual
seal plus an exported kit — with the following five deltas.**
(c) key-wrap declined; (d) social/sharded stays deferred.

1. **Sealed material — the full `VaultPayload`, not just the signer
   key.** `KeyhiveHandle::restore` requires `archive_bytes` alongside
   `signer_bytes` (`keyhive.rs:167-175`; the archive↔signer binding
   fails mismatched snapshots), and the payload also carries the
   endpoint secret and the namestore/directory anchors — none
   derivable from the signing key. Both holders (the row's second
   seal and the kit) envelope the same full payload; the kit is
   self-sufficient payload JSON, superseding the "private key
   ciphertext" framing from the initial proposal.
2. **Phrase form — random-rendered, never user-chosen, with an
   explicit entropy floor (≥ 6 words ≈ 77 bits from a 7776-list;
   render 7–8 words ≈ 90–103 bits).** Canonical form: lowercase
   wordlist words, single spaces, NFC — reject other input rather
   than auto-normalize. Unlock/kit copy states plainly: the phrase
   is a second password for this identity; anyone holding it can
   take over.
3. **Both holders live: the in-row dual seal co-seals on every
   `store_snapshot`; the kit is the point-in-time export.** The
   recovery seal key derives once per unlock (one extra Argon2id)
   and caches beside the session key, zeroized on drop — the
   existing `store_snapshot` clone+zeroize pattern. Payload drift
   never strands the second seal; a stale kit only loses
   post-export changes (nudge: "re-export after significant
   changes").
4. **Password change is orthogonal to recovery.** 002/011's change
   re-seals only the primary seal (fresh salt, per its ruling); the
   phrase seal and any existing kit stay untouched — no kit rotation
   on password change, superseding the earlier verification note.
5. **Kit envelope — versioned self-sufficient JSON:** version,
   in-band Argon2id params (memory/time/lanes) so KDF bumps don't
   strand old kits, fresh salt, GCM-SIV nonce, AAD = version string
   (+ optional verifying key), `created_at`, and the public
   verifying key so restore displays "this kit restores identity X
   (fingerprint…)" and refuses mismatches.

**Ceremony shape (ruled):** minting and phrase rotation are
password-gated — a locked row cannot mint recovery material. Phrase
shown once with copy/export + a confirmation gate; never persisted
or logged, zeroized after use. Kit storage guidance points
off-device (cloud acceptable — self-contained ciphertext). Row +
phrase can rewrite the password without the old one — accepted as
the cost of dual sealing (inherent to (b); (c) is strictly worse).
Restore: unlock-screen "Forgot password?" link (only when a second
seal exists) → phrase + kit-or-row → verify verifying-key
fingerprint → choose a new password → fresh row with a fresh salt →
the existing boot path re-materializes the special docs from the
restored anchors. **Kits are permanent escrow:** the signer key
does not rotate in this stack, so every kit ever minted stays valid
until identity rotation (a separate, much bigger mechanism); the
ceremony copy carries this. Opt-out at creation ("skip —
password-only") keeps the posture opt-in; the Settings retro-fit
wizard composes 002/011's re-seal (entry point: both, per the
proposal).

**Open at implementation (non-blocking): stale-archive CGKA
semantics.** Whether restoring a stale or fresh-empty archive still
decrypts content sealed to past member material needs a
keyhive-core check before the restore UI lands; the in-row dual
seal is immune (always the current payload), so this affects only
old kit files. Resolve by reading the CGKA rebuild path; if stale
kits are unsafe, restore warns (or requires a current re-export)
rather than silently proceeding.

## Design questions for Nick

None open — all ruled in chat 2026-12-11 (see Rulings; the
stale-archive check is an implementation-time item, non-blocking).

## Verification

(Once landed; the mechanism is ruled — see Rulings.) Vault round
trips — sealed payload + phrase → fresh restore via
`KeyhiveHandle::restore` with signer-key byte-equality AND
archive/anchors/endpoint-secret equality (the kit envelopes the
full payload); wrong phrase → clean AEAD-failure error, no lockout;
**password change is orthogonal** — after a 002/011 change, the
phrase seal and any existing kit still open, and the row's dual
seal is current again on the next `store_snapshot`; end-to-end
restart test driving the forgotten-password path (row second-seal
and kit-file variants); restore refuses tampered version/AAD and a
verifying-key mismatch; stale-kit handling decided per the
Rulings' keyhive-core check before the restore UI lands; runtime
smoke with light/dark screenshots of the ceremony and restore
screens.
