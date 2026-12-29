---
title: VisionClaw Documentation
description: Documentation hub for VisionClaw — a governed agentic mesh for real-time 3D knowledge-graph exploration with GPU-accelerated physics, OWL 2 EL ontology reasoning, and a multi-agent control surface.
---

# VisionClaw Documentation

> [VisionClaw](../README.md) · Documentation Hub

VisionClaw is a governed agentic mesh for real-time 3D knowledge-graph exploration: a Rust backend, CUDA GPU physics, OWL 2 EL ontology reasoning over an embedded Oxigraph triple store, and a multi-agent AI control surface.

## Quick start

```bash
git clone https://github.com/DreamLab-AI/VisionClaw.git
cd VisionClaw && cp env.example .env
./scripts/launch.sh up dev
```

`./scripts/launch.sh up dev` is the canonical launcher. The explicit fallback is `docker compose -f docker-compose.unified.yml --profile dev up -d` — `docker-compose.unified.yml` is the application compose file; `docker-compose.cloudflared.yml` is an optional standalone tunnel overlay that `launch.sh` does not use.

| Service | URL | Notes |
|---------|-----|-------|
| 3D graph frontend | <http://localhost:3001> | nginx |
| REST API | <http://localhost:4000/api> | HTTP + WebSocket |
| Solid pod | <http://localhost:3001/solid/> | per-user pod storage; embedded, no separate port |
| Codescape (dev nginx) | <http://localhost:3001/codescape/> | opt-in, `./scripts/launch.sh up dev --sidecars=codescape` (or the launch menu); code-graph section, separate workspace ([ADR-2143](adr/ADR-2143-codescape-section-separate-workspace-and-port.md)) |
| Codescape (direct) | <http://localhost:4100> | loopback by default; hook ingest `:4101` stays on `visionclaw_network`, never published |
| MCP TCP (external agent host) | `MCP_HOST`:`MCP_TCP_PORT` (port 9500). An unset or empty host turns it off | outbound poll by `bots_client.rs` for agent-state snapshots; no WebSocket replacement is planned; configuration in [ADR-2088](adr/ADR-2088-bots-client-status-resolved-values.md) |

The graph store is the embedded Oxigraph triple store backed by SQLite ([ADR-2004](adr/ADR-2004-oxigraph-sqlite-persistence.md)). Neo4j is fully removed ([ADR-132](archive/adr/ADR-132-neo4j-removal-oxigraph-adoption.md)) and there is no separate database browser UI.

## System at a glance

| Layer | Facts |
|-------|-------|
| Backend | 428 Rust files (~178K LOC); 27 Actix actors (14 service + 13 GPU; +12 WebSocket session); 44 hexser handlers (19 directive + 25 query), no CQRS bus (ADR-089); 7 ports, 10 adapters; 19 workspace members (the root package and 18 crates) |
| GPU physics | 56 CUDA `__global__` kernels across 6 `.cu` files (3,845 LOC); mandatory GPU compute (no CPU physics fallback); 212 B `SimParams` + 5 `__device__` globals |
| Client | Desktop: 953 TypeScript/TSX files (574 non-test), 15 feature modules, Three.js `WebGPURenderer` (WebGL2 fallback); XR: Godot 4.8-beta2 + `godot-rust` + OpenXR (`gl_compatibility`, no bloom) |
| Ontology | Whelk-rs OWL 2 EL + SHACL-lite + JSON-LD validation + PROV-O provenance (PRD-022); 7 read-only ontology tools |
| Wire protocol | Full-snapshot V5 (`0x05`, 8-byte broadcast seq + 52 B V3 records) streamed in per-client acknowledged chunks ([ADR-2141](adr/ADR-2141-positions-are-streamed-per-client-until-acknowledged.md)) — **V4 delta encoding is retired** |
| Decision record | 99 living ADR-2xxx records in [adr/](adr/README.md); the frozen legacy corpus under [archive/](archive/) holds 120 ADRs, 26 PRDs and 15 DDD context maps |

## Documentation map

