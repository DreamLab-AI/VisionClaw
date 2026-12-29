---
title: Identifier Taxonomy
doc_id: VC-IDENTIFIERS
version: 0.1.9
status: draft-for-ratification
verified_commit: 
changelog:
  - "0.1.9 (2026-12-29): `agentbox` names are documented as legacy names that the code still uses; VisionClaw owns the digest format and the kind map since Agentbox was retired. No grammar changed."
  - "0.1.8 (2026-12-29): line citations of the `execution` and `candidate` rows refreshed. Other citations of `src/uri/mod.rs` here are older. No grammar changed."
  - "0.1.7 (2026-12-28): new kind `candidate` (ADR-2280, proposed; ADR-2021), an unscoped question about public pages, with its row and paragraph in section 1. No other grammar changed."
  - "0.1.6 (2026-12-24): `OntologyMutationService` is removed (ADR-2267), and with it its `execution:propose-*` mint. No grammar changed."
  - "0.1.5 (2026-12-24): stored node ids described; each sync reports different pages that share one. No id changes."
  - "0.1.4 (2026-12-23): line citations refreshed on the merged tree; no rule changed."
  - "0.1.3 (2026-10-30): PROPOSED only, nothing implemented. ADR-2157 and ADR-2161 add a Proposed section: the urn:visionclaw:room:nip29-<32 hex> form, its single mint room_from_group() and room binding registry, and the urn:visionclaw:dataspace:<node-key-hex>:<space-id> grammar (the node key held by agentbox only; audit round 2 recorded). Current state, Invariants and verified_commit are untouched. Drafted against e74bcddc7."
  - "0.1.2 (2026-09-06): Remediation — 2026-09-05 section: Wave 3 ADRs (2094–2101, 2061, 2071, 2085; proposed 2102–2105) and the ledger/diagram re-verification landed in 2cf222406 — re-verified at "
  - "0.1.1 — corrected presence_actor room-URN citation (test, not live emission), Invariant 6 debug_assert/release-truncation caveat, qualityScore CURIE-in-comment framing"
sources:
  - src/uri/mod.rs
  - src/utils/binary_protocol.rs
  - src/types/user_context.rs
  - src/services/nostr_identity_verifier.rs
  - src/handlers/enrichment_proposals_handler.rs
  - src/domain/broker/precedent_registry.rs
  - docs/adr/ADR-074-D2-supersession-multikey-convergence.md
  - docs/adr/ADR-125-did-nostr-multikey-convergence.md
date: 2026-08-31
---

# Identifier Taxonomy

## Purpose

One ground-truth grammar for every identifier the VisionClaw substrate mints,
persists, resolves and renders — reconciling the four coexisting grammars
(semantic IRI, operational URN, sovereign identity, wire node-ID) against what
the code actually emits.

## Current state

There are **four** identifier planes in live code. They are distinct address
spaces, not competing conventions; each is emitted by different subsystems.

### 1. Operational URN — `urn:visionclaw:*` (the durable persistence identifier)

The converged minter is `src/uri/mod.rs` (`NS = "urn:visionclaw"`,
`src/uri/mod.rs:41`). It is fail-closed: every durable ID **must** go through a
typed constructor; ad-hoc `format!()` is prohibited (`src/uri/mod.rs:33-35`).
There is deliberately **no** `urn:visionclaw:agent` kind — an agent's identity
*is* its DID (`src/uri/mod.rs:26-27,51-52`).

| Kind | Grammar | Scope | Minter |
|------|---------|-------|--------|
| `concept` | `urn:visionclaw:concept:<domain>:<slug>` | domain-scoped shared ontology class | `concept()` `:229` |
| `kg` | `urn:visionclaw:kg:<hex-pubkey>:<sha256-12>` | owner-scoped, content-addressed KG node | `kg()` `:242`, `kg_with_address()` `:255` |
| `bead` | `urn:visionclaw:bead:<hex-pubkey>:<sha256-12>` | owner-scoped, content-addressed | `bead()` `:265`, `bead_with_address()` `:284` |
| `execution` | `urn:visionclaw:execution:<sha256-12>` | **unscoped** — owner travels in `owner_did` | `execution()` `:256`, defined in `crates/visionclaw-domain/src/uri.rs:48` |
| `candidate` | `urn:visionclaw:candidate:<sha256-12>` | unscoped question about public pages; not a graph node; never sent to anyone who may not see the candidate (ADR-2280) | `candidate()` `:261`, defined in `crates/visionclaw-domain/src/uri.rs:60` |
| `group` | `urn:visionclaw:group:<team>#members` | team-scoped membership ref | `group_members()` `:298` |
| `room` | `urn:visionclaw:room:<sha256-12>` | unscoped XR presence room | `room()` `:308` |
| `avatar` | `urn:visionclaw:avatar:<hex-pubkey>` | identity-bound 1:1 with a DID | `avatar()` `:313` |

