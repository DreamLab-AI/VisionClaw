---
title: VisionClaw Agent Orchestration Guide
description: How external agents connect to VisionClaw, the ontology tools they use, and the Control Center's agent status surface
category: how-to
tags: [agents, ai, orchestration, mcp, multi-agent, docker, claude-flow]
updated-date: 2026-07-04
---

# VisionClaw Agent Orchestration Guide

## Overview

Agents run outside this repository. VisionClaw accepts their activity on `/wss/agent-events` and, if `MCP_HOST` or `MANAGEMENT_API_HOST` is set, polls them. Compose sets both hosts by default.

VisionClaw gives agents:

- seven read-only ontology tools: `ontology_discover`, `ontology_read`, `ontology_query`, `ontology_traverse`, `ontology_validate`, `ontology_check` and `ontology_status`
- optional Perplexity and RAGFlow services
- the agent status surface in the Control Center

---

## Quick Start

```bash
./scripts/launch.sh up dev

# Agents VisionClaw currently knows about
curl http://localhost:4000/api/bots/agents

# API health
curl http://localhost:4000/api/health
```

---

## The 7 ontology tools

The tools are served by the VisionClaw REST API under `/api/ontology-agent/`.

### Tool Architecture

```mermaid
flowchart TB
    subgraph Agent["AI Agent"]
        MCP[MCP Tool Call]
    end

    subgraph API["VisionClaw REST API :4000"]
        Handler[ontology_agent_handler]
    end

    subgraph Services["Service Layer"]
        QS[OntologyQueryService]
        MS[OntologyMutationService]
    end

    subgraph Data["Data Stores"]
        Repo[OntologyRepository]
        Oxigraph[(Oxigraph embedded RDF store)]
        Whelk[Whelk EL++ Engine]
    end

    GitHub[GitHub PR]

    MCP -->|HTTP POST| Handler
    Handler --> QS
    Handler --> MS
    QS --> Repo
    QS --> Oxigraph
    QS --> Whelk
    MS --> Repo
    MS --> Whelk
    MS --> GitHub
```

### Typical Agent Workflow

1. **Discover** relevant classes with `ontology_discover`
2. **Read** promising hits via `ontology_read` to inspect definitions and axioms
3. **Traverse** the graph around a concept to understand context
4. **Query** with Cypher for precise relationship patterns
5. **Validate** new axioms without side-effects before committing
6. **Propose** a new note or amendment, triggering Whelk consistency checks
7. **Status** at any time to confirm service health

### 1. `ontology_discover` — Semantic Discovery

Find relevant ontology classes by keyword with Whelk inference expansion.

**REST**: `POST /api/ontology-agent/discover`

**Input**:
```json
{
  "query": "neural network",
  "limit": 10,
  "domain": "ai"
}
```

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| `query` | string | Yes | Keywords to search for |
| `limit` | integer | No | Max results (default: 20) |
| `domain` | string | No | Filter by domain prefix (e.g., `"ai"`, `"mv"`) |

**Output**: Array of `DiscoveryResult` objects, each with `iri`, `preferred_term`, `definition_summary`, `relevance_score`, `quality_score`, `domain`, `relationships[]`, `whelk_inferred`.

**Discovery pipeline**: keyword match → Whelk transitive closure expansion → semantic relationship fan-out → ranked results.

---

### 2. `ontology_read` — Read Enriched Note

Fetch a full ontology note with axioms, relationships, and schema context.

**REST**: `POST /api/ontology-agent/read`

**Input**:
```json
{ "iri": "mv:Person" }
```

**Output** (`EnrichedNote`): Full vault markdown, OWL metadata (physicality, role, domain, quality score), Whelk-inferred axioms, related notes with summaries, schema context for LLM grounding.

---

### 3. `ontology_query` — Validated Cypher Execution

Submit a Cypher-style query that `OntologyQueryService::validate_and_execute_cypher`
validates against the OWL schema and resolves against the embedded Oxigraph store
(ADR-2004). The request field is still named `cypher` for backwards compatibility; the
backing engine is no longer Neo4j.

**REST**: `POST /api/ontology-agent/query`

