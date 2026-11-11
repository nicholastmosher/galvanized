# 004 — UX & domain-model brainstorm for the Subduction/Keyhive/Onomancy stack

**Status:** DRAFT — brainstorming, not a spec. Everything here is PROPOSED/INFERRED unless marked otherwise.
**Depends on:** 001 (adopt), 003 (handler landed).

## Why

The handler (ticket 003) lands the transport. Before building the GPUI surface on top, we need a shared picture of what the user *does*, what they *see*, and how it maps onto the three layers (Keyhive = identity/access/E2EE, Subduction = sync, Onomancy = names).

## The password-manager mental model & what a Keyhive "ciphertext store" actually is

Your framing — a Vault is a password-unlocked container, one Vault = one Keyhive instance, password unlocks a ciphertext store — works. Being precise about the "ciphertext store":

### What Keyhive persists (from ARK "Storage layout", verified)

- `active-key-pair-2` — the **identity Ed25519 keypair**. This *is* the keyhive identity. Lose it → identity gone (no backup/recovery; ARK is explicit).
- `keyhive-db/archives/...` — compacted keyhive **archives** (membership/key-rotation state, rolled up).
- `keyhive-db/ops/...` — individual keyhive **events**, content-addressed (the append-only delegation/revocation/membership graph).
- `keyhive-db/prekey-secrets` — **prekey secrets** (BeeKEM key agreement).
- `keyhive-db/leaf-secrets/...` — rotated **document key secrets**, so sibling instances of the same identity (several devices) can decrypt history after rotation.

Two related but distinct store concepts in the Rust crates:
- **`keyhive_core::store::ciphertext::CiphertextStore`** — the encrypted **document content + key material** members decrypt. In-memory + persistent impls.
- **`subduction_keyhive::KeyhiveStorage`** — the keyhive **state** above that syncs between peers.

### Mapping to "password manager"

- The **Vault password encrypts the backing bytes** of the Keyhive storage adapter — i.e. it protects the **identity keypair** and the **leaf/prekey secrets**. Unlocking the Vault = decrypting the keyhive identity = being able to sync and decrypt.
- **Document content** is *not* encrypted by the Vault password directly. Keyhive's own key rotation (BeeKEM) encrypts content to members; Subduction syncs ciphertext. The Vault password protects the *identity keys* that unlock *participation* — it is the master password, the keyhive identity keypair is the "keychain" it guards.
- "Clearing storage destroys the identity" (ARK, verbatim) maps exactly onto the password-manager rule: lose the master password, lose the keys.

So **one Vault = one Keyhive instance = one keyhive identity (one Ed25519 keypair)**. Three layers, one password: Vault password = identity keys; Keyhive = E2EE content; Subduction = ciphertext courier.

### Open mismatch: multiple Profiles per Vault

Galvanized wants **many Profiles (personas) per Vault**; Keyhive is **one keypair per instance**. Options (open):
- (a) **One keyhive identity per Vault**; Profiles are a Galvanized convention over documents, not separate identities. Simpler; loses per-persona key isolation.
- (b) **Multiple keyhive instances per Vault**, one per Profile, all keys under the one Vault password. True personas; matches the intent; each Profile onboarded separately.
- (c) Sub-identities — Keyhive doesn't natively support; Galvanized-layer construction.

## Operations a user runs

### Identity
- **Create identity** = create a Vault (password → generate Ed25519 keypair → store encrypted). No separate identity step; the keyhive identity keypair IS the Vault's identity.
- **Unlock** = password → decrypt keyhive storage → load identity → sync. **Lock** = zeroize decrypted keys.

### Documents
- **Create document** = `repo.create2(initial_content)` via keyhive `idFactory` → keyhive DocumentId (= ed25519 vk = self-certifying Onomancy `automerge:` anchor), E2EE. `repo.create` bypasses to an *unprotected* doc — hide it (Q6).
- **Name a document**: shareable default = its `automerge:<bs58check>` anchor. Local name = petname edge in your root namestore (`~/<name>`). Global = `@dns` ceremony. See below.
- **List documents** = enumerate held Sedimentree ids (`Subduction::sedimentree_ids()`) → resolve each to best name (petname > `@dns` > bare anchor). Held-but-unnamed docs show as their anchor.
- **Edit profile document**: the profile = your **root namestore document** (the `~/` anchor). Editing it = writing petname edges into its reserved `onomancy` key (`root.bind("alice", alice_anchor)`). It's an ordinary Automerge doc synced via Subduction; its special role is that `~/...` resolution starts there.