`candidate` hashes the versioned, length-prefixed bytes that ADR-2280 sets out: kind, pages and subject, never the
generation or the method. The store keeps the full SHA-256 and refuses two questions under one id.

Content addressing is `sha256-12-<12 lowercase hex>` — the first 6 bytes of a
SHA-256 digest, as the `sha12()` helper of the retired Agentbox also produced
(`content_address()` `:179`; verified against the hand-computed vector
`sha256-12-b94d27b9934d` for `"hello world"`, `:582`). Owner scope is always the
**64-char lowercase-hex BIP-340 x-only pubkey, never bech32 npub**
(`is_pubkey_hex()` `:136-140`; `src/uri/mod.rs:31`).

Live emission sites confirm the grammar in production, not just tests:
`urn:visionclaw:execution:*` and `urn:visionclaw:kg:<pk>:*` in
`enrichment_proposals_handler.rs:89-91,697-702`;
`urn:visionclaw:concept:bc:*` in `precedent_registry.rs:47-50`.
The `urn:visionclaw:room:*` grammar is exercised by `RoomId::parse` but only
under test at `presence_actor.rs:637` (inside `#[cfg(test)] mod tests`, opened
at `:582`); it is not a production emission site.

### 2. Semantic IRI — `vc:{domain}/{slug}` (RDF display / JSON-LD)

The `vc:` CURIE prefix is a **presentation form for RDF triples**, not a minted
persistence key. In code it appears only as property/predicate CURIEs
(`vc:referencedBy` in `elevation_actor.rs:510`; the `vc:qualityScore`
provenance is noted in a source comment at `client_filter.rs:61`, which
consumes the expanded `qualityScore` key — the CURIE itself is not emitted as
a literal there), i.e. as the JSON-LD `@context` expansion of the
ontology namespace. The `{domain}/{slug}` *subject* form of legacy ADR-100 is
**not independently minted** — the durable subject is the `urn:visionclaw:concept`
above, and `vc:{domain}/{slug}` is its human/RDF rendering. Legacy `urn:ngm:graph:*`
named graphs remain the persistence named-graph IRIs and are not rewritten
(`src/uri/mod.rs:464-466`).

**Reconciliation with the §1 kind table (2026-09-05, ADR-2105 pass).** The two
sections describe different planes and must not be read as competing kind lists.
**No row of the §1 kind table mints `vc:{domain}/{slug}`, and none ever will**: §1
enumerates the eight typed constructors of the durable persistence plane, and the
only concept-bearing member is `concept` →
`urn:visionclaw:concept:<domain>:<slug>`. §2 is a *rendering* plane, not a minting
one — a `vc:` CURIE is produced by JSON-LD `@context` expansion at presentation
time and is never allocated, stored, compared or joined on. Operationally: a `vc:`
CURIE must never appear in a persisted subject position, a database column, a wire
identifier or a cross-store join key; where one is observed there, the durable
`urn:visionclaw:concept` is the identifier and the CURIE is its rendering. The
`{domain}/{slug}` *subject* grammar of legacy ADR-100 is superseded by this
document, which is why it has no kind-table row rather than a row marked
unimplemented. Raised by diagram note VC-23.9
(`docs/diagrams/visionclaw/23-identifiers-urn-did-sha12.md` in the VisionFlow estate tree (see `docs/diagrams/README.md`)), which read the
absence of a row as an unreconciled gap.

### 3. Sovereign identity — `did:nostr:<hex-pubkey>` + display npub

