# VisionClaw — Coordination Engineering at Scale

> **Updated 2026-12-29.** [Stratum](https://github.com/DreamLab-AI/stratum) is the agent runtime. It replaced Agentbox, which was retired on 19 December 2026. Stratum and VisionClaw are not yet paired node to node ([Subsystems](subsystems.md#the-agent-runtime)); where the coordination below needs that link, it is a design and not a running service.

VisionClaw is the distributed coordination platform that emerges when VisionClaw, Stratum, the Nostr+Solid protocol layer, and the DreamLab forum mesh together. No single repository *is* VisionClaw — it is the coordination layer binding five independent systems into a platform for solving hard problems with distributed human and AI intelligence.

## The Problem

Hard problems — climate modelling, drug discovery, organisational transformation, creative production at scale — share a common shape: they require diverse intelligence (human intuition, domain expertise, machine pattern recognition, formal reasoning) to collaborate across trust boundaries, at scales that defeat centralised coordination.

Existing approaches fail in predictable ways:

- **Centralised AI platforms** scale tokens but not trust. One vendor, one failure mode, one billing relationship.
- **Agent frameworks** scale tasks but not governance. Fast and broken is still broken.
- **Knowledge management tools** scale information but not reasoning. More data doesn't mean better decisions.
- **Collaboration platforms** scale communication but not coordination. More Slack channels don't solve alignment.

VisionClaw solves all four simultaneously because the substrate handles identity, provenance, access control, and semantic reasoning as first-class architectural primitives — not bolted-on features.

## Five Substrates, One Identity

```mermaid
flowchart TB
    subgraph VF["VisionClaw Coordination Layer"]
        direction LR
        MESH["Nostr Relay Mesh\n(NIP-42 AUTH, bidirectional)"]
        DID["DID:Nostr Identity Spine\n(secp256k1 everywhere)"]
        WAC["WAC Access Control\n(Solid Protocol)"]
        PROV["Immutable Provenance\n(content-addressed beads)"]
    end

    subgraph VC["VisionClaw — Knowledge Engineering"]
        OWL["OWL 2 EL Reasoning\n(Whelk-rs)"]
        GPU["92 CUDA Kernels\n(semantic physics)"]
        XR["Immersive XR\n(multi-user)"]
        MCP_VC["7 MCP Ontology Tools"]
    end

    subgraph AB["Stratum — Agent Runtime"]
        AGENTS["Agent Workspaces\n(claude, codex, agy, opencode)"]
        NIX["Isolated Jobs\n(rootless, no network)"]
        TOOLS["Skills and MCP Hub\n(credentials stay on the host)"]
        PRIV["Member Pods and Keys\n(node signer)"]
    end

    subgraph PROTO["Protocol Infrastructure"]
        SPR["solid-pod-rs\n(JSS Rust port, 99.2% strict parity)"]
        NRF["nostr-rust-forum\n(11 nostr-bbs-* crates)"]
        FC["forum-config\n(operator overlay)"]
    end

    subgraph EDGE["DreamLab Edge Deployment"]
        CF["Cloudflare Workers\n(5 Rust workers)"]
        FORUM["Leptos Forum\n(WASM, 19 routes)"]
        SITE["React Marketing\n(Vite SPA)"]
    end

    VC <--> VF
    AB <--> VF
    PROTO <--> VF
    EDGE <--> VF

    VC -.-|"authoring in workspaces\n(pairing not built yet)"| AB
    PROTO -->|"kit crates"| EDGE
    SPR -->|"dep"| NRF
    SPR -->|"dep"| AB
    SPR -->|"dep"| VC

    style VF fill:#1a1a2e,stroke:#e94560,color:#fff
    style VC fill:#0a1a2a,stroke:#00d4ff,color:#fff
    style AB fill:#1a0a2a,stroke:#8b5cf6,color:#fff
    style PROTO fill:#0a2a1a,stroke:#10b981,color:#fff
    style EDGE fill:#2a1a0a,stroke:#f59e0b,color:#fff
```

Every actor — human, agent, server, worker — is identified by a single secp256k1 keypair expressed as `did:nostr:<hex-pubkey>`. This identity is:

- **Verified at the relay** via NIP-42 AUTH challenge-response
- **Verified at every HTTP request** via NIP-98 Schnorr signatures (URL + method + body hash binding)
- **Evaluated against WAC ACLs** on every Solid pod read/write
- **Embedded in every provenance bead** as the event author
- **Resolvable as a DID Document** at `/.well-known/did.json`

No shared session store. No token exchange between tiers. The cryptographic primitive is the coordination primitive.

## Substrate Roles

### VisionClaw — Knowledge Engineering

The shared semantic substrate where humans and agents reason together. VisionClaw ingests knowledge, applies OWL 2 EL formal reasoning, renders it as a navigable 3D space, and exposes it to agents through MCP tools. Its unique contribution to the coordination layer:

- **Shared ontology** — agents and humans work against the same formal vocabulary. "Deliverable" means the same thing to a Creative Production agent and a Governance agent.
- **W3C SHACL validation** — every write path passes through shape constraints before reaching the store. Dual-mode gate: enforcing on mutations, advisory on reads.
- **GPU-accelerated sense-making** — semantic forces make related concepts cluster visually. Humans see patterns; agents traverse them algorithmically.
- **Judgment Broker** — the human-in-the-loop governance surface. Agents publish control panels (kind 31400); humans approve/reject via signed Nostr events (kind 31403).
- **W3C PROV-O provenance** — every reasoning chain reified as queryable RDF in an append-only graph. Agents can SPARQL-query "who asserted this, when, with what evidence."

### Stratum — Agent Runtime

A self-hosted, multi-tenant node for people and their agents. Its [capabilities](https://github.com/DreamLab-AI/stratum/blob/main/docs/capabilities.md) are listed in its own repository, and its [status ledger](https://github.com/DreamLab-AI/stratum/blob/main/docs/status.md) says how far each has been run. Its contribution:

- **A private workspace per member** — a persistent terminal session in its own container, with a read-only root and no network interface, and four coding harnesses ready to use.
- **One profile, every harness** — a single TOML document declares the MCP servers, hooks, settings and instructions a workspace gets.
- **Data under the member's key** — each member has a Solid pod, and an application reads or writes only the folders that member's signed grant names.
- **Isolated jobs** — approved images run on a separate rootless daemon with no network and reach a pod only through a socket opened for that run.
- **Models on a budget** — a gateway keeps API keys on the host, asks consent for remote routes and meters use per member. It does not inspect or redact what a request contains.

### Protocol Infrastructure — Identity and Provenance

The Nostr+Solid layer provides the binding protocols that make coordination possible across trust boundaries:

- **solid-pod-rs** — the cryptographic foundation. Rust port of JSS (99.2% strict parity, 264-row tracker). Provides LDP containers, WAC access control, DID:Nostr resolution, NIP-98 auth, HTTP 402 Web Ledger micropayments. Compiles to both native (Tokio) and WASM (CF Workers) targets via the `core` feature flag.
- **nostr-rust-forum** — the forum kit. 11 `nostr-bbs-*` crates implementing passkey-first auth (WebAuthn PRF → HKDF → secp256k1), zone-based access control, governance event routing, and the Agent Control Surface Protocol (kinds 31400-31405).
- **forum-config** — the operator overlay. Identity roster, trust thresholds, feature flags, payment configuration. The single source of truth for who can do what in a given deployment.

### DreamLab Edge — Branded Deployment

The user-facing surface: React marketing site, Leptos WASM forum, and five Cloudflare Workers. Consumes the protocol infrastructure as library crates. Demonstrates the VisionClaw architecture at production scale on dreamlab-ai.com.

## Coordination Topology

This diagram records the topology as it ran with Agentbox until 19 December 2026. The edge and VisionClaw boxes are still current; the agent container, its tunnel and the edges to them are gone and have no one-to-one replacement. Stratum's own topology is in [its documentation](https://github.com/DreamLab-AI/stratum/blob/main/docs/diagrams/README.md).

```mermaid
flowchart LR
    subgraph SITE["dreamlab-ai.com (Cloudflare Edge)"]
        RW["Relay Worker\n(NIP-42 WebSocket)"]
        AW["Auth Worker\n(WebAuthn + NIP-98)"]
        PW["Pod Worker\n(R2 Solid Pods)"]
    end

    subgraph VC_HOST["VisionClaw (GPU Host)"]
        BA["Broker kernel + REST\n(src/domain/broker/, case triage)"]
        SNA["ACSP producer / ElevationActor\n(builds + signs 31400-31405)"]
        PHYSICS["ForceComputeActor\n(60Hz CUDA)"]
    end

    subgraph AB_HOST["Agentbox (retired 19 December 2026)"]
        NB["Nostr Bridge\n(relay subscriber)"]
        SP["Solid Pod Server\n(:8484, alpha.15)"]
        MA["Management API\n(:9090, 88 skills)"]
    end

    subgraph TUNNEL["Cloudflare Tunnel (retired with it)"]
        CFT["cloudflared-pod\n→ pod server"]
    end

    RW <-->|"NIP-42 AUTH\ngovernance kinds\n31400-31405"| SNA
    RW <-->|"NIP-42 AUTH\nagent kinds\n38000-38201"| NB
    BA -->|"kind 31400\nPanelDefinition"| SNA
    AW -->|"PSK provision\n/_admin/provision"| SP
    SP <-->|"CF Tunnel"| CFT
    MA <-->|"Broker Bridge\ngit enrichment"| BA

    style SITE fill:#f59e0b15,stroke:#f59e0b
    style VC_HOST fill:#00d4ff15,stroke:#00d4ff
    style AB_HOST fill:#8b5cf615,stroke:#8b5cf6
    style TUNNEL fill:#10b98115,stroke:#10b981
```

### Cross-Substrate Event Kinds

| Kind Range | Owner | Purpose |
|---|---|---|
| 1, 4, 42 | Forum users | Text notes, DMs, channel messages |
| 27235 | Any authenticated actor | NIP-98 HTTP auth tokens |
| 30001 | VisionClaw | Provenance beads (content-addressed) |
| 30910-30916 | Forum admins | Moderation (ban, mute, warning, report) |
| 31400-31405 | Registered agents | Agent Control Surface (panel, state, action, response) |
| 38000-38099 | Registered agents and the forum | Agent intent, job estimates, settlements |
| 38410-38415 | Colloquy | Knowledge units, confirmations, flags, supersessions, graduations, tooling-gap signals. The producer ran in Agentbox and was retired with it. Deliberately not federated to VisionClaw, and declared `not-federated` in [`federation-kinds.json`](../../src/uri/federation-kinds.json) so the refusal is recorded rather than absent. |

### Two-Tier Pod Architecture

| Tier | Host | Storage | Git | Provisioning | Identity |
|---|---|---|---|---|---|
| **CF Workers** | Cloudflare edge | R2 + KV | No (runtime limitation) | Auto at registration | Same `did:nostr` |
| **Native (Stratum)** | A pod server behind the node's gate | Host volume | Not established here | On admission of an invited member | Same `did:nostr` |

Both tiers verify NIP-98 independently. One `did:nostr` keypair can authenticate to both. No shared session store, no token exchange. The identity is portable because the cryptographic primitive is portable.

## Scaling Model

VisionClaw scales along three axes simultaneously:

### Token Efficiency (Single Operator)

One Stratum node with a single member. A single operator solving tasks with AI agents — token-efficient because the agent keeps its tools, a persistent session and its own memory, and doesn't need to rediscover context each session.

**Cost profile:** One Linux host and the model accounts you choose.

### Governed Collaboration (Team)

VisionClaw + forum + a Stratum node. The ontology provides shared vocabulary. The Judgment Broker provides human oversight. Agents publish control panels; humans approve actions. Every mutation passes through a GitHub PR. Every agent decision traces back through provenance beads.

**Cost profile:** One GPU host (VisionClaw), one agent node (Stratum), Cloudflare Workers (forum). Drawn for a team of about 50; no measurement at that size is recorded in this repository.

### Federated Intelligence (Enterprise / Cross-Organisation)

Several Stratum nodes that exchange gift-wrapped Nostr messages through a relay. A node accepts messages only from peers its administrator introduced, and trust can be withdrawn. Governance event kinds (31400-31405) travel through the forum relay. Nodes trust each other via `did:nostr` identity verification, not network topology.

**Cost profile:** Horizontal. Add nodes. Each node is sovereign — it owns its data, controls its agents, sets its trust thresholds. The mesh coordinates; no node controls.

```mermaid
flowchart TB
    subgraph SINGLE["Single Operator"]
        AB1["Stratum node\n(one member)"]
    end

    subgraph TEAM["Team (50 people)"]
        VC1["VisionClaw\n(shared ontology)"]
        AB2["Stratum node\n(members)"]
        FORUM1["Forum\n(governance UI)"]
        VC1 <--> AB2
        VC1 <--> FORUM1
    end

    subgraph ENTERPRISE["Federated Enterprise"]
        subgraph ORG_A["Organisation A"]
            VC_A["VisionClaw"]
            AB_A["Stratum ×N"]
        end
        subgraph ORG_B["Organisation B"]
            VC_B["VisionClaw"]
            AB_B["Stratum ×N"]
        end
        subgraph ORG_C["Organisation C"]
            AB_C["Stratum ×N"]
        end
        ORG_A <-->|"relay mesh\ndid:nostr trust"| ORG_B
        ORG_B <-->|"relay mesh\ndid:nostr trust"| ORG_C
        ORG_A <-->|"relay mesh"| ORG_C
    end

    SINGLE -.->|"add VisionClaw\n+ forum"| TEAM
    TEAM -.->|"federate\nrelay mesh"| ENTERPRISE

    style SINGLE fill:#0a2a1a15,stroke:#10b981
    style TEAM fill:#0a1a2a15,stroke:#00d4ff
    style ENTERPRISE fill:#1a0a2a15,stroke:#8b5cf6
```

## Why This Architecture

### Platform Agnostic

solid-pod-rs compiles to both native Rust (Tokio) and WASM (Cloudflare Workers). The same crate powers edge pods on R2 and native pods on host filesystems. Agents run in Stratum workspaces on a Linux host. The forum runs on CF Workers. VisionClaw runs on any CUDA-capable machine. No vendor lock-in at any layer.

### Self-Sovereign Data

Every actor owns a Solid pod. WAC ACLs — evaluated against `did:nostr` identities — control access. The pod is the canonical data store; the relay mesh is the coordination transport. If an organisation leaves the mesh, it takes its data with it. No migration. No export. The data was always theirs.

### Provenance by Construction

Every write is signed. Every event is content-addressed. Every governance decision is an immutable Nostr event with a `prior_decision_id` provenance chain. Auditors traverse the chain from any point back to first principles. This isn't an audit log — it's a structural guarantee.

### Governance as an Accelerant

The Judgment Broker isn't a bottleneck — it's a filter that lets everything else move faster. When agents know their authority boundary and can surface exceptions cleanly, the 90% of decisions that don't need human judgment flow without friction. The 10% that do get clean, contextualised escalation with full provenance.

## Repository Map

| Repository | Role | Key Technology |
|---|---|---|
| [VisionClaw](https://github.com/DreamLab-AI/VisionClaw) | Knowledge engineering substrate | OWL 2 EL, 92 CUDA kernels, multi-user XR, 7 MCP tools |
| [Stratum](https://github.com/DreamLab-AI/stratum) | Agent runtime | Rust, Docker, member Solid pods, isolated jobs, coding workspaces |
| [solid-pod-rs](https://github.com/DreamLab-AI/solid-pod-rs) | Cryptographic foundation | JSS Rust port, DID:Nostr, WAC, Web Ledgers, HTTP 402 |
| [nostr-rust-forum](https://github.com/DreamLab-AI/nostr-rust-forum) | Forum kit | 11 crates, passkey auth, governance event routing |
| [dreamlab-ai-website](https://github.com/DreamLab-AI/dreamlab-ai-website) | Branded deployment | React SPA, WASM forum, operator overlay |

## Wardley Map

The following Wardley map positions VisionClaw's components along the value chain (visibility to the user) and evolution axis (genesis → custom → product → commodity). It illustrates why certain layers are custom-built (semantic physics, ontology reasoning, governance protocol) while others leverage commodity infrastructure (Cloudflare, CUDA, WebSocket).

![VisionClaw Wardley Map](visionflow-wardley-map.png)

Key observations:

- **Identity and provenance** sit in the custom-built zone — `did:nostr` and content-addressed beads are novel protocol primitives, not yet commoditised.
- **Agent runtime** (Agentbox when the map was drawn, Stratum now) occupies the product space — reproducible containers and tool orchestration are maturing but not yet commodity.
- **GPU compute and relay infrastructure** are approaching commodity — CUDA kernels and WebSocket relays are well-understood engineering, differentiated only by domain-specific application.
- **The coordination layer** (VisionClaw itself) is genesis — no existing platform combines formal reasoning, sovereign identity, and agent governance at this architectural level.

## Upstream

VisionClaw's protocol layer is built on [Melvin Carvalho](https://github.com/melvincarvalho)'s [JavaScriptSolidServer (JSS)](https://github.com/JavaScriptSolidServer/JavaScriptSolidServer) and [DID:Nostr](https://github.com/nicholasgasior/did-nostr). JSS is the AGPL-3.0 reference implementation of the Solid Protocol and the canonical source for the feature set, protocol extensions, and Web Ledger micropayment system. solid-pod-rs is a Rust port; protocol-level decisions defer to the upstream JSS repository. See [MAINTAINERS.md](../../MAINTAINERS.md).
