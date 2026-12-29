---
title: How-To Guides
description: Task-oriented recipes for deploying, developing, operating, and extending VisionClaw — grouped into Core, Features, Integration, and Operations.
---

# How-To Guides

> [VisionClaw Docs](../README.md) · How-To Guides

Practical, task-focused recipes. Each guide assumes VisionClaw is already running; if it is not, start with [Installation](../tutorials/installation.md) and [Deploy VisionClaw](deployment.md). For concepts and rationale see [Explanation](../explanation/system-overview.md); for exhaustive lookups see [Reference](../reference/README.md).

---

## Core

Day-to-day tasks for deploying, building, and driving the system.

| Guide | Task |
|-------|------|
| [Deploy VisionClaw](deployment.md) | Launch the Docker stack with `./scripts/launch.sh`, build natively with the GPU feature, install CUDA 13.1, and verify the service URLs. |
| [Development Guide](development.md) | Set up the Rust/React toolchain locally, navigate the project structure, run the test workflow, and add new features. |
| [Agent Orchestration](agent-orchestration.md) | Deploy, configure, and coordinate the multi-agent AI system via the Docker multi-container setup, MCP tools, and the Control Center's agent status surface. |
| [REST API Usage](rest-api-usage.md) | Integrate against the REST API — authentication, common workflows, error handling, pagination, and pairing with the WebSocket stream. |
| [Performance Profiling](performance-profiling.md) | Identify and diagnose bottlenecks across GPU physics, WebSocket throughput, the render pipeline, and Oxigraph queries. |
| [Quest 3 & Desktop-VR Setup](xr-quest3-setup.md) | Install the Godot 4.8-beta2 + OpenXR XR client on Meta Quest 3 or desktop VR, pin TLS certificates, pair a NIP-46 remote signer, and enter a shared room. |
| [Desktop Navigation Guide](navigation-guide.md) | Drive the 3D desktop interface — mouse controls, Fit scopes, three-body framing, exact keyboard shortcuts, dock dials, Ask box, and SpacePilot 6DOF input. |
| [Use the Broker Inbox](use-broker-inbox.md) | Where decisions on proposed changes are made; the bridge-candidate inbox is not in the source. |
| [ComfyUI SAM3D Setup](comfyui-sam3d-setup.md) | Stand up the ComfyUI SAM3D Docker service for 3D asset generation. |

---

## Features

How to use specific client and graph capabilities. For the unified map across desktop and XR, start at [VisionClaw Visualisation System](../visualisation/README.md).

| Guide | Task |
|-------|------|
| [Layouts, Forces, Layering & GPU DAG](features/layout-forces-and-gpu-dag.md) | Choose layout modes, tune GPU physics and domain repulsion, shape hierarchy/DAG layers, and manage Rest When Settled and persistence. |
| [Visual Encoding, Colour & Clustering](features/visual-encoding-colour-and-clustering.md) | Colour and size nodes from the columnar node table, inspect community core hulls and bridges, and compute client-side hop distances. |
| [Explore, Filtering & Sorting](features/filtering-nodes.md) | Filter, sort, and crossfilter via the highlight mask, Explore drawer widgets, CSV export, interactive Legend, and relation dimming. |
| [Interaction, Pinning, Views & Collaboration](features/interaction-pinning-and-collaboration.md) | Use single and dual-node drag-holds vs explicit pins, multiple views and volumes over the same spatial data, Solid views, and desktop + headset shared rooms. |
| [Immersive XR Controls](features/immersive-controls.md) | Drive the Godot 4.8-beta2 OpenXR client with controllers or Quest bare hands, spatial volumes and portals, gesture guards, Hold-to-Talk, and the Six Places HUD. |
| [Auth & User Settings](features/auth-user-settings.md) | Configure server-side authentication middleware and per-user settings lookup. |
| [Command Palette](features/command-palette.md) | Use and extend `Ctrl/Cmd+K` fuzzy search across ~244 settings, splat scenes, and custom commands. |
| [Discovery, Search & Insight Intents](features/discovery-search.md) | Search in Explore, run deterministic Ask-box insight intents, explore RuVector memory, and call ontology discovery. |
| [Hierarchy Integration (Retired)](features/hierarchy-integration.md) | Retirement pointer to current Ontology browser and `Layout › Hierarchy` controls. |
| [Pathfinding & Hop Distance](features/intelligent-pathfinding.md) | Run local BFS hop distances and shortest paths on desktop, or call GPU SSSP and backend semantic traversal routes. |
| [Local File Sync Strategy](features/local-file-sync-strategy.md) | Apply the two-pass parser, visibility classification, and Pod-first graph-commit saga. |
| [Building Graph Queries](features/natural-language-queries.md) | Build visual triple-pattern queries in XR, expand relations or run SPARQL on desktop, or translate drafts via legacy `/api/nl-query/*`. |
| [Nostr Authentication](features/nostr-auth.md) | Enforce NIP-07/NIP-98 browser-extension authentication before application access. |
| [Onboarding](features/onboarding.md) | Understand the welcome tour status (disabled) and programmatic hooks. |
| [Ontology Parser](features/ontology-parser.md) | Configure OWL 2 parsing and the vault Markdown conventions it reads. |
| [Voice Integration](features/voice-integration.md) | Configure the STT/TTS voice pipeline. |
| [Voice Routing](features/voice-routing.md) | Route voice capture and push-to-talk configuration. |