Identity is a DID, minted by `did_nostr()` (`src/uri/mod.rs:220`), prefix
`did:nostr:` (`:47`). The DID **body is the 64-char x-only hex pubkey**; this is
the canonical, comparison-stable identity. The verifier reconstructs the DID
solely from the verified event pubkey and never trusts a claimed field
(`nostr_identity_verifier.rs:73-105`). `did:nostr` carries no `Kind`
(`src/uri/mod.rs:307`).

Display encoding: the bech32 `npub1…` form is a **UI-only rendering** of the
same key (`user_context.rs:16`). Grammar rule: **hex is canonical everywhere in
storage/URN/DID; npub is display-only**. The two are never mixed in a persisted
identifier.

The DID **document** (not the DID string) is governed by the Multikey form
below — see Known divergences for the ADR-074-D2'/125 reconciliation.

### 4. Wire node-ID — sequential `u32` with type flag bits (live protocol)

Live nodes on Protocol V3 (52B/node) carry a compact `u32` ID, not a URN.
Layout (`src/utils/binary_protocol.rs:14-25`):

| Bits | Mask/flag | Meaning |
|------|-----------|---------|
| 31 | `AGENT_NODE_FLAG = 0x80000000` | agent node |
| 30 | `KNOWLEDGE_NODE_FLAG = 0x40000000` | knowledge node |
| 26–28 | `ONTOLOGY_TYPE_MASK = 0x1C000000` | ontology subtype (only when `GraphType::Ontology`): `0x04000000` Class, `0x08000000` Individual, `0x10000000` Property (`:19-21`) |
| 0–25 | `NODE_ID_MASK = 0x03FFFFFF` | the ID, 0 … 67,108,863 (2²⁶−1) |

IDs are sequential `u32` from a `NEXT_NODE_ID` atomic counter. Every encoder
branch routes through `enforce_wire_id_bounds` (`:182`), which masks the ID
into wire range via `remap_wire_id` (`:214-216`) and, on overflow, emits an
`error!` naming the class and both IDs. This holds in **all** builds, the
untyped fallback branch included (`NodeClassFlags::stamp`, `:427`); the retained
`debug_assert!(node_id <= NODE_ID_MASK)` (`:183-189`) is a development aid that
fails fast at the offending call site, not the bound itself — ADR-2024,
ADR-2070. An over-range ID is still masked (and therefore aliases another node),
but it is never silent. Decode strips via `& NODE_ID_MASK` (`get_actual_node_id`, `:242-244`). This is
an **ephemeral render-plane ID** — it maps to a durable `urn:visionclaw:kg:*` in
the graph store, not the reverse.

**Stored node id.** The store knows a page by a 31-bit hash of its slug (`NodeIdHasher::derive_id`), and each load gives
it a wire number (ADR-2252, point 15). Two different pages can have one stored id: names that differ only in case,
accents or punctuation, or a hash collision (about 2 % likely for one pair among 10,000 pages). So do two files of
one identity, such as `Ns/Page.md` and the older `Ns___Page.md`. Only one of them is in the graph then: a `knowledge/`
page before others, otherwise the public file that has it already, and else the first by path
(`services/page_claims.rs`). A class page that says `public: false` has the node only if no file is public.
When the file with the node is deleted or made private, the next public one gets the node in the same sync, for good.
When its frontmatter cannot be read (a typing error), the node waits for it, out of the graph.
The class of the former file goes when another one takes its node, and the new file brings its own.
Renaming a file makes a new one, so another file of the group may take the node then. In a store from before this
rule, and after the settings database was lost, the first by path has it after the next sync. A sync that cannot read its records changes nothing and fails.
Pins and settings go by identity and hold no text of a page: they stay between two files of one identity, and not
between different pages. A share stays with the file. For that a node carries the token of its file
(`file_token`), a random value; which file it stands for is only in the server's settings database.
After a loss of that database, or a restore from an older copy, the next sync reads the files again and gives their
nodes new tokens. A node whose token nobody knows and that no listed file claims was of a deleted file, and goes. It
stays, and the answer of the sync says how many there are, if not every page was listed and read, if a base path lists
no page, or if there are more of them than of the pages that are there. A node without a token never goes this way.
So if the database is lost while files are missing from the vault, up to half of the pages can go, provided that every
base path still lists one: 50 missing of 100 go, 51 stay. The pages come back with the next sync that lists their files.
Their pins do not, and their saved places are lost once the running engine has saved its layout without them
(ADR-2252 point 13); the pages are placed anew then.
Every sync looks for this over the whole corpus, except for a page and its `working/` twin. The log gives the
number of files, their names at debug level; the answer of the sync names those that are public (`pages_sharing_a_node`). Renaming a file cures it. Ids are not changed to avoid it, since pins, positions and links use them.