**Input**:
```json
{ "cypher": "MATCH (n:Person) RETURN n LIMIT 10" }
```

**Validation features**: checks all node labels against known OWL classes; Levenshtein distance hints for typos (e.g., `"Perzon"` → `"Did you mean Person?"`); built-in labels always pass; errors returned before execution.

---

### 4. `ontology_traverse` — BFS Graph Walk

Walk the ontology graph via breadth-first search from a starting class.

**REST**: `POST /api/ontology-agent/traverse`

**Input**:
```json
{
  "start_iri": "mv:Person",
  "depth": 3,
  "relationship_types": ["subClassOf", "has-part"]
}
```

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| `start_iri` | string | Yes | Starting class IRI |
| `depth` | integer | No | Max BFS depth (default: 3) |
| `relationship_types` | array | No | Filter to specific relationship types |

**Output** (`TraversalResult`): nodes and edges discovered during BFS walk.

---

### 5. `ontology_propose` — retired

`POST /api/ontology-agent/propose` is retired ([ADR-2116](../adr/ADR-2116-ontology-proposals-are-forum-action-requests-not-prs.md)) and answers `410 Gone` to every caller, with no authentication and no rate limit. The HTTP surface is read-only: `discover`, `read`, `query`, `traverse`, `validate`, `check` and `status`.

A change to the corpus is proposed with `vault propose <iri> --level content|schema`. It runs the Whelk and conflict checks as blockers and posts a kind-31402 to the forum. A person decides it with a signed kind-31403, and `vault apply <case>` writes the page ([ADR-2234](../adr/ADR-2234-vault-apply-writes-the-page-only-after-a-confirmed-decision.md): proposed, not yet run against a live forum or corpus).

---

### 6. `ontology_validate` — Axiom Consistency Check

Pre-flight axiom consistency against Whelk without creating a proposal.

**REST**: `POST /api/ontology-agent/validate`

**Input**:
```json
{
  "axioms": [
    { "axiom_type": "SubClassOf", "subject": "Cat", "object": "Animal" },
    { "axiom_type": "DisjointWith", "subject": "Cat", "object": "Dog" }
  ]
}
```

**Output** (`ConsistencyReport`): consistency status and explanation. Use it before `vault propose` to avoid failed proposals.

---

### 7. `ontology_status` — Service Health

Check ontology service health and statistics.

**REST**: `GET /api/ontology-agent/status`

**Output**: class count, axiom count, service health status. Poll at any time to detect unexpected state changes caused by concurrent agents.

### Ontology Tool Configuration

```toml
[ontology_agent]
auto_merge_threshold = 0.95
min_confidence       = 0.6
max_discovery_results = 50
require_consistency_check = true
github_owner         = "DreamLab-AI"
github_repo          = "VisionClaw"
github_base_branch   = "main"
notes_path_prefix    = "pages/"
pr_labels            = ["ontology", "agent-proposed"]
```

| Variable | Required | Description |
|----------|----------|-------------|
| `GITHUB_TOKEN` | No | Enables automatic PR creation |
| `GITHUB_OWNER` | No | GitHub repository owner |
| `GITHUB_REPO` | No | GitHub repository name |

---

## Perplexity AI Integration

Perplexity provides real-time web research with source citations. It is integrated at two levels: the MCP skill layer (for Claude Code agents) and the Rust service layer (for VisionClaw API handlers).

### Integration Points

| Layer | Location |
|-------|----------|
| MCP Skill | `multi-agent-docker/skills/perplexity/` |
| Rust Service | `src/services/perplexity_service.rs` |
| API Handler | `src/handlers/perplexity_handler.rs` |
| Config (Rust service) | `AppFullSettings.perplexity` — `api_url`, `api_key`, `model` from settings, **not** env vars (`perplexity_service.rs:99-120`) |
| Config (MCP skill layer) | `PERPLEXITY_API_KEY` environment variable |
| Access gate | `PERPLEXITY_ENABLED_PUBKEYS` env (`feature_access.rs:20`) — who may call, not where it calls |

### Available Models

