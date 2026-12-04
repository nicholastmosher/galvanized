# Handoff — cross-session continuity

> Refreshed each session. Overwrite old content — this is scratch, not record.
> Durable decisions go in `DECISIONS.md`; durable traps in `KNOWN_TRAPS.md`.

## Session: 2026-12-03 — vault persistence (008) through ticket A (003-nsh-ui-flows)

**Timeline this session (all on ticket 008 unless noted):**

1. **Doc-persistence root cause found + fixed** (Nick's smoke: vault
   persisted/unlocked, created docs vanished). Headless restart tests in
   `crates/galvanized-nsh/src/sync.rs` (`mod restart_tests`) lock the
   mechanism: commits land in redb immediately; **content keys reach the
   next session only via the vault's archive snapshot**, and doc
   creation/publish had no snapshot hook. Fix: `spawn_vault_snapshot`
   after `create_document` and after successful auto-republish. Trap
   recorded in KNOWN_TRAPS (stale-by-one-mint entry).
2. **Live-sync heads loop restored** — the RemoteHeads receiver
   (coalesce → per-doc refetch → CRDT `merge_remote`) was dropped by
   commit `420ab17f`'s boot restructure; restored from `123fcf8b`.
3. **Password masking** — `.masked(true)` + `auto_fill(NewPassword/
   Password)` on vault inputs (nsh-core 0.5.1; macOS → NSSecureTextField).
4. **Per-peer dev data dirs** — `--data-dir <path>` / `--peer <label>`
   CLI + `GALVANIZED_DATA_DIR`/`GALVANIZED_PEER` env
   (`galvanized_store::data_dir`); redb holds an exclusive per-data-dir
   file lock, so peers need separate dirs.
5. **Boot immediacy** — sweep uses `SyncHandle::materialize_local`
   (stops at the `StorageChecked` scan marker instead of the 5s
   peer-window); `create` no longer awaits relay `online()` on the boot
   path.
6. **Q5-a LANDED** — namestore + directory are real sealed app docs;
   `ensure_special_documents` (lib.rs) mints on first boot / adopts on
   restart; identification via the vault payload's
   `namestore_doc`/`directory_doc` anchors (agent decision: fails closed
   — a pointer whose doc fails to materialize degrades, never re-mints;
   alternatives considered: content-marker scan, directory
   self-reference). Petnames + contact records + warm re-dial +
   petname-decorated doc list; heads merges into the bindings. Caveat
   surfaced to Nick: the vault-pointer decision needs his confirm.
7. **Scoping (rev `ytolosvy` port study, no code)** — the `yto`-based
   workspace arc (combined ticket, consent, contacts/0 protocol,
   contacts UI) read end to end; tickets 001/002 copied verbatim into
   `docs/ai/tickets/003-nsh-ui-flows/`; NEW ticket 003 scopes the port
   with decisions D1–D6 (carrier, ticket shape, tabs, endpoint-secret
   home, rotation/notify scope, port mechanics). Discovery: the Iroh
   endpoint secret is never persisted — **the endpoint ID rotates every
   launch today**, so stored cards were already stale and warm re-dial
   could not survive restart until C lands.
8. **Ticket 003 item A LANDED (Nick ruled "go ahead with A")** —
   **one ticket**: `ConnectionCard { keyhive_id, endpoints }` (base32;
   the bytes-embedded card retired); the `galvanized/contacts/0`
   protocol (`crates/galvanized-nsh/src/contacts.rs`: CardResponder +
   `exchange`) composed onto the SAME endpoint (two ALPNs,
   ALPN-routed `handle_incoming`); the invite gate in
   `SubductionHandler::accept` (session-up-then-decide:
   `InviteRequest` oneshot; decline closes nothing-registered — xvrl's
   fix); the paste flow is unified (known contact → auto-connect +
   the fresh ticket re-aims the redial; unknown → "Add this Contact?"
   alert → register into the directory doc); the answering side's invite
   alert auto-accepts known peers; the manual contact-card generator is
   gone (cards travel live — the prekey-snapshot hook moved onto
   successful exchanges, paste-connect and warm re-dial);
   directory record schema v3 (`ticket` replaces
   `contactCard`/`connectionCard`).
   **Nick's note ruled:** the ANSWERING side never receives a ticket —
   its record holds identity only; its re-dial waits for item C
   (endpoint identity) or a symmetric ticket exchange.
9. **D1 status:** A registers contacts into the EXISTING directory-doc
   records (no carrier restructure). B needs D1 (carrier) + D3 (tabs vs
   dashboard) + D4/D5 (endpoint identity shape) confirmations.

**Verified (EXECUTED this session):**
- `cargo test -p galvanized-nsh` — **34 passed** (restart suite incl.
  `namestore_and_directory_persist_across_restart` with a ticket
  parse-back assertion).
- `cargo test -p galvanized-nsh dial_flow_two_peer -- --ignored` — the
  ported `pkol` two-peer test: ticket → verified handshake → contacts/0
  card exchange → **bilateral Admin grants after the exchange** → invite
  gate admission → stable sessions. 3.3s over the real relay.
- `cargo test -p galvanized-vault` — 8 passed; `-p galvanized-store` —
  5 passed; `cargo fmt --check` clean; `cargo check --workspace` green.
- Clippy NOT run (standing 2026-07-30 ruling).

**Handing to next session:**
- **Runtime hand verification by Nick (two peers, GUI):** exchange
  tickets both ways — consent prompts, auto-connect for known peers,
  address book persists via the directory doc across restart.
- **Ticket 003 item B** (address-book rows + per-contact page): needs
  D1 confirm (directory-doc fields ★ recommended), D3 (tabs ★ vs
  dashboard), petname assignment (`~/contacts/...`) wired to the
  namestore binding, `ConnState` bridge (on_disconnected already fires).
- **Item C** (endpoint identity: persist the endpoint SecretKey in the
  vault payload ★, explicit rotate, dial-notify; gossip is 001 decision
  1, separate ticket).
- 008 remainders: multi-peer restart/kill smoke w/ `--peer` dirs; Q2
  compact cadence; then Onomancy 002 scope ruling.
