---
title: Sibling Subsystems and Federation Seams
description: The canonical map of the sibling repositories VisionClaw works with — solid-pod-rs, nostr-rust-forum and the external agent runtime — and the exact seams that bind them over Nostr without a shared database
---

# Sibling Subsystems and Federation Seams

> [VisionClaw Docs](../README.md) · [Explanation](README.md)

VisionClaw is the **integration substrate** of the DreamLab ecosystem. It owns the knowledge graph, the GPU physics layout, the broker workbench, and the write-back saga. It does not own agent execution, pod storage, or community messaging — those belong to three sibling repositories that federate with VisionClaw rather than living inside it.

This document maps each sibling to its role and, critically, to the **seam** it exposes to VisionClaw. A seam is a small, typed contract: a WebSocket endpoint, a Nostr event kind, an HTTP auth header. There is no shared database, no shared process, and no shared build. Federation is held together by three contracts — `did:nostr:<64-hex>` identity, the IS-Envelope message shape, and a NIP-42-gated relay mesh — described in [Ecosystem Convergence](./ecosystem-convergence.md). Here we describe only the boundaries.

VisionClaw itself is a Cargo workspace of 19 members: the root package and 18 crates. The siblings are separate repositories with independent release cadences. Each connects through a named port or relay kind, never through linked source.

---

## The federation at a glance

```mermaid
flowchart LR
    VC["VisionClaw<br/>(integration substrate)"]
    AB["External agent runtime<br/>(none connected by default)"]
    SP["solid-pod-rs<br/>(Solid LDP + WAC)"]
    FM["nostr-rust-forum<br/>(forum + governance relay)"]
    RELAY[("Nostr relay mesh<br/>NIP-42 AUTH-gated")]

    AB -->|"/wss/agent-events (ADR-059)"| VC
    VC -->|"roster (:9500) and task (:9090) polls"| AB
    AB -->|"ACSP kinds 31400-31405"| RELAY
    VC -->|"ACSP producer (src/services/acsp)"| RELAY
    RELAY -->|"governance panels"| FM
    FM -->|"kind-31403 case decisions"| VC
    VC -->|"git-over-HTTP + NIP-98"| SP
    SP -->|"LDP / WAC reads"| VC
    AB -->|"agent pods"| SP

    classDef self fill:#0b6,stroke:#063,color:#fff
    class VC self
```

Every arrow except the two polls carries the same `did:nostr` identity primitive. No arrow carries a database connection. The four repositories share keys and message shapes, not schemas or storage.

---

## The agent runtime