| Model | Speed | Sources | Use Case |
|-------|-------|---------|----------|
| `sonar` | Fast | 5–10 | Quick factual lookups (default) |
| `sonar-pro` | Medium | 10–15 | Comprehensive research |
| `sonar-reasoning` | Slower | 15+ | Complex multi-step analysis |

### MCP Tools

**`perplexity_search`** — Quick factual search:
```javascript
perplexity_search({
  query: "current UK mortgage rates major banks",
  max_sources: 10
})
// Returns: { content: "...", sources: [{title, url}, ...] }
```

**`perplexity_research`** — Deep research with synthesis:
```javascript
perplexity_research({
  topic: "AI trends UK enterprise 2025",
  format: "executive summary",
  depth: "deep",
  max_sources: 15
})
// Returns: { summary, key_points[], sources[], confidence }
```

**`perplexity_generate_prompt`** — Prompt optimisation using five-element framework:
```javascript
perplexity_generate_prompt({
  goal: "market research for renewable energy ETFs",
  context: "UK retail investor £10K budget",
  constraints: "focus on 2024-2025 performance"
})
// Returns: { optimized_prompt, framework: {instruction, context, input, keywords[], output_format} }
```

### Query Routing

Perplexity is best used for:
- Current events and live web data not in the local graph store
- Market research and competitive analysis
- Technical documentation lookups with cited sources
- UK/European-centric research queries

Responses from `perplexity_research` can inform a proposal made with `vault propose`.

---

## RAGFlow Integration

RAGFlow provides document ingestion, vector storage, and semantic search for building persistent knowledge bases.

### Network Configuration

| Setting | Value |
|---------|-------|
| Docker network | `visionclaw_network` (external bridge) |
| Hostname | `turbo-devpod.ragflow` |
| Aliases | `turbo-devpod.ragflow`, `turbo-unified.local` |

### Rust Service Layer

| Component | Location |
|-----------|----------|
| Service | `src/services/ragflow_service.rs` |
| API Handler | `src/handlers/ragflow_handler.rs` |
| Data models | `src/models/ragflow_chat.rs` |

### Features

1. **Document ingestion** — PDF, Markdown, plain text; text extraction → chunking → embedding → vector storage
2. **Semantic vector search** — similarity matching, relevance ranking, context retrieval
3. **Chat interface** — conversational Q&A over the knowledge base with streaming responses and source citations
4. **Streaming** — real-time response generation via the VisionClaw WebSocket

### Connectivity Check

```bash
# Verify RAGFlow is reachable
docker network inspect visionclaw_network
docker exec visionclaw_container ping turbo-devpod.ragflow -c 3
```

---

## Natural Language Queries

Agents translate natural language queries into ontology tool calls or Perplexity/RAGFlow searches. The routing decision is made by the `AgentManagerActor` based on query semantics.

| Query Type | Routed To |
|------------|-----------|
| Graph structure / class hierarchy | `ontology_traverse` + `ontology_query` |
| Definition of a concept | `ontology_read` |
| Real-time / current information | Perplexity `sonar-pro` |
| Document search | RAGFlow vector search |
| New concept proposal | `vault propose` (not an HTTP tool) |
| Consistency check | `ontology_validate` |

**Example natural language → tool mapping**:

```
"What classes are related to NeuralNetwork?"
  → ontology_discover({query: "neural network"})
  → ontology_traverse({start_iri: "ai:NeuralNetwork", depth: 2})

"What are current AI trends in enterprise?"
  → perplexity_research({topic: "AI trends enterprise 2025", depth: "deep"})

"Is Cat a subclass of Animal consistent?"
  → ontology_validate({axioms: [{SubClassOf, Cat, Animal}]})
```

---

## Agent Lifecycle Management

### Agent Types

| Type | Role | Recommended Provider | Priority |
|------|------|----------------------|----------|
| **Coordinator** | Orchestration, task decomposition | Gemini (fast) | Critical |
| **Researcher** | Information gathering, analysis | Gemini | Medium–High |
| **Coder** | Code generation, refactoring | Claude | High |
| **Architect** | System design, patterns | Claude | High |
| **Tester** | Test creation, validation | OpenAI | High |
| **Reviewer** | Code review, security | Claude | Medium |
| **Analyzer** | Data analysis, insights | Gemini | Medium |
| **Optimizer** | Performance tuning | Claude | Medium |