### Cross-substrate mapping (legacy `urn:agentbox:*` → VisionClaw)

**These are legacy names, still in force.** Agentbox, the runtime that minted `urn:agentbox:*`, was
retired on 19 December 2026. The scheme, the function `cross_from_agentbox()` and the field
`agentbox_urn` keep their names because stored provenance and the wire use them: VisionClaw still
parses these URNs on `/wss/agent-events`, and still mints the `event` kind for assertion versions
(`crates/visionclaw-adapters/src/provenance_writer.rs`) and the `decision` and `activity` kinds for
recorded decisions (`src/services/decision_service.rs`).

VisionClaw embeds [the version 1.1.0 contract](../src/uri/federation-kinds.json)
from the URI source directory. The paths inside its description are those of the
original build and no longer exist. Run
`scripts/tests/test-federation-contract.sh` to check the pinned bytes and build
inputs. There is no second translator to keep in step any more: this copy is the
contract. Preserve the fixture rows when you change it.

`cross_from_agentbox()` (`src/uri/mod.rs`) is the federation boundary
translator.
Closed kind map:

| Legacy source | VisionClaw target | Note |
|-----------------|-------------------|------|
| `did:nostr:<pk>` | `did:nostr:<pk>` | already converged, passes through (`:674-683`) |
| `urn:agentbox:agent:<pk>:*` | `did:nostr:<pk>` | identity is the DID (`:692-695`) |
| `urn:agentbox:activity:*` | `urn:visionclaw:execution:<sha256-12>` | unscoped (`:696`) |
| `urn:agentbox:thing:<pk>:*` | `urn:visionclaw:kg:<pk>:<sha256-12>` | owner-scoped (`:697-700`) |
| `urn:agentbox:bead:<pk>:<sha256-12>` | `urn:visionclaw:bead:<pk>:<sha256-12>` | structural crossing — both grammars are already `<pubkey>:<sha256-12>`, so the existing content address is preserved rather than re-hashed (`:701-712`, `bead_with_address()` `:284`). Added by ADR-2072 |
| `urn:agentbox:memory:*` | *(none — returns `None`)* | needs `{domain,slug}` elevation absent on hot path (`:713`) |
| any other kind | *(none)* | closed-map discipline (`:713`) |

### Dual-read legacy resolution

`parse()` (`:509`) is converged-only and **rejects** `urn:ngm:*`. `parse_dual()`
(`:619`) additionally resolves persisted legacy `urn:ngm:node|edge|domain|graph:*`
IDs as `ParsedUri::LegacyNgm`, carried opaquely so old IDs keep resolving without
re-minting. Every resolve/lookup surface must call `parse_dual`; every mint/validate
surface must call `parse` (legacy ADR-105).

## Known divergences & open items

- **DID-document form: ADR-074-D2' vs ADR-125.** Resolved, not a conflict in
  code. **Canonical single form = ADR-074-D2' §1** (`ADR-074-D2-...md:33-54`): a
  two-context (`w3id.org/did` + `w3id.org/nostr/context`) document with a top-level
  `DIDNostr` type, a single `Multikey` verificationMethod
  (`publicKeyMultibase = "fe70102" + hex`, id `#key1`), and `service: []`. ADR-125 is
  the per-repo enactment and remains in force; 074-D2' is the lead-architect statement
  that governs on conflict (`ADR-074-D2-...md:9`). The DID **string** body is I1-stable
  (byte-identical hex before/after — `:142-144`). The **2019 shape**
  (`SchnorrSecp256k1VerificationKey2019` + `publicKeyHex`, `secp256k1-2019/v1` context,
  populated default `service`) is now **invalid** (`:64-69,170`). Emitter drift is open:
  forum `did-v1.jsonld` was recorded as still emitting the 2019 shape (`:197,204,247`; not
  re-checked on 2026-12-29). `solid-pod-rs` is at target.
