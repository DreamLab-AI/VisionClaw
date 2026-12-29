---
title: Ecosystem Convergence
description: How VisionClaw's subsystems converge into a single data lifecycle where human intent becomes governed knowledge through agent reasoning, broker review, git provenance, pod storage, relay messaging, and spatial visualisation
category: explanation
tags: [architecture, convergence, lifecycle, did-nostr, solid, git, agents, broker, federation]
updated-date: 2026-05-08
---

# Ecosystem Convergence

> **What of this runs today (2026-12-29).** The agent side of this loop was built around Agentbox, a runtime retired on 19 December 2026. Its successor, [Stratum](https://github.com/DreamLab-AI/stratum), runs agent workspaces but is not yet connected to VisionClaw ([Subsystems](./subsystems.md#the-agent-runtime)). Read "the agent" below as any external agent that speaks these contracts. VisionClaw's own side of the loop does not depend on the runtime.

## What convergence creates

No single component in VisionClaw is novel. Solid pods exist. Git provenance exists. Nostr messaging exists. RDF ontology tooling exists. AI agent containers exist. Human-in-the-loop review exists. Knowledge graph visualisation exists.

What is novel is the closed loop that forms when these components share one identity primitive and one governance mechanism. The loop is:

**Human intent enters as natural language. An AI agent translates that intent into a conformant knowledge mutation. A human broker reviews the mutation as a visual diff. On approval, a git commit lands on the source pod with cryptographic provenance tracing the full chain -- who requested, who reasoned, who approved, which DID signed the push. The pod update propagates through a Nostr relay to subscribers. The knowledge graph re-indexes. The 3D physics view redraws. The ontology grows.**

No step in this loop requires the human to understand RDF, OWL, SPARQL, or git. No step bypasses human governance. Every step is identity-bound to a `did:nostr` keypair. Every step is auditable. The system compounds: each approved enrichment makes the next agent proposal better informed, and the Precedent mechanism progressively reduces broker load for routine enrichment types.

**Update (2026-08): the write door is three explicit gates, and decisions are first-class.** Every governed mutation now passes a distinct **integrity** gate (pre-merge conflict / entity-resolution — consistency is not integrity), then **Whelk EL consistency**, then **ACSP governance** — three separate verdicts on one receipt (`conflict · whelk · acsp`), none substituting for another. The decision itself becomes a queryable, `did:nostr`-signed graph node (`urn:agentbox:decision:*`, a legacy scheme name that the code still mints) with causal links; and by the symmetric inverse of the class-elevation loop above, a governed decision can be *elevated back into the corpus*, so it is re-derived on every sync — durable like any other class, not lost on a rebuild. Point-in-time `state_at(t)` queries expose how the reasoned graph looked at any past moment. Design: PRD-022, ADR-047/048/049/050, DDD-020.

This document walks through the data lifecycle that makes this possible, maps each subsystem to its role, and explains how five independent repositories federate into one coherent platform.

---

## The data lifecycle

The lifecycle has seven phases. Each phase is owned by a distinct subsystem, but all share the `did:nostr:<64-hex>` identity primitive ([ADR-074](../archive/adr/ADR-074-cross-system-did-nostr-canonicalisation.md)).

### Phase 1: Human intent

A knowledge base owner expresses intent through natural language -- voice (the [speech engines](../../voice-stack/README.md) you configure), text (chat, Nostr DM via nostr-rust-forum), or direct interaction with the Contributor Studio (`/studio` surface). The intent might be "add a relationship between smart contracts and formal verification" or "this note is mature enough to become a class".

The owner never edits triples, never writes SPARQL, never constructs URNs. The agent layer is the sole data manipulation surface ([PRD-013](../archive/prd/PRD-013-solid-git-ingest-surface.md) Section: Interaction Model).

### Phase 2: Agent reasoning

An AI agent in an external runtime receives the intent. The agent holds its own `did:nostr` keypair. It clones the knowledge base from the source pod via git-over-HTTP ([PRD-013](../archive/prd/PRD-013-solid-git-ingest-surface.md) G1), using NIP-98 auth headers derived from `did:nostr` credentials and signed by the server identity. The same NIP-98 credential flow secures outbound push operations during write-back.

The agent reasons over the knowledge base using the discovery engine ([PRD-009](../archive/prd/PRD-009-feature-engineering-discovery.md)): sentence embeddings for semantic similarity, N-hop edge materialisation for structural context, TransE vectors for gap detection. It produces a structured mutation -- a well-formed Turtle fragment, a valid `urn:visionclaw:` URI, a correct `owl:Class` hierarchy entry -- and validates it against schema constraints before submission.

If the mutation fails validation, it is rejected before any human sees it. The agent is the conformance layer.

### Phase 3: Broker case submission

The agent commits its proposed enrichment to a local branch and submits it as a `BrokerCase` with category `KnowledgeEnrichment` ([ADR-041](../archive/adr/ADR-041-judgment-broker-workbench.md), extended by PRD-013 G4). The case carries:

- The enriched node's `urn:visionclaw:` URI
- The `did:nostr` of the proposing agent
- The from-state and to-state of the enrichment (e.g., `None -> Embedding`, `KGNode -> OntologyClass`)
- A reasoning summary and its SHA-256 hash

The Judgment Broker -- a distributed system spanning the DreamLab forum (governance.rs policy engine) and VisionClaw (enrichment gating + the ACSP producer over the ported storage-agnostic broker kernel) -- adds the case to the broker's inbox. A WebSocket event (`broker:new_case`) pushes it to the review surface in real time. (Correction, ADR-130 Decision 2 / gap-close REC-2, branch `gap-close/2026-07`: the standalone `BrokerActor` that earlier drafts placed "on crashbug" never merged to `main` and was tied to a Neo4j store this stack does not run. `main` ships ADR-110's stateless ACSP producer publishing kinds 31400--31405 to the forum's `broker_cases` store, plus the enrichment REST fallback. This change cherry-picks only the storage-agnostic domain kernel -- `src/domain/broker/` `BrokerCase` / `DecisionOrchestrator` / `DecisionOutcome` / `PrecedentRegistry` -- as the domain model behind that path; `broker:new_case` and `broker:case_decided` are now emitted from the enrichment-decide handler over the multiplexed graph socket via `services::broker_events`.)

### Phase 4: Human review and decision

The broker sees the case in the control centre's queue (`GET /api/broker/inbox`) and, when `FORUM_RELAY_URL` and a panel key are set, on the forum's governance page. The two-pane Enrichment Review Pane described next ([PRD-013](../archive/prd/PRD-013-solid-git-ingest-surface.md) G6) belonged to the retired runtime and has no successor yet; it is kept here as the design. Source content on the left, proposed enrichment on the right. Markdown renders as markdown. Turtle highlights as Turtle. Embedding vectors display as tabular data. Below the diff, the provenance trailer block shows who proposed it, which agent reasoned over it, and the exact commit that will land.

Six decision outcomes are available ([ADR-041](../archive/adr/ADR-041-judgment-broker-workbench.md)):

| Outcome | Effect |
|---------|--------|
| **Approve** | Write-back saga pushes the commit to the source pod |
| **Reject** | Case closed; no mutation |
| **Amend** | Broker modifies the enrichment; resubmits |
| **Delegate** | Routes to a domain expert for review |
| **Promote** | Approves and elevates -- e.g., a KGNode becomes an OWL class |
| **Precedent** | Approves and flags the enrichment pattern for future auto-approval |

The self-review invariant prevents the proposing agent's operator from approving their own enrichment. Every decision is recorded as an append-only `DecisionHistoryEntry`.

### Phase 5: Git commit with provenance

On Approve or Promote, the Write-Back Saga ([PRD-013](../archive/prd/PRD-013-solid-git-ingest-surface.md) G4) executes:

1. Fetch latest from the source remote to detect conflicts
2. Apply the enrichment to the local worktree
3. Commit with structured provenance trailers:

```
feat(ontology): promote vc:bc/smart-contract to OWL class

Urn: urn:visionclaw:concept:1a2b3c...:smart-contract
Proposed-by: did:nostr:4d5e6f...
Approved-by: did:nostr:7a8b9c...
Broker-case: case-2026-05-08-001
Reasoning-hash: sha256:abc123...
Signed-off-by: did:nostr:1a2b3c...
```

4. Push to the source pod via git-over-HTTP, with a NIP-98 signature (derived from `did:nostr` credentials) binding the transport to the pushing identity
5. Record the push result in the graph store (embedded Oxigraph) by creating a `WriteBackAudit` node linked via `WROTE_BACK_TO` relationship to the corresponding `GitRemote` node, capturing commit hash, saga status, and timestamp

The provenance trailers are parseable by `git log --format='%(trailers)'`. The commit history of the knowledge base becomes a complete audit trail of every machine-generated enrichment, traceable to specific agents, brokers, and DIDs.

### Phase 6: Relay notification

The broker's decision is emitted as three parallel representations:

| Representation | Durability | Audience |
|----------------|------------|----------|
| Git commit trailer | Permanent (repo history) | Anyone with repo access |
| Nostr bead (kind 30300) | Relay-durable | Relay subscribers across trust boundaries |
| Graph-store `DecisionHistoryEntry` (Oxigraph) | Application-durable | VisionClaw queries and KPI dashboards |

The Nostr event flows through the relay mesh ([ADR-073](../archive/adr/ADR-073-private-nostr-relay-mesh-topology.md)): VisionClaw's server-side Nostr publisher (`src/services/nostr_service.rs`; no `ServerNostrActor` on `main` — that actor is `crashbug`-only, and no kind-30300 Nostr emitter ships), and optionally the nostr-rust-forum relay. Agents subscribed to approval events filtered by their `did:nostr` pubkey receive the notification. Human subscribers using any Nostr client can follow enrichment activity.

The IS-Envelope ([ADR-075](../archive/adr/ADR-075-is-envelope-message-contract.md)) wraps all cross-system messages in a canonical JSON shape with seven kinds: `chat`, `tool_invoke`, `tool_result`, `knowledge_link`, `moderation`, `mesh_ping`, and `unknown`. NIP-59 gift-wrap encrypts the envelope on the wire when crossing relay boundaries.

### Phase 7: Graph re-index and visualisation

The knowledge graph re-indexes from the updated pod. The Insight Migration Loop ([insight-migration-loop.md](./insight-migration-loop.md)) detects the new state:

- If the enrichment was a Promote decision, the `BRIDGE_TO` edge flips from `candidate` to `promoted`. The promoted node begins settling toward the ontology core in the 3D physics view.
- If the enrichment added an embedding, the discovery engine can now find semantically similar concepts across domains.
- If the enrichment added a relationship, the GPU physics layout ([92 CUDA kernels](./physics-gpu-engine.md)) incorporates the new edge as a spring force.

The physics view is not decorative. Five semantic forces -- physicality clustering, role banding, maturity-driven z-axis, bridge-edge tension, and orphan drift -- make the migration state spatially readable. A broker can look at the 3D graph and see where enrichment effort should go next without running a query. Orphaned notes (no ontology anchor) drift into an amber zone. Recently promoted nodes visibly settle toward the authoritative core.

---

## Subsystem map

Each subsystem in the ecosystem has a defined role in the lifecycle above.

| Subsystem | Role in lifecycle | Key references |
|-----------|-------------------|----------------|
| **Solid pods** (solid-pod-rs) | Source of truth for knowledge bases. LDP server, git remote, and mashlib-renderable website in one. WAC access control mediates who can read and write. | [solid-pod-rs](https://github.com/DreamLab-AI/solid-pod-rs), [ADR-050](../archive/adr/ADR-050-pod-backed-kgnode-schema.md) |
| **Git ingest** (PRD-013 G1-G4) | Universal ingest surface, fully implemented. Clones from any git remote -- GitHub, GitLab, Solid pod, bare repo. Replaces the GitHub-only REST API. REST endpoints: `/api/ingest/remotes` (CRUD for remote registry), `/api/ingest/sync` (trigger sync), `/api/ingest/writeback` (saga execution). NIP-98 auth via `did:nostr` credentials secures both inbound fetch and outbound push. | [PRD-013](../archive/prd/PRD-013-solid-git-ingest-surface.md) |
| **DID-gated registry** (PRD-013 G2) | Remote registry with `did:nostr` + NIP-98 auth, fully implemented. Pod owners grant access by adding VisionClaw's DID to their WAC ACL, not by issuing platform tokens. | [PRD-013](../archive/prd/PRD-013-solid-git-ingest-surface.md), [ADR-074](../archive/adr/ADR-074-cross-system-did-nostr-canonicalisation.md) |
| **Discovery engine** (PRD-009) | Embeddings, gap detection, N-hop materialisation, and combined similarity search. Feeds the agent reasoning pipeline with structural intelligence about the knowledge graph. | [PRD-009](../archive/prd/PRD-009-feature-engineering-discovery.md), [ADR-072](../archive/adr/ADR-072-autordf2gml-feature-engineering.md) |
| **Agent runtime** ([Stratum](https://github.com/DreamLab-AI/stratum)) | A self-hosted node where each member has a `did:nostr` key, a Solid pod, a private coding workspace and isolated jobs. Not yet paired with VisionClaw. | [Subsystems](./subsystems.md#the-agent-runtime) |
| **Judgment Broker** (distributed) | Human governance gate distributed across two repos: forum (governance.rs policy engine) and VisionClaw (enrichment gating + ACSP producer over the storage-agnostic broker kernel `src/domain/broker/`). Six decision outcomes, append-only audit trail, self-review prevention — the decision invariants live in the ported kernel. ADR-041's `BrokerActor` transport + Neo4j adapter were superseded by ADR-110 (ACSP) + ADR-130 Decision 2 and were never on `main`. | [ADR-041](../archive/adr/ADR-041-judgment-broker-workbench.md), [ADR-110](../archive/adr/ADR-110-agentic-actors-acsp-control-surfaces.md), [ADR-130](../archive/adr/ADR-130-gap-close-visionclaw-decisions.md), [ADR-049](../archive/adr/ADR-049-insight-migration-broker-workflow.md) |
| **Provenance commit encoder** (PRD-013 G3) | Stamps every machine-generated commit with URN, DID, broker-case, reasoning-hash, and NIP-98 transport signature. Fully implemented. | [PRD-013](../archive/prd/PRD-013-solid-git-ingest-surface.md) |
| **Write-back saga** (PRD-013 G4) | Reverse flow of the ingest pipeline. Broker-gated push of enrichments back to source pods. Extends the IngestSaga ([ADR-051](../archive/adr/ADR-051-visibility-transitions.md)). Fully implemented: creates `WriteBackAudit` nodes in the graph store (embedded Oxigraph) linked to `GitRemote` nodes for the audit trail. | [PRD-013](../archive/prd/PRD-013-solid-git-ingest-surface.md) |
| **Insight Migration Loop** | Promotes KGNodes to OntologyClasses through 8-signal scoring, broker review, and physics-visible state transitions. The knowledge-unit analogue of workflow governance. | [insight-migration-loop.md](./insight-migration-loop.md), [ADR-048](../archive/adr/ADR-048-dual-tier-identity-model.md) |
| **Nostr relay mesh** | Coordination plane across trust boundaries. NIP-42 AUTH gate. IS-Envelope message contract. Gift-wrap encryption. Agent status, broker decisions, and human feedback all flow as Nostr events. | [ADR-073](../archive/adr/ADR-073-private-nostr-relay-mesh-topology.md), [ADR-075](../archive/adr/ADR-075-is-envelope-message-contract.md) |
| **GPU physics** | 92 CUDA kernels rendering ontology metadata as spatial forces. Migration state is visible: promoted nodes settle toward the core, orphans drift to the periphery, bridge edges pull candidates toward their target classes. | [physics-gpu-engine.md](./physics-gpu-engine.md) |
| **XR client** | Native Quest 3 APK (Godot 4 + godot-rust + OpenXR) consuming the same binary position stream. Spatial exploration of knowledge graph health, migration state, and enrichment impact. | [xr-architecture.md](./xr-architecture.md), [PRD-008](../archive/prd/PRD-008-xr-godot-replacement.md) |
| **nostr-rust-forum** | Forum kit providing human-to-human and human-to-agent text coordination over Nostr. Optional messaging surface for enrichment feedback. | [PRD-010](../archive/prd/PRD-010-did-nostr-mesh-federation.md), [PRD-011](../archive/prd/PRD-011-visionflow-forum-kit-extraction.md) |

---

## The identity model

`did:nostr:<64-lowercase-hex>` is the universal identity primitive across every layer of the system ([ADR-074](../archive/adr/ADR-074-cross-system-did-nostr-canonicalisation.md)). The hex value is the BIP-340 x-only Schnorr secp256k1 public key. Bech32 npub encoding is used only at the Nostr relay wire boundary; hex is canonical everywhere else.

Four classes of participant hold independent keypairs:

| Participant | Custody | Lifecycle |
|-------------|---------|-----------|
| **Pod owner** | Passkey-PRF-derived (forum) or extension-held | Long-lived; human-controlled |
| **VisionClaw server** | `SERVER_NOSTR_PRIVKEY` env var | Per-deployment; operator-controlled |
| **Agent** | Held by its runtime. In Stratum the node's signer holds application keys; an agent in a member's session has no key of its own ([Stratum D13](https://github.com/DreamLab-AI/stratum/blob/main/docs/design/ADR.md)) | Per-agent, as the runtime defines it |
| **Human broker** | Enterprise OIDC-bridged or Nostr NIP-07 extension | Per-session; human-controlled |

These four keypairs form the authority chain for every enrichment:

```
Pod Owner (did:nostr:<owner>)
    | WAC ACL grants read/write to:
    v
VisionClaw Server (did:nostr:<server>)
    | Signs NIP-98 on git clone/push; delegates to:
    v
Agent (did:nostr:<agent>)
    | Proposes enrichments; commits carry Proposed-by trailer
    | Cannot push without approval from:
    v
Human Broker (did:nostr:<broker>)
    | Reviews via visual diff; decision carries Approved-by trailer
    v
Git Commit (signed push via server identity, trailers reference all four DIDs)
```

NIP-26 delegation ([ADR-074](../archive/adr/ADR-074-cross-system-did-nostr-canonicalisation.md) Section D8) allows the server identity to delegate bounded authority to agent identities. The pod owner grants access to the server DID once; the server delegates to N agents without requiring the pod owner to ACL each one individually. Delegation tokens carry `kind` and `created_at` constraints so authority is time-bounded and scope-limited.

Every DID resolves to a Tier-3 DID Document at `/.well-known/did/nostr/<hex>.json`, advertising Solid pod, Nostr relay, and WebID service endpoints. A third party who knows only the hex pubkey can discover how to route messages and where to find the owner's data.

---

## Progressive trust: the Precedent path

The Judgment Broker's sixth decision outcome -- `Precedent` -- is the mechanism by which the system evolves from fully human-reviewed to selectively autonomous ([ADR-041](../archive/adr/ADR-041-judgment-broker-workbench.md)).

When a broker approves an enrichment and marks it as Precedent, they are saying: "this pattern of enrichment is safe for future auto-approval." The system records the enrichment type, the proposing agent's class, the confidence score range, and the decision context. When a future enrichment matches the recorded pattern, the broker is not required to review it -- the system auto-approves based on the established precedent.

The progression is:

1. **Phase 0 -- Full review.** *(Complete.)* Every agent-proposed enrichment goes through the broker. This is the default and the only mode available at system startup.
2. **Phase 1 -- Pattern recognition.** *(Complete.)* After N approvals of the same enrichment type (e.g., embedding updates for well-understood domains), the broker marks the pattern as Precedent.
3. **Phase 2 -- Selective autonomy.** *(Complete.)* Routine enrichments (embedding updates, well-established ontology promotions) auto-approve. Novel enrichments (new relationship types, cross-domain promotions, structural changes) still require human review.
4. **Phase 3 -- Broker as exception handler.** *(Complete.)* The broker's inbox narrows to genuinely novel cases. The system handles routine knowledge maintenance autonomously within the bounds the broker has established.

This progression is strictly additive. Precedent can only be established by a human broker. It can be revoked at any time. The auto-approval path flows through the same audit trail as manual approval -- the commit provenance records `Decision: precedent-auto` instead of `Decision: approve`, so the audit trail distinguishes human decisions from precedent-matched ones.

The target metric ([PRD-013](../archive/prd/PRD-013-solid-git-ingest-surface.md)): 40% of routine enrichments auto-approved via Precedent by the end of the rollout.

---

## Cross-substrate federation

The five repositories in the DreamLab ecosystem are not a monolith. Each is an independent project with its own release cadence, its own Nix or Cargo build, and its own deployment topology. Federation is what makes them one system.

| Repository | Role | Relationship to VisionClaw |
|------------|------|---------------------------|
| **[VisionClaw](https://github.com/DreamLab-AI/VisionClaw)** | Integration substrate | This repo. Knowledge graph, GPU physics, broker workbench, discovery engine, write-back saga. |
| **[solid-pod-rs](https://github.com/DreamLab-AI/solid-pod-rs)** | Foundation library | Consumed as a Cargo dependency. Provides LDP, WAC, NIP-98 auth, git-http-backend, mashlib, and `did:nostr` resolution. |
| **[Stratum](https://github.com/DreamLab-AI/stratum)** | Agent runtime | Pinned as the `stratum-node/` submodule for reference. Runs agent workspaces, isolated jobs and member pods. Not yet paired with VisionClaw. |
| **[nostr-rust-forum](https://github.com/DreamLab-AI/nostr-rust-forum)** | Forum kit | 11 `nostr-bbs-*` Rust crates. Provides human-to-human and human-to-agent text coordination, Nostr relay, community moderation. |
| **[dreamlab-ai-website](https://github.com/DreamLab-AI/dreamlab-ai-website)** | Branded deployment | Downstream consumer of the forum kit. React SPA + WASM forum + `forum-config/` package. |

Three binding contracts hold the federation together:

1. **`did:nostr:<hex>` identity** ([ADR-074](../archive/adr/ADR-074-cross-system-did-nostr-canonicalisation.md)). Every substrate emits the same DID Document shape with `SchnorrSecp256k1VerificationKey2019`. Every WAC ACL, every Nostr event signature, every git push auth header uses the same 64-char lowercase hex pubkey.

2. **IS-Envelope v1** ([ADR-075](../archive/adr/ADR-075-is-envelope-message-contract.md)). Every cross-system message uses the same JSON shape with seven kinds. JCS-canonicalised for deterministic hashing. NIP-59 gift-wrapped on the wire. Mapped losslessly to ActivityStreams 2.0 LDN at the Solid pod inbox boundary.

3. **Private relay mesh** ([ADR-073](../archive/adr/ADR-073-private-nostr-relay-mesh-topology.md)). NIP-42 AUTH-gated relays in each substrate, federated via peer relay lists. Three deployment modes (standalone, federated, client) configured per-substrate without recompilation.

Two parallel URI namespaces coexist by design:

- `urn:visionclaw:<kind>:<hex-pubkey>:<local>` -- 6 kinds, minted in `src/uri/`
- `urn:agentbox:<kind>:[<hex-pubkey>:]<local>` -- the legacy scheme of the former runtime; VisionClaw parses it and still mints three of its kinds ([mapping](../IDENTIFIER-taxonomy.md#cross-substrate-mapping-legacy-urnagentbox--visionclaw))

The BC20 anti-corruption layer ([DDD context map](../archive/ddd/ddd-mesh-federation-context.md)) translates between namespaces at the federation boundary. Both share `did:nostr:<hex>` as the identity primitive and `sha256-12-<12 hex chars>` for content addressing.

---

## The convergence diagram

```
              Human intent
              (voice / text / nostr message)
                    |
                    v
    +-------------------------------+
    |  AI agent (external runtime)  |
    |  did:nostr:<agent>            |
    |  - Clone KB via git-over-HTTP |
    |  - Discovery engine context   |  <-- PRD-009: embeddings, gaps, N-hop
    |  - Schema validation          |
    |  - Conformant mutation        |
    +-------------------------------+
                    |
                    v
    +-------------------------------+
    |  Judgment Broker (BC11)       |
    |  - Visual diff review         |  <-- PRD-013 G6: enrichment-review-pane
    |  - Six decision outcomes      |
    |  - Precedent auto-approval    |
    |  - Self-review prevention     |
    +-------------------------------+
                    |
          Approve / Promote
                    |
                    v
    +-------------------------------+
    |  Write-Back Saga (G4)         |
    |  - Git commit + provenance    |  <-- URN, DID, broker-case, reasoning-hash
    |  - NIP-98 signed push         |
    |  - Conflict detection         |
    +-------------------------------+
                    |
         +----------+----------+
         |                     |
         v                     v
  +-------------+    +------------------+
  | Source Pod   |    | Nostr Relay Mesh |
  | (Solid LDP)  |    | kind 30300 audit |  <-- ADR-073, ADR-075
  | WAC-gated   |    | IS-Envelope v1   |
  +-------------+    +------------------+
         |                     |
         v                     v
  +-------------+    +------------------+
  | Oxigraph    |    | Subscribers      |
  | re-index    |    | (agents, humans, |
  | (embedded)  |    |  external relays) |
  +-------------+    +------------------+
         |
         v
  +-------------------------------+
  |  GPU Physics + 3D/XR View     |
  |  - Migration state visible    |  <-- Promoted nodes settle to core
  |  - Orphan zone visible        |      Orphans drift to amber periphery
  |  - Bridge edges as tendons    |      New edges reshape layout
  +-------------------------------+
```

---

## Further reading

**PRDs:**
- [PRD-013: Solid Pod Git Ingest Surface](../archive/prd/PRD-013-solid-git-ingest-surface.md) -- the PRD that ties these subsystems together
- [PRD-010: DID:Nostr Mesh Federation](../archive/prd/PRD-010-did-nostr-mesh-federation.md) -- cross-substrate federation spec
- [PRD-009: Feature Engineering & Discovery](../archive/prd/PRD-009-feature-engineering-discovery.md) -- embeddings, gaps, N-hop materialisation
- [PRD-004](../archive/prd/PRD-004-agentbox-visionclaw-integration.md) -- integration with the former runtime (history)
- [PRD-003: Contributor AI Support Stratum](../archive/prd/PRD-003-contributor-ai-support-stratum.md) -- Contributor Studio and share-to-mesh funnel

**ADRs:**
- [ADR-041: Judgment Broker Workbench](../archive/adr/ADR-041-judgment-broker-workbench.md) -- broker architecture and six decision outcomes
- [ADR-048: Dual-Tier Identity Model](../archive/adr/ADR-048-dual-tier-identity-model.md) -- KGNode/OntologyClass split and BRIDGE_TO edges
- [ADR-049: Insight Migration Broker Workflow](../archive/adr/ADR-049-insight-migration-broker-workflow.md) -- migration candidate lifecycle
- [ADR-074: Cross-System DID:Nostr Canonicalisation](../archive/adr/ADR-074-cross-system-did-nostr-canonicalisation.md) -- identity model and NIP-26 trust pivot
- [ADR-075: IS-Envelope Message Contract](../archive/adr/ADR-075-is-envelope-message-contract.md) -- cross-system message shape
- [ADR-073: Private Nostr Relay Mesh Topology](../archive/adr/ADR-073-private-nostr-relay-mesh-topology.md) -- relay federation

**DDD contexts:**
- [Mesh Federation Context Map](../archive/ddd/ddd-mesh-federation-context.md) -- bounded contexts, aggregates, invariants, and ACLs
- [BC20 integration context](../archive/ddd/ddd-agentbox-integration-context.md) -- the anti-corruption layer, written for the former runtime (history)
- [Insight Migration Context](./ddd-insight-migration-context.md) -- migration pipeline bounded contexts

**Explanations:**
- [Insight Migration Loop](./insight-migration-loop.md) -- how notes promote to ontology classes
- [XR Architecture](./xr-architecture.md) -- native Quest 3 APK and binary protocol
- [Physics GPU Engine](./physics-gpu-engine.md) -- 92 CUDA kernels and semantic forces