### Spawning Agents

Via REST API:
```bash
POST /api/bots/spawn-agent-hybrid
{
  "agent-type": "researcher",
  "swarm-id": "main-swarm",
  "method": "mcp-fallback",
  "priority": "medium",
  "strategy": "adaptive",
  "config": {
    "search-depth": 5,
    "max-concurrent-tasks": 3,
    "timeout": 600
  }
}
```

Via REST:
```bash
# List active agents
GET /api/bots/agents

# Remove a task (there is no route that terminates an agent)
DELETE /api/bots/remove-task/{id}
```

### Per-User Note Ownership

Every ontology note has an `owner_user_id`. Agents inherit their user's identity through `AgentContext.user_id`:

```json
{
  "agent_context": {
    "agent_id": "researcher-001",
    "agent_type": "researcher",
    "user_id": "user-456",
    "confidence": 0.9
  }
}
```

Ownership rules:
- Agents can **create** notes only under their user's namespace
- Agents can **amend** only notes where `owner_user_id` matches their `user_id`
- **Read** and **discover** are unrestricted — the full graph is visible to all agents

### Agent Health Monitoring

```bash
# Health check interval: 10–120s (default 30s)
# Auto-restart on failure: configurable per deployment

# Check via telemetry poll
GET /api/bots/agents
# Returns: agent ID, type, health%, tasks completed, uptime

```

---

## Agent Surface in the Control Center

The docked, tabbed settings panel this section used to describe
(`IntegratedControlPanel`) was replaced by the
[Control Center](../explanation/control-center.md), a glass overlay with a
bottom-center dock and a top-right status cluster. The live agent surface today
is the **StatusCluster**: hover or focus its top-right pill to expand
`BotsStatusPanel` — the Agent Spawner, Active Agents Monitor, and Telemetry
Stream described below, restyled to the glass design language but functionally
unchanged.

### Agent Spawner

Six pre-configured agent type buttons: Researcher, Coder, Analyzer, Tester, Optimizer, Coordinator. Each spawns with default settings (priority, strategy, provider), via the `MultiAgentInitializationPrompt` dialog.

### Active Agents Monitor

Real-time view with status indicators: green (active), orange pulse (busy), red (error), gray (idle). Displays agent ID, type, health percentage, task count, uptime.

### Agent look-and-feel settings — now a Control Center group

The old `settings.agents.*` key space was a **phantom**: keys like
`settings.agents.visualization.node_size` and `settings.agents.monitoring.poll_interval`
existed in **neither** the client typed settings tree **nor** the Rust
`AppFullSettings`, so every read resolved `undefined` and `AgentNodesLayer` fell
back to hardcoded defaults. The components that once *claimed* to expose them —
`AgentControlPanel` and `SkillsTab` — were removed as dead code in commit
`7ae0393df` (2026-07-04).

The agent **look-and-feel** subset is now genuinely settings-manageable at its
real home. The server resolves the graph keys `"visionclaw" | "agent" | "bots"`
to `visualisation.graphs.visionclaw` (`app_settings.rs`), so agent nodes/edges/
labels persist under `visualisation.graphs.visionclaw.{nodes,edges,labels}.*` —
real fields on both Rust `GraphSettings` and the client typed mirror. These are
edited through the **Agents** group (hotkey `9`) in the
[Control Center](../explanation/control-center.md); `AgentNodesLayer` reads the
same typed paths (the phantom reads are gone).