### Sharing & membership
- **Add a member** = `hive.addMemberToDoc(doc, contact_card, Access::edit())` — rotates the doc key, nudges history decryptable. Levels: `relay < read < edit < admin`.
- **Revoke a member** = `hive.revokeMemberFromDoc(doc, member.id)`. Honest: stops *future* sync/decrypt; already-synced bytes are not recalled.
- **Public access** = `hive.setPublicAccess(doc, Access::read())` — grant to the special "public" member. "Public is a granted exception," never a default.
- **Groups** = `hive.generateGroup()` → grant group access to a doc; members inherit. A Space's members could be a group (add once, get all the Space's docs).
- **Grant sync-server relay** = `addSyncServerRelayToDoc` (only if a relay is used).

### Contact cards & the "Connection Card"

- **Generate my contact card** = `hive.active.contactCard.toJson()`. Consuming = `hive.receiveContactCard(card)` registers them so you can grant access.
- **Connection Card (your idea — validated)**: compose three things into one paste-able token:
  1. the **Onomancy doc anchor** (`automerge:<bs58check>`) for the document;
  2. your **Iroh `EndpointAddr`** (relay URL + endpoint id) so the recipient dials directly;
  3. optionally a **petname suggestion** + the **access level** you're pre-granting.
  
  Pasting = `cx.sync().dial(endpoint_addr)` + `hold(doc_anchor)` + `receiveContactCard` + optionally `bind(petname)`. One paste → full connection + document + contact. This is the rendezvous + sharing + naming bundle the current "out-of-band ticket" only half-solves. Open: the card must not leak the endpoint↔identity association beyond intent (Q3).

### Onomancy name operations (the 3 name types)
- **Doc anchor** (`automerge:3RFyJz…/foo`): free when you create a keyhive doc. Share by pasting the anchor. No ceremony.
- **Petname** (`~/john/pics`): write an edge in your root namestore doc (`root.bind("john", anchor)`). Local, private, signs under your identity, never hits the wire as a name. Resolution: greedy longest-key match walk, no backtracking, no symlinks; "partial" (unsynced target) is normal, not an error.
- **DNS name** (`@example.com/foo`): a **ceremony** via `onomancy_publish` (bind · refresh · rotate · migrate). DNSSEC-signed `TXT _onomancy.<host>` → doc id + an Onomancy certificate inside the doc. Both must agree. Verifies from baked-in IANA root KSK; no CA. The deliberate public act (ticket 002).

### Discovery
- Connection Card paste = primary first-run path.
- Petname graph: a contact's world-readable root namestore names *their* contacts (transitive; privacy: only world-readable roots).
- `@dns` names: public, memorable, DNSSEC-verified.
- Rendezvous is still open: Onomancy resolves name → doc id, NOT name → endpoint. The Connection Card's `EndpointAddr` carries the endpoint; without it, find via relay/sync server.

## How things are presented (vault metaphor)

- **Vault** = password-unlocked = one Keyhive instance. Multiple isolated Vaults supported — each a separate keyhive identity + encrypted state. Switching Vaults = switching instances.
- **Lock/unlock** = decrypt/zeroize identity keys. Locked = no sync, no decrypt; honest locked UI.
- **Documents** listed by name (petname > @dns > anchor), grouped by Space/group (open).
- **Contacts** = petname edges in the profile (root namestore) doc, under lock and key.
- **Connection Card**: a "share" affordance (generate) + a paste box (consume). Command palette is the primary entry.

### The "Space" question
Galvanized's prior Space ≈ Willow Namespace. Keyhive's ACL unit is the **document**; a **group** is the closest to a Space. Open: is a Space a keyhive Group, a Galvanized convention over a doc set, or dropped? Communal namespaces (any-key-writes) have no Keyhive analog and may not survive.