- **`vc:{domain}/{slug}` is not independently minted.** Legacy ADR-100 describes it as
  a subject grammar; live code emits it only as an RDF predicate CURIE. The durable
  subject is `urn:visionclaw:concept`. Flag: reconcile ADR-100 prose to
  "presentation of the concept URN".
- **Owner-scoped sovereign form `visionclaw:owner:{npub}/kg/...` (legacy ADR-050) is
  not emitted.** No occurrence in `src/` or `crates/`. Owner scoping is carried by the
  hex pubkey segment of `urn:visionclaw:kg:*`, not by an npub path. ADR-050 grammar is
  superseded by the URN grammar in code.
- **Minted URNs may return null (legacy ADR-063).** `cross_from_agentbox` returns
  `None` for `memory` and unknown kinds (`:711-713`); callers must record the raw
  string + unmapped marker rather than a synthetic ID. `bead` no longer falls into
  this arm — **Resolved — ADR-2072 (2026-09-05)** — it now crosses structurally
  (see the cross-substrate mapping table above).
- **Invariant 7 (`parse` rejects `urn:ngm:*`, `parse_dual` accepts it) is deliberate, not drift — DELIBERATE (2026-09-05).** It is a mint-vs-resolve split: `parse` refuses the retired namespace so no *new* durable ID can be minted under it, while `parse_dual` accepts it so IDs persisted before the ADR-105 cutover keep resolving. The two are meant to disagree, and collapsing them in either direction would either strand legacy IDs or re-open minting. Same review pass: the cross-substrate kind list became an artefact that `cross_from_agentbox` derives from (`include_str!("federation-kinds.json")`, in `src/uri/` since December 2026), which shifted every `src/uri/mod.rs` citation in this document by roughly +125 lines — the mapping table above and the `:711-713` / `:650` references are stale by offset, not by content, pending a re-derivation pass by the owning lead.
- **npub vs hex mixing risk.** `user_context` stores npub as the "primary user
  identifier" (`user_context.rs:16`) while the URN/DID layer is hex-canonical. No
  automatic conversion is enforced at that boundary — audit that npub never leaks into
  a persisted URN.
- Identifier-grammar reconciliation across legacy ADR-100/105/050/053/063 is recorded
  as an open governance item; this document supersedes their prose where code diverges.

## Proposed (ADR-2157, ADR-2161; proposed, not implemented): space-bound room and data-space URNs

Nothing below exists in code at `e74bcddc7`. The `room` row in §1 is still the only live room grammar.

| Form | Grammar | Mint | Parsers to extend |
|------|---------|------|-------------------|
| `room` (space-bound) | `urn:visionclaw:room:nip29-<32 lowercase hex>` | `room_from_group()` in `src/uri/mod.rs`, the only constructor | `Kind::Room` arm at `src/uri/mod.rs:598-604`; `RoomId::parse`, `crates/visionclaw-xr-presence/src/types.rs:42` |