| Look-and-feel control | Real settings path | Notes |
|----------|---------|-------|
| Show agents in graph | `visualisation.graphs.knowledge.nodes.nodeTypeVisibility.agent` | GraphManager's gate (Filtering & Quality group); the sole visibility authority. The graph key is `knowledge` ([ADR-2041](../adr/ADR-2041-graph-settings-key-knowledge.md)); since [ADR-2115](../adr/ADR-2115-github-sync-is-optional-and-off.md) the server rejects the retired `logseq` segment. |
| Agent node colour | `visualisation.graphs.visionclaw.nodes.baseColor` | Agents group → Agent Nodes |
| Agent node size | `visualisation.graphs.visionclaw.nodes.nodeSize` | Agents group → Agent Nodes |
| Agent node opacity / metalness / roughness | `visualisation.graphs.visionclaw.nodes.{opacity,metalness,roughness}` | Agents group → Agent Nodes |
| Agent edge colour / opacity / width | `visualisation.graphs.visionclaw.edges.{color,opacity,baseWidth}` | Agents group → Agent Edges |
| Agent labels (show / size / colour) | `visualisation.graphs.visionclaw.labels.{enableLabels,desktopFontSize,textColor}` | Agents group → Agent Labels |
| Per-agent-type colour palette | `visualisation.rendering.agentColors.{coordinator,coder,architect,analyst,tester,researcher,reviewer,optimizer,documenter,queen,default}` | Agents group → Agent Type Colours; typed both sides (`AgentColorsDTO` ← `DevConfig.agent_colors`), read by `getVisionClawColors` |
| Behaviour (glow, breathing, membrane, health bar) | `visualisation.graphTypeVisuals.agent.*` | Agents group → Behaviour (client-typed, localStorage) |
| Swarm hue tint | `visualisation.graphTypeVisuals.agent.swarmTint` | Client-only; read by `BotsVisualization → BotsNode` |
| Activity animation | `visualisation.animations.enableNodeAnimations` | Shared global node-animation switch |

**Telemetry poll interval** has no typed settings field: `AgentPollingService`
owns the primary `/graph/data?graph_type=agent` poll, and `AgentNodesLayer`'s
legacy `/api/bots/*` fallback uses a fixed `AGENT_TELEMETRY_POLL_SECONDS = 5`
constant. **Orchestration config** (spawn concurrency, provider, lifecycle
timeouts, log level) is a server-side concern and was never a wired client
settings surface; it is not part of the Agents visual group.

### Telemetry Stream

Dual display: **TELEMETRY mode** (DSEG font, timestamped status with color-coded severity) and **GOAP mode** (Goal-Oriented Action Planning with A* pathfinding visualisation, double-click to open full interface).

### Graph Integration

Agents appear as nodes in the main VisionClaw knowledge graph when "Show in Main Graph" is enabled. Node ID flag bits encode type:

- Bit 31 (`0x80000000`): agent node
- Bit 30 (`0x40000000`): knowledge node

Disable graph visualisation for swarms larger than 20 agents to maintain render performance.

---

## Troubleshooting

### Agents Won't Spawn

`GET /api/bots/agents` lists the agents VisionClaw knows about. Spawning is done by the external agent host, so check that `MCP_HOST` or `MANAGEMENT_API_HOST` names a reachable one.

### MCP Server Unresponsive

The MCP TCP server (port 9500) runs on the external agent host. Check `MCP_HOST` and `MCP_TCP_PORT`, then check the service there.

### Ontology Tools Return Errors

```bash
# Check VisionClaw API
curl http://localhost:4000/api/health

# Check ontology service status
curl http://localhost:4000/api/ontology-agent/status

# Review VisionClaw logs for Whelk errors
docker logs visionclaw_container | grep -i whelk
```

### Perplexity / RAGFlow Not Responding

```bash
# Perplexity: verify API key
echo $PERPLEXITY_API_KEY

# RAGFlow: verify network
docker network inspect visionclaw_network
ping turbo-devpod.ragflow

# Z.AI service
curl http://localhost:9600/health
sudo supervisorctl status claude-zai
```

### High CPU / Memory

- Reduce max concurrent agents (start at 5–10)
- Increase telemetry poll interval to 10–15s
- Disable graph visualisation for large swarms
- Check idle timeout — agents holding resources should be terminated

---

## Related Documentation

- [Agent Skills Catalog](../reference/agents-catalog.md) — all registered agent skills
- [System Overview](../explanation/system-overview.md) — hexagonal architecture and actor model
- [Actor Hierarchy](../explanation/actor-hierarchy.md) — 21-actor Actix supervision tree
