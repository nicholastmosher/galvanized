# 011 — Change a vault's password

**Status:** REFINED — all three design questions ruled by Nick in chat
2026-12-11 (see Rulings); ready to pick up
**Depends on:** 002/008 (persistence: vault rows + session reseal — landed;
its multi-peer smoke remains, not a hard dependency of this change)

## Why

Nick (2026-12-11): we need a process for changing a vault's password.

The password is the root of the vault's confidentiality: Argon2id
(`crypto.rs:34-45`) derives the AES-256-GCM-SIV key that seals the
identity payload — Ed25519 signer key, keyhive archive, special-doc
anchors, endpoint secret — into the sqlite row (`vault.rs:114-115`).
Today there is **no way to change it**: `create` (`vault.rs:208-219`)
seals once at identity mint, `unlock` (`vault.rs:241-252`) forever expects
the same password, and `store_snapshot` (`vault.rs:357-374`) re-seals
snapshots under the session key derived at unlock. A password believed
leaked currently has no remediation short of losing the identity
(recovery does not exist — 002/012 is the complementary, harder ask).

## Current state (anchors — re-derive before leaning on)

- Row schema: `crates/galvanized-vault/src/vault.rs:114-115`
  `(vault_id, salt, nonce, ciphertext)`; `vault.rs:208-219` `create`
  (fresh salt at mint), `vault.rs:241-252` `unlock`.
- Live session: `UnlockedVault` holds `salt` + `session_key`
  (`vault.rs:97-103`), the unlock-time Argon2id derivative
  (`crypto.rs:118-121`); snapshots re-seal under it with the row's
  salt as AAD (`vault.rs:357-374`). **A password change must replace
  both salt and session key — or the next snapshot seals the row under
  a key neither password derives.**
- UI entry: vault screens (`ui/mod.rs:172-284`: create with the masked
  password pair; unlock path `437-450`) and the Settings tab
  (`ui/mod.rs:938-942`), which today hosts only endpoint settings.
- KDF parameters are `Params::default()` (noted; not this ticket's
  job). No policy on password strength exists.

## Proposal

1. **Crate API.** `Vault::change_password(&self, vault_id, current,
   new) -> Result<UnlockedVault, VaultError>`: open with `current`
   (wrong password → `VaultError::WrongPassword`), decode the payload,
   **mint a fresh salt**, seal under the new password, `UPDATE` the
   row, and return a fresh `UnlockedVault` carrying the new salt +
   session key. Select → verify → seal → update should hold together
   (sqlite transaction) so a crash mid-way can never leave the row
   unreadable by either password (INFERRED: the crate's
   single-connection pattern allows this).
2. **Live-session swap.** The UI replaces its `vault_session` with the
   returned session atomically at the same moment; subsequent
   `store_snapshot` re-seals under the new password. Zeroizing of the
   old session key happens with the returned session's drop-clone path
   already in place (`store_snapshot` clones + zeroizes per use).
3. **UI.** Settings → "Change password": confirm-current, new, confirm-new
   — the create screen's two-field + reveal idiom
   (`ui/mod.rs:251-284`). Wrong current → the existing
   wrong-password copy. The vault stays unlocked and live through the
   change; success toasts.
4. **Honest limits.** Nothing the password never encrypted changes:
   the keyhive identity and content keys are password-independent; no
   re-issue or re-share is implied. Multi-device note (INFERRED):
   each device's `vaults.sqlite` holds its own row today, so changing
   the password on one device does not change another's row — surface
   that in the UI only if it matters once 002/008's multi-device
   picture settles.

## Rulings (Nick, 2026-12-11, in chat)

1. **Fresh salt per change — ruled: yes.** A salt is per-ceremony;
   never reused even for the same password.
2. **API shape — ruled: return a new migrated `UnlockedVault`**;
   explicit swap at the caller. The in-place
   `rotate_session(new_password)` shape is declined.
3. **Strength prompt — ruled: deferred.** No minimum-length/policy
   guidance now.

## Design questions for Nick

None open — all ruled in chat 2026-12-11 (see Rulings).

## Verification

- `galvanized-vault`: change → reopen: old password fails
  (`WrongPassword`), new one opens, payload equality (signer key,
  anchors, endpoint secret intact); snapshot written after the change
  requires the new password; a change refused on wrong current leaves
  the row untouched.
- `galvanized-nsh`: extend the restart-test shape
  (`boot_after_unlock`, `sync.rs:1815`) — change password in the live
  session, snapshot, reopen with the new password, verify the
  namestore/directory materialize from the re-sealed payload.
- Runtime: UI smoke (wrong current → clean error; change → unlock
  accepts only the new password), light/dark screenshots.
