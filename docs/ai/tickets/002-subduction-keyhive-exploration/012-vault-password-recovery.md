# 012 — Vault password recovery (forgotten password)

**Status:** DRAFT — security-shaped; blocks implementation pending Nick's
ruling on the mechanism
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
nothing is implemented here until Nick rules on the mechanism.** This
ticket's job is to put the options and their costs in one place.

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

## Design questions for Nick

1. **Mechanism** — (a)+(b) as recommended, (c), or (d) later? Ruling,
   please.
2. **Recovery secret form** — memorable passphrase (lower entropy, KDF
   cost doubles) vs. a random phrase rendered for handwriting (higher
   entropy, must be stored)? Propose the rendered phrase.
3. **Shown at creation only, or with the Settings retro-fit?** Propose
   both.
4. **Kit contents** — payload JSON (self-sufficient restore onto a
   fresh device; recommended) vs. the vault.db row bytes (device-bound).
5. **Row interplay** — does enabling recovery change unlock behavior
   (e.g. `WrongPassword` copy, lockout), or stay invisible until used?

## Verification

(Design-first; implementation gates on Nick's ruling.) Once landed:
vault round trips — sealed payload + phrase on a fresh
`Vault::open` → restored identity via `KeyhiveHandle::restore` with
signer-key byte-equality; wrong phrase rejected; the kit survives
002/011's password change (its recovery seal rotated too); an end-to-end
restart test driving the forgotten-password path; runtime smoke with
light/dark screenshots of the ceremony and restore screens.