Documentation follows the [Diátaxis](https://diataxis.fr/) framework — each quadrant serves a distinct need. Outside the four quadrants, `docs/` also carries the security audit, screenshots and media assets, diagram sources, gap-close evidence, estate-closeout receipts and the dream-cycle ledger.

| Category | Purpose | Start here |
|----------|---------|-----------|
| **Visualisation System** | Unified hub for Desktop & Immersive XR — layouts, forces, GPU DAG, layering, clustering, colouring, filtering, sorting, single/dual-node interaction, pinning, multiple views, and shared rooms | [visualisation/](visualisation/README.md) |
| Tutorials | Learning-oriented lessons that teach VisionClaw by doing | [tutorials/](tutorials/README.md) |
| How-to | Task recipes for deployment, development, operations, and features | [how-to/](how-to/README.md) |
| Explanation | Concepts and rationale — architecture, physics, ontology, security | [explanation/](explanation/system-overview.md) |
| Reference | Exhaustive specifications — REST, WebSocket, binary protocol, schema, config | [reference/](reference/README.md) |
| Decisions | Architecture Decision Records governing every major design choice | [adr/](adr/) |
| Diagrams as code | Topical pointer to the citation-verified VisionFlow Mermaid corpus (`ET-18`, `VC-01`–`VC-72`) | [diagrams/](diagrams/README.md) |
| Formal record (frozen) | Legacy Product Requirements and Domain-Driven Design context maps — rationale only, never authority | [archive/prd/](archive/prd/) · [archive/ddd/](archive/ddd/) |

### Entry points by audience

- **Exploring the 3D & XR visualisation** — Start at the [Visualisation System Hub](visualisation/README.md), then explore [Desktop Navigation](how-to/navigation-guide.md), [Explore, Filtering & Sorting](how-to/features/filtering-nodes.md), [Visual Encoding, Colour & Clustering](how-to/features/visual-encoding-colour-and-clustering.md), [Layouts, Forces, Layering & GPU DAG](how-to/features/layout-forces-and-gpu-dag.md), [Interaction, Pinning, Views & Collaboration](how-to/features/interaction-pinning-and-collaboration.md), and [Immersive XR Controls](how-to/features/immersive-controls.md).
- **New user** — Start with [What is VisionClaw?](tutorials/what-is-visionclaw.md), then [Installation](tutorials/installation.md), [Your first graph](tutorials/first-graph.md), and the [navigation guide](how-to/navigation-guide.md).
- **Developer** — Building against the API: [REST API](reference/rest-api.md), [WebSocket protocol](reference/websocket-protocol.md), [Binary protocol](reference/binary-protocol.md). Understanding the internals: [System overview](explanation/system-overview.md), [Backend architecture](explanation/backend-architecture.md), [Client architecture](explanation/client-architecture.md), and [Physics & GPU engine](explanation/physics-gpu-engine.md). Contributing: [CONTRIBUTING](CONTRIBUTING.md) and the [development guide](how-to/development.md).
- **Debugging and architecture audits** — [Tracing one agent write across seven layers](developer/tracing-one-write.md) (the command at each hop to find which layer dropped a request) and the [actor bypass inventory](developer/actor-bypass-inventory.md) (per-site recommendations for X-2; recommendations only, nothing deleted).
- **Operator** — Running it in production: [Deployment](how-to/deployment.md), the [operations runbooks](how-to/operations/README.md), [Configuration reference](reference/configuration.md), [Known issues](KNOWN_ISSUES.md), and the [pre-demo security audit (2026-08-21)](security/PRE-DEMO-SECURITY-AUDIT-2026-08-21.md).

## Codescape section

Codescape is a separate section (live code-graph view with voice), not part of the knowledge-work system.

| Document | What it covers |
|----------|----------------|
| [ADR-2143](adr/ADR-2143-codescape-section-separate-workspace-and-port.md) | Decision, invariants, phase plan, Amendments A1-A5 |
| [BASELINE-architecture](BASELINE-architecture.md) §Codescape (separate section, ADR-2143) | Workspace, ports, isolation layers |
| [PROTOCOL-registry](PROTOCOL-registry.md) §Second producer: Codescape | V3/V5 field mapping, `0x23`, 404 list |
| [XR-client](XR-client.md) §Codescape as a second server | Pointing the Godot client at Codescape, known divergences |
| [Evidence P0](evidence/codescape/P0/README.md) · [Evidence P1](evidence/codescape/P1/README.md) | Gate output, performance, conformance, headset run |

## Known issues

Before debugging unexpected behaviour, check [KNOWN_ISSUES.md](KNOWN_ISSUES.md) — it tracks active P1/P2 bugs and their workarounds.

## Agent runtime

Agent runtimes are external to VisionClaw. [Stratum](https://github.com/DreamLab-AI/stratum) runs the agent workspaces this project uses and is pinned here, for reference, as the `stratum-node/` submodule. It does not serve the agent-roster, Management API or `/wss/agent-events` contracts, so those integrations stay off until you point them at a service of your own ([Subsystems](explanation/subsystems.md#the-agent-runtime-contracts)). Agentbox, the former runtime, was retired on 19 December 2026.

## Contributing and history

- [Contributing](CONTRIBUTING.md) — workflow, branching conventions, code standards
- [Changelog](CHANGELOG.md) — version history and release notes

---

*Maintained by DreamLab AI — [Issues](https://github.com/DreamLab-AI/VisionClaw/issues) · [Discussions](https://github.com/DreamLab-AI/VisionClaw/discussions)*