- The 32 hex are the first 16 bytes of SHA-256 over: the 24 ASCII bytes `visionclaw/room/nip29/v1`, the 32 raw bytes of the pinned home key, a `u16` big-endian group-id length, then the group id's UTF-8 bytes (`[a-z0-9_-]{1,255}`). Golden vector (required): key `00 01 … 1f`, group id `general` gives `urn:visionclaw:room:nip29-e5488c85b92647026b5d54e422122a6f`. The home key is in the input, so a host rename keeps the URN and a fork (new home key) is a different room.
- **Registry.** `room_from_group()` is also the only writer of a server-side registry `nip29-` URN to (pinned home key, group id). A well-formed URN absent from it is rejected, and an unbound `sha256-12` room is still allowed as presence only: never voice, an authenticated DID, the member cap (`presence.bound_only` defaults to false and becomes true when P2 activates).
- There is no move and no alias. A change of home key (or group id) is a fork: a new room, fresh admission, nothing carried over. A hostname or endpoint change under the same pinned key is not a fork (ADR-2157).
- The `sha256-12` room form stays valid and unchanged for rooms not bound to a space, so Invariant 3 still holds: `nip29-` is a separate form, not a longer `sha256-12`. Invariant 2 applies: no ad-hoc `format!()` for the new form.
- Why not `sha256-12`: 48 bits and no relay identity in the input (two relays' `h=general` collide). Why not `urn:visionclaw:group:<team>#members`: it is team-scoped and names a membership, not a place.
- The 16-byte `wire_hash` in the 0x43 header stays an FNV routing key (`types.rs:62-78`); it is not a security boundary and does not change.

### Data-space URN (ADR-2161, proposed)

> **Current state, 2026-12-29.** Do not build this form as written: it gives the node key and the first change to the kind map to Agentbox, which was retired on 19 December 2026. Who holds the node key is the owner's decision (ADR-2161, current-state note). The text below is the proposal as it was made.

| Form | Grammar | Mint | Notes |
|------|---------|------|-------|
| `dataspace` | `urn:visionclaw:dataspace:<node-key-hex>:<space-id>`; `<node-key-hex>` is 64 lowercase hex (the home's node federation key, agentbox ADR-2162), `<space-id>` is `[a-z0-9-]{1,48}` | one typed mint and parse in `src/uri/mod.rs` (ADR-2021) | a federation `dataspace` kind in `federation-kinds.json`, added by agentbox first (amends the ADR-2061 closed map). A remote URN is an opaque reference and is never dereferenced into local storage |

The URN embeds the one node federation key, which is held by agentbox (VisionClaw holds none and signs through its socket), so the URN names its own authority: a retraction of it is accepted only from an envelope authenticated by that key. Rotating the key is a new node identity and new URNs; the old key retracts its URNs first and links are not migrated.

The URN is a closed `<content-ref>` form for the forum's `volume` refs (forum ADR-2032 D2, the closed reference set): this, `urn:visionclaw:codescape:<scene>`, or a path on the home's own node. Invariants 2 and 3 apply: no ad-hoc `format!()`; hex is canonical.

## Invariants (must not silently change)

1. **Hex is canonical; npub is display-only.** No persisted URN, DID or ACL entry ever
   contains a bech32 npub.
2. **Durable IDs are minted only through `src/uri/mod.rs` typed constructors.** No
   ad-hoc `format!()` for `urn:visionclaw:*` (`:33-35`).
3. **Content address = `sha256-12-` + 12 lowercase hex** (6 bytes), byte-identical to
   the legacy `sha12()` helper. Changing the truncation length breaks joins with stored identifiers.
4. **`did:nostr` body is byte-stable** across DID-document format changes (I1).
5. **No `urn:visionclaw:agent` kind** — identity is the DID.
6. **Wire node-ID is 26-bit** (`NODE_ID_MASK`); bits 26–31 are reserved for type flags.
   Exceeding 2²⁶−1 is caught only by `debug_assert!` (`:118-123`) and so panics in
   debug builds only; release builds silently truncate via the always-applied
   `& NODE_ID_MASK` (`:125,136`). **Open hardening item:** promote the guard to a
   runtime check (`assert!`/`Result`) so over-range IDs cannot silently corrupt in
   release. Callers must never rely on IDs above `NODE_ID_MASK`.
7. **`parse` rejects `urn:ngm:*`; `parse_dual` accepts it.** Mint paths use `parse`,
   resolve paths use `parse_dual`.

## Change process

This is a living document. Amend it in the same PR that changes any identifier
emitter or the wire node-ID layout, and update `verified_commit`. Triggers requiring
re-verification: a new `Kind` variant in `src/uri/mod.rs`; any change to
`NODE_ID_MASK` / flag-bit assignments in `binary_protocol.rs`; a DID-document emitter
change (per ADR-074-D2' `review_trigger`); or a new subsystem emitting a persisted
identifier. Ratification requires the change to hold all seven invariants or to
explicitly amend one here with rationale.

## Cross-repository acceptance qualification — 2026-09-04

The shared local fixture confirms sha256-12 output for identical tested UTF-8 bytes, not arbitrary-object canonicalisation. Precomputed addresses must match `^sha256-12-[0-9a-f]{12}$` in full (`is_content_address`, since 2026-09-05; one definition in `crates/visionclaw-domain/src/uri.rs`, checked since 2026-12-21 against golden values taken from the retired Agentbox). `bead` crosses in Rust as well (ADR-2072); which kinds cross is read from the shared artefact. ADR-2023/2025 retain their scoped decisions with these acceptance requirements. See the [estate identifier review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/federation-identifiers.md).

## Mint and identity closeout qualification — 2026-09-04

ADR-2021 is partial against universal constructor use: direct provenance formatting and legacy graph mint sites remain. ADR-2022's canonical naming must be distinguished from signed proof and role authority. [Source evidence and acceptance](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/federation-identifiers.md#mint-site-coverage-and-proof-of-identity) require mint/lookup/persistence coverage and explicit migration exceptions; no named graph or stored ID is authorised for rewrite by this review.

## Wire capacity closeout — 2026-09-04

ADR-2024's release overflow warning belongs to the typed flag setters. **Resolved since — ADR-2070 (2026-09-05):** the untyped branch no longer debug-asserts and passes the ID through unchanged; it calls the same `enforce_wire_id_bounds` as the five typed branches (`NodeClassFlags::stamp`, `src/utils/binary_protocol.rs:427`), so all six log `error!` and mask in release. **Still open:** shared 26-bit masks do not prove allocator safety or generation consistency, and reconnect mapping evidence per class is still required; see [estate wire review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/rendered-state.md#wire-identifier-overflow-coverage).

## Remediation — 2026-09-05

- **ADR-2070** — corrects the wire node-ID text: every encoder branch, the untyped fallback included,
  routes through `enforce_wire_id_bounds` and logs on overflow in all builds; `debug_assert!` is a
  development aid, not the bound. Also re-derives the `cross_from_agentbox` citation (`src/uri/mod.rs:650`).
- **ADR-2072** — `cross_from_agentbox` maps `bead`, closing the cross-substrate asymmetry with the
  bridge on the Agentbox side (since retired).

- **ADR-2105** (proposed then, rejected since) — the authoring correlation id that Agentbox minted
  was to be a durable cross-repo identifier: the proposal, approval, merge and served-corpus stages accept, persist and echo it,
  and a request arriving without one is recorded `unlinked` rather than given a VisionClaw-side
  synthetic mint.
- **Doc-correct (2026-09-05)** — §2 now carries a dated reconciliation paragraph stating that no
  row of the §1 kind table mints `vc:{domain}/{slug}` and none will: §2 is a rendering plane, and
  a `vc:` CURIE must never occupy a persisted subject, column, wire or join position. Raised by
  diagram note VC-23.9.
- **ADR-2095 (2026-09-05)** — the legacy `urn:ngm:class:<slug>` scheme is minted through a typed
  constructor like every other durable identifier: `class_iri`/`parse_class_iri`/`CLASS_PREFIX` are
  defined in `crates/visionclaw-domain/src/uri.rs:15-56` (the domain crate, so the adapters crate
  can reach them) and re-exported from `uri::ngm` (`src/uri/mod.rs:351`). The five raw `format!`
  mints are gone — `src/actors/elevation_actor.rs:329,514` and
  `crates/visionclaw-adapters/src/oxigraph_ontology_repository.rs:174,1598,1619`. Emitted strings
  are unchanged. Raised by diagram note VC-23.9.
- **ADR-2021 (2026-10-31)** — the corpus sync's domain-root IRI is minted through
  `uri::ngm::domain_iri` (`crates/visionclaw-domain/src/uri.rs`, re-exported at `src/uri/mod.rs`),
  and `github_sync_service` no longer formats `urn:ngm:*` by hand: the domain-root
  `owl_class_iri` uses `domain_iri` and its edge fixtures use `uri::ngm::edge_iri`. Emitted strings
  are byte-identical (pinned by tests in both files). The graph adapter's private
  `node_iri`/`edge_iri` (`src/adapters/oxigraph_graph_repository.rs:87,96`) now delegate to
  `uri::ngm`, also byte-identical and pinned. `decision_service` and `nostr_identity_verifier`
  still mint directly.