**Repository:** [github.com/DreamLab-AI/stratum](https://github.com/DreamLab-AI/stratum) · **In-tree as:** the `stratum-node/` submodule, pinned for reference and for checks that read its shipped profiles; nothing in the build reads it

[Stratum](https://github.com/DreamLab-AI/stratum) is the agent runtime this project uses. It is a self-hosted node: each member has a `did:nostr` key, a Solid pod and a private coding workspace. Its [status ledger](https://github.com/DreamLab-AI/stratum/blob/main/docs/status.md) says how far each part has been run. VisionClaw work happens inside those workspaces, and `./scripts/launch.sh workspace` attaches to one.

**The two nodes are not connected yet.** Pairing a Stratum node with VisionClaw is decided but not built ([Stratum D11](https://github.com/DreamLab-AI/stratum/blob/main/docs/design/ADR.md)). Stratum has no client for the contracts below, so they have no producer unless you run one.

Agentbox, the runtime these contracts were first built for, was retired on 19 December 2026. Its name survives in identifiers that the code still uses, such as `urn:agentbox:*` and `cross_from_agentbox()` ([Identifier taxonomy](../IDENTIFIER-taxonomy.md#cross-substrate-mapping-legacy-urnagentbox--visionclaw)).

### The agent runtime contracts

VisionClaw offers these to any external runtime. Each is off, or simply idle, until something is configured to use it.

| Seam | Direction | Contract |
|------|-----------|----------|
| **`/wss/agent-events`** | runtime → VisionClaw | WebSocket ingest for a signed caller with the editor role. Inbound `agent_action` events carry the legacy numeric IDs **plus** optional `source_urn`, `target_urn`, and `pubkey` (legacy `urn:agentbox:*` grammar accepted). They drive a transient beam on every client; the gluon attractive-force effect is deferred pending a transient-edge GPU buffer (see the ADR-059 addendum). Governed by [ADR-059](../archive/adr/ADR-059-bidirectional-agent-channel-server.md). To try it, use the [dev driver](../how-to/operations/agent-beams-dev-driver.md). |
| **ACSP kinds 31400–31405** | producer → relay → forum | The Agent Control Surface Protocol. VisionClaw's producer (`src/services/acsp/`) publishes panel definitions (31400), panel state (31401/31404), broker cases (31402), and consumes signed case decisions (31403). Any other agent can publish on the same kinds; the relay admits only registry-listed agent pubkeys. |
| **Agent roster, MCP over TCP `:9500`** | VisionClaw → runtime | `bots_client.rs` polls for agent-state snapshots every 2 s. Off unless `MCP_HOST` (or its legacy name `CLAUDE_FLOW_HOST`) is set ([ADR-2088](../adr/ADR-2088-bots-client-status-resolved-values.md)). |
| **Management API `:9090`** | VisionClaw → runtime | Task creation, status and cancellation (`src/services/management_api_client.rs`), and the task poll of `agent_monitor_actor`. Off unless `MANAGEMENT_API_HOST` is set. |

The **BC20 anti-corruption layer** translates the legacy URN namespace, `urn:agentbox:<kind>:[<scope>:]<local>`, into `urn:visionclaw:<kind>:<hex>:<local>` at the ingest edge. See [Bounded Contexts](./bounded-contexts.md) for the full context map.

A fifth, read-only seam is the [ontology tools](../reference/mcp-tools.md) (`discover`, `read`, `query`, `traverse`, `validate`, `check`, `status`), plain HTTP endpoints over the embedded Oxigraph store. Agents ground their reasoning in the formal ontology without holding a database handle.

---

## solid-pod-rs — the pod foundation

**Repository:** [github.com/DreamLab-AI/solid-pod-rs](https://github.com/DreamLab-AI/solid-pod-rs) · **Role:** Cargo dependency and Solid pod sidecar (`:8484`)

solid-pod-rs is a separate repository providing a Rust Solid server: LDP resources, Web Access Control (WAC), OIDC and NIP-98 authentication, a git-over-HTTP backend, mashlib rendering, and `did:nostr` resolution. It is the **source of truth** for knowledge bases. VisionClaw consumes it two ways: as a library crate, and as a running sidecar pod.

### The VisionClaw-facing seam

VisionClaw treats every pod as a git remote, not as an API. Access is granted by the pod owner adding VisionClaw's `did:nostr` to a WAC ACL — never by issuing a platform token.

| Seam | Contract |
|------|----------|
| **git-over-HTTP + NIP-98** | VisionClaw clones a knowledge base from a pod and pushes enrichments back, signing each transport with a NIP-98 header derived from its server `did:nostr`. The push carries provenance trailers (URN, proposed-by, approved-by, broker-case, reasoning-hash). |
| **LDP read + WAC gate** | The pod mediates who may read and write through its `.acl` resources. VisionClaw holds no separate permission model; the pod's WAC is authoritative. |
| **URN ↔ Solid mapping** | The deterministic mapping from `urn:visionclaw:` identifiers to pod resource URLs is the addressing seam. See [URN/Solid Mapping](../reference/urn-solid-mapping.md). |

VisionClaw runs its own pod as a sidecar — see [Solid Sidecar Architecture](./solid-sidecar-architecture.md) and [User-Agent Pod Design](./user-agent-pod-design.md). Practical recipes are in [Solid integration](../how-to/integration/solid-integration.md), [Solid pod creation](../how-to/integration/solid-pod-creation.md), and [git-over-HTTP](../how-to/integration/git-over-http.md). solid-pod-rs internals stay in their own repository; this map gives only the boundary.

---

## nostr-rust-forum — the coordination plane

**Repository:** [github.com/DreamLab-AI/nostr-rust-forum](https://github.com/DreamLab-AI/nostr-rust-forum) · **Role:** forum kit and governance relay

nostr-rust-forum is a separate repository of `nostr-bbs-*` Rust crates — a Cloudflare-edge Nostr relay, a Leptos WASM forum client, WebAuthn/NIP-07 auth, and community moderation. It provides human-to-human and human-to-agent text coordination over Nostr. For VisionClaw it is the **governance surface**: the place where broker cases become visible to people.

### The VisionClaw-facing seam

| Seam | Contract |
|------|----------|
| **Governance page renders ACSP** | The forum's `/community/governance` page renders VisionClaw's ACSP panels (kinds 31400–31405) as interactive review surfaces. A VisionClaw agentic actor needing human sign-off opens a kind-31402 broker case; the forum renders it; a human decides; the signed kind-31403 `CaseDecision` returns to the owning actor. |
| **Relay mesh membership** | The forum relay is one node in the NIP-42 AUTH-gated mesh alongside VisionClaw's server-side Nostr publisher (`src/services/nostr_service.rs`; there is no `ServerNostrActor` on `main` — that actor lives only on the unmerged `crashbug` branch). Events are IS-Envelope-shaped and NIP-59 gift-wrapped across relay boundaries. |
| **Optional messaging** | Enrichment feedback and human-to-agent chat can flow as forum threads, but the forum is an optional surface — VisionClaw functions without it. |

The agent-facing detail of how panels are produced and consumed is in [Agent Control Surface](./agent-control-surface.md). The forum's own architecture (auth flow, relay Durable Objects, client crates) stays in its repository.

---

## Ownership boundaries

The cleanest way to read the federation is by what each repository owns and what it never touches.

| Repository | Owns | Never owns |
|------------|------|------------|
| **VisionClaw** | Knowledge graph, GPU physics, broker gating, write-back saga, binary position stream | Agent execution, pod storage, community UI |
| **Stratum** | Agent workspaces, isolated jobs, member pods and keys, model access | Knowledge-graph schema, GPU layout, the broker decision record |
| **solid-pod-rs** | Pod storage, WAC, NIP-98/OIDC auth, git backend, DID resolution | Reasoning, physics, broker workflow |
| **nostr-rust-forum** | Forum UI, governance rendering, edge relay, moderation | Knowledge mutation, pod writes, GPU compute |

Because the boundaries are clean, each repository releases independently. A VisionClaw deploy depends on a solid-pod-rs crate version, and federates with whichever forum relays its mesh configuration lists — without any of them sharing a build or a database. See [Deployment Topology](./deployment-topology.md) for how these run side by side, and [Security Model](./security-model.md) for how the relay mesh and WAC together enforce trust boundaries.

---

## See also

- [Ecosystem Convergence](./ecosystem-convergence.md) — the full data lifecycle and the three binding contracts
- [System Overview](./system-overview.md) — VisionClaw's own three layers
- [Bounded Contexts](./bounded-contexts.md) — the BC20 anti-corruption layer and context map
- [Agent Control Surface](./agent-control-surface.md) — ACSP kinds 31400–31405 in detail
- [Solid Sidecar Architecture](./solid-sidecar-architecture.md) — the embedded pod
- **Governing decisions:** [ADR-059: Bi-directional Agent Channel](../archive/adr/ADR-059-bidirectional-agent-channel-server.md)
- **History:** [PRD-004](../archive/prd/PRD-004-agentbox-visionclaw-integration.md), the archived integration plan for the former runtime