## Actions surface (command-palette, every operation)

```
actions!(sync, [
    CreateVault, UnlockVault, LockVault,
    CreateDocument, RenameDocument, BindDocumentDnsName, OpenDocument,
    AddMember, RevokeMember, SetPublicAccess,
    CreateGroup, AddToGroup,
    GenerateContactCard, ConsumeContactCard,
    GenerateConnectionCard, ConsumeConnectionCard,
    DialPeer, SyncNow,
])
```

Each action opens the relevant UI (prompt/picker/confirm) or runs directly if it has all args. Panels/buttons are shortcuts to the same actions. The command palette is the primary surface (Q8).

## Domain model

```mermaid
classDiagram
    class Vault {
        +VaultId id
        +password
        +lock() / unlock(password)
    }
    class KeyhiveInstance {
        +Ed25519Keypair identity
        +CiphertextStore store
        +Individual active
    }
    class ContactCard {
        +toJson() / fromJson(s)
    }
    class ConnectionCard {
        +EndpointAddr endpoint
        +DocAnchor doc_anchor
        +Access access
        +string petname_suggestion
    }
    class Document {
        +DocumentId id
        +SedimentreeId sedimentree
        +Access public_access
    }
    class Membership {
        +Identifier member
        +Access access
        +bool isSelf / isPublic
    }
    class Group {
        +Agent group_agent
    }
    class Name {
        <<Onomancy>>
        +AnchorKind anchorKind
        +resolve()
    }
    class Petname {
        +~/path
        +DocAnchor target
    }
    class DnsName {
        +@host/path
        +TXT record
        +Certificate cert
    }

    Vault "1" --> "1" KeyhiveInstance : password encrypts
    KeyhiveInstance --> ContactCard : signs
    KeyhiveInstance "1" --> "*" Document : governs access (E2EE)
    Document "1" --> "*" Membership
    Document "1" --> "0..1" DnsName : optional public binding
    Group --> Document : grant inherits to members
    KeyhiveInstance --> Name : root namestore = profile doc
    Name <|-- Petname : local, private
    Name <|-- DnsName : global, public (DNSSEC)
    ConnectionCard --> Document : doc_anchor
    ConnectionCard o-- ContactCard : carries giver identity
    Petname --> Document : names a doc anchor
```

**Share flow:** `CreateDocument` → `GenerateConnectionCard` (anchor + endpoint + access) → recipient `ConsumeConnectionCard` → `dial` + `hold` + `receiveContactCard` + `bind(petname)`.

**Identity across devices:** same Vault password on a 2nd device → same keyhive identity keypair decrypted → sibling instance (ARK supports this via shared leaf-secrets).

## Open design questions for Nick

1. **Profiles per Vault** — one keyhive identity per Vault (a) vs. multiple instances per Vault, one per Profile (b)? Biggest mismatch with the existing model.
2. **Space** — keyhive Group, Galvanized convention over a doc set, or dropped? Communal namespaces may not survive.
3. **Connection Card privacy** — bundle endpoint + identity + doc, or reveal endpoint later via relay? The more we bundle, the more a paste leaks.
4. **`@dns` default** — in scope for first UX, or deferred? Rec: defer; ship petnames + anchors + Connection Cards first.
5. **Relay/sync server** — run our own, use Ink & Switch's, or pure-P2P? Affects `addSyncServerRelayToDoc` + Connection Card rendezvous.
6. **Unprotected documents** — hide `repo.create`, or "advanced" escape hatch? Rec: hide.
7. **Multiple Vaults UI** — first-class Vault picker, or one-Vault-per-device for v1?
8. **Command palette as primary surface** — confirm as the design rule (you stated this; confirming).

## Out of scope

- GPUI implementation of any action (follow-on tickets).
- Willow → Keyhive/Sedimentree data migration (ticket 001).
- Vault-backed signer replacing `MemorySigner` (ticket 003 follow-on).
- `@dns` ceremony UI (deferred per Q4).

## Verification

None. Brainstorming; no code changed. Claims about Keyhive/Onomancy/Subduction are RELAYED from the ARK/Onomancy guides + source read in tickets 001–003. Re-derive against live docs before building on any specific claim.