---

## Integration

Connecting VisionClaw to external services and the Solid data plane.

| Guide | Task |
|-------|------|
| [ComfyUI Service Integration](integration/comfyui-service-integration.md) | Run ComfyUI as a supervised service on port 8188 with the API bridge. |
| [Git over HTTP](integration/git-over-http.md) | Enable the git smart-HTTP backend on a Solid pod, then clone and push pod containers as git remotes with WAC authorisation and NIP-98 signed push. |
| [Solid Pod Integration](integration/solid-integration.md) | The user's pod: saved graph views, the pod browser and the editor. |
| [Solid Pod Creation](integration/solid-pod-creation.md) | Provision and manage per-user Solid Pods. |

---

## Operations

Running and maintaining VisionClaw in production. See the [Operations index](operations/README.md) for the key metrics overview.

| Guide | Task |
|-------|------|
| [Configuration](operations/configuration.md) | Set environment variables, runtime settings, and YAML configuration. |
| [Maintenance](operations/maintenance.md) | Run routine maintenance, backups, and graph-store (Oxigraph) housekeeping. |
| [Security](operations/security.md) | Apply authentication hardening, secrets management, and SSRF mitigations. |
| [Telemetry & Logging](operations/telemetry-logging.md) | Set up structured logging, metrics, and observability. |
| [Troubleshooting](operations/troubleshooting.md) | Resolve common errors with diagnostic commands and known-issue notes. |
| [Metrics Reference](operations/metrics.md) | Look up exposed counters, gauges, and histograms. |
| [Pipeline Admin API](operations/pipeline-admin-api.md) | Manage the semantic intelligence pipeline lifecycle through admin REST endpoints. |
| [Pipeline Operator Runbook](operations/pipeline-operator-runbook.md) | Follow the on-call playbook for monitoring, common issues, and recovery. |
| [Power-User Pod Bootstrap](operations/power-user-bootstrap.md) | Bootstrap a power-user Solid Pod for advanced workflows. |
| [Server Nostr Identity](operations/server-nostr-identity.md) | Manage the server's Nostr identity and key operations. |
| [Forum Runbook](operations/forum-runbook.md) | Operate the nostr-rust-forum (nostr-bbs-rs) service. |
| [solid-pod-rs Runbook](operations/solid-pod-rs-runbook.md) | Operate the solid-pod-rs Solid server. |
| [Corpus Regeneration Scaling](operations/corpus-regen-scaling-runbook.md) | Scale corpus regeneration (R3) under load. |
| [Bridge Audit Drift](operations/bridge-audit-drift-runbook.md) | Detect and remediate bridge audit drift (R1). |

---

## See also

- [Tutorials](../tutorials/README.md) — start here if you are learning VisionClaw from scratch.
- [Reference](../reference/README.md) — exhaustive API, protocol, and configuration lookups.
- [System Overview](../explanation/system-overview.md) · [Deployment Topology](../explanation/deployment-topology.md) · [Security Model](../explanation/security-model.md) — the concepts behind these tasks.
- Governing ADRs: [ADR-080 — Forum-Kit Deployment Topology Patterns](../archive/adr/ADR-080-forum-kit-deployment-topology-patterns.md) · [ADR-011 — Auth Enforcement](../archive/adr/ADR-011-auth-enforcement.md)
