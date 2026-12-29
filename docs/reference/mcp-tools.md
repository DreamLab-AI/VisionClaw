---
title: MCP Tools Reference
description: The 7 native VisionClaw ontology tools (discover, read, query, traverse, validate, check, status), their input/output contracts, and the outbound MCP TCP roster poll.
---

# MCP Tools Reference

> [VisionClaw Docs](../README.md) · [Reference](README.md)

VisionClaw exposes a small, governed Model Context Protocol (MCP) surface for
agent reasoning over the ontology and knowledge graph. There are two distinct
surfaces, and they must not be confused:

1. **Native ontology MCP tools (7)** — the canonical, supported surface.
   Served as HTTP endpoints under `/ontology-agent/*` on the API server
   (`:4000`). These are the tools documented in full below.
2. **MCP TCP `:9500`** — an outbound poll VisionClaw makes to the MCP TCP server
   you configure, for agent-state snapshots (ADR-2088). See the final section.

What the native tools may answer is governed by
[ADR-2127](../adr/ADR-2127-ontology-agent-answers-distinguish-not-asserted-from-false.md), and
proposals by [ADR-2116](../adr/ADR-2116-ontology-proposals-are-forum-action-requests-not-prs.md).

---

## Tool surface at a glance

| MCP tool | Method · endpoint | Side | Auth |
|----------|-------------------|------|------|
| `ontology_discover` | `POST /ontology-agent/discover` | read | anonymous |
| `ontology_read` | `POST /ontology-agent/read` | read | anonymous |
| `ontology_query` | `POST /ontology-agent/query` | read | anonymous |
| `ontology_traverse` | `POST /ontology-agent/traverse` | read | anonymous |
| `ontology_validate` | `POST /ontology-agent/validate` | read | anonymous |
| `ontology_status` | `GET /ontology-agent/status` | read | anonymous |
| `ontology_check` | `POST /ontology-agent/check` | read | anonymous |
| ~~`ontology_propose`~~ | `POST /ontology-agent/propose` | retired | `410 Gone` |

### Read-only surface

`POST /api/ontology-agent/propose` is retired ([ADR-2116](../adr/ADR-2116-ontology-proposals-are-forum-action-requests-not-prs.md)) and answers `410 Gone` to every caller, with no authentication and no rate limit. The HTTP surface is read-only: `discover`, `read`, `query`, `traverse`, `validate`, `check` and `status`.

A change to the corpus is proposed with `vault propose <iri> --level content|schema`. It runs the Whelk and conflict checks as blockers and posts a kind-31402 to the forum. A person decides it with a signed kind-31403, and `vault apply <case>` writes the page ([ADR-2234](../adr/ADR-2234-vault-apply-writes-the-page-only-after-a-confirmed-decision.md): proposed, not yet run against a live forum or corpus).

### Request and response field casing

Request bodies use **camelCase** keys (`startIri`, `relationshipTypes`,
`agentContext`). Response payloads use **snake_case** keys
(`preferred_term`, `whelk_inferred`, `quality_score`), because the response
structs derive plain `serde` serialisation. Watch the boundary.

### Routing

```mermaid
flowchart LR
    AGENT["Agent / MCP client"]
    ROUTER["MCP tool router"]
    REST["REST handler<br/>/ontology-agent/*"]
    QSVC["OntologyQueryService<br/>(read tools)"]
    OXI["Oxigraph + SQLite<br/>(ADR-2004)"]
    WHELK["Whelk-rs<br/>OWL 2 EL reasoner"]
    AGENT -->|"tool call"| ROUTER
    ROUTER -->|"HTTP :4000"| REST
    REST -->|"discover / read / query / traverse / validate / check"| QSVC
    QSVC --> OXI
    QSVC --> WHELK
```

---

## ontology_discover

Semantic discovery of ontology classes via the class hierarchy plus Whelk
inference. Returns scored candidates, including results reached only through
inferred subsumption.

**Endpoint**: `POST /ontology-agent/discover`

**Input**

| Field | Type | Required | Default | Description |
|-------|------|----------|---------|-------------|
| `query` | string | yes | — | Free-text discovery query |
| `limit` | integer | no | `20` | Maximum results |
| `domain` | string | no | — | Restrict to a single domain |

**Output**

```json
{
  "success": true,
  "count": 2,
  "results": [
    {
      "iri": "https://narrativegoldmine.com/ns/v1#Concept",
      "preferred_term": "Concept",
      "definition_summary": "A unit of meaning in the shared ontology.",
      "relevance_score": 0.91,
      "quality_score": 0.78,
      "domain": "knowledge",
      "relationships": [
        { "rel_type": "subClassOf", "target_iri": "...#Entity", "target_term": "Entity" }
      ],
      "whelk_inferred": false
    }
  ]
}
```

`whelk_inferred: true` marks a result that was reached through Whelk inference
rather than a direct lexical match.

---

## ontology_read

Read a single note (ontology class) with its full context: vault markdown,
ontology metadata, Whelk axioms (asserted and inferred), related notes, and a
pre-rendered schema context string for query grounding.

**Endpoint**: `POST /ontology-agent/read`

**Input**

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| `iri` | string | yes | Class IRI to read |

**Output** — `{ "success": true, "note": EnrichedNote }`, where `EnrichedNote`:

| Field | Type | Description |
|-------|------|-------------|
| `iri` | string | Class IRI |
| `term_id` | string | Stable term identifier |
| `preferred_term` | string | Display label |
| `markdown_content` | string | Full vault markdown |
| `ontology_metadata` | object | `owl_class`, `physicality`, `role`, `domain`, `quality_score`, `authority_score`, `maturity`, `status`, `parent_classes[]` |
| `whelk_axioms` | array | `{ axiom_type, subject, object, is_inferred }` — `is_inferred=true` means Whelk-derived |
| `related_notes` | array | `{ iri, preferred_term, relationship_type, direction ("outgoing"\|"incoming"), summary }` |
| `schema_context` | string | `SchemaService.to_llm_context()` output for grounding follow-up queries |

---

## ontology_query

Validate and execute a read-only Cypher query against the knowledge graph. The
service validates the query before running it and returns validation status,
errors, and corrective hints.

**Endpoint**: `POST /ontology-agent/query`

**Input**

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| `cypher` | string | yes | Cypher query (read-only) |

**Output** — `{ "success": true, "validation": CypherValidationResult }`:

```json
{
  "success": true,
  "validation": {
    "valid": true,
    "errors": [],
    "hints": ["Use a label filter to bound the match"]
  }
}
```

When the query executes and returns rows, the row payload follows the
`QueryResult` shape: `{ "columns": [...], "rows": [ { col: value, ... } ], "row_count": n }`.
Mutating Cypher is rejected at validation — changes go through `vault propose` (below).

---

## ontology_traverse

Walk the ontology graph outward from a starting IRI, breadth-first, up to a
bounded depth, optionally filtering by relationship type. The traversal is built
by repeatedly reading notes and following their related-note edges.

**Endpoint**: `POST /ontology-agent/traverse`

**Input**

| Field | Type | Required | Default | Description |
|-------|------|----------|---------|-------------|
| `startIri` | string | yes | — | Starting class IRI |
| `depth` | integer | no | `3` | Maximum traversal depth |
| `relationshipTypes` | string[] | no | — | If set, only follow these relationship types |

**Output** — `{ "success": true, "traversal": TraversalResult }`:

```json
{
  "success": true,
  "traversal": {
    "start_iri": "...#Concept",
    "nodes": [
      { "iri": "...#Concept", "preferred_term": "Concept", "domain": "knowledge", "depth": 0 }
    ],
    "edges": [
      { "source_iri": "...#Concept", "target_iri": "...#Entity", "relationship_type": "subClassOf" }
    ]
  }
}
```

Nodes that cannot be read (do not exist) are skipped silently; the traversal
de-duplicates visited IRIs.

---

## ontology_propose (retired)

`POST /api/ontology-agent/propose` is retired ([ADR-2116](../adr/ADR-2116-ontology-proposals-are-forum-action-requests-not-prs.md)) and answers `410 Gone` to every caller, with no authentication and no rate limit. The HTTP surface is read-only: `discover`, `read`, `query`, `traverse`, `validate`, `check` and `status`.

A change to the corpus is proposed with `vault propose <iri> --level content|schema`. It runs the Whelk and conflict checks as blockers and posts a kind-31402 to the forum. A person decides it with a signed kind-31403, and `vault apply <case>` writes the page ([ADR-2234](../adr/ADR-2234-vault-apply-writes-the-page-only-after-a-confirmed-decision.md): proposed, not yet run against a live forum or corpus).

---

## ontology_validate

Check a batch of candidate axioms for Whelk consistency. Each axiom's subject is
checked against the known class set; the tool aggregates errors and hints across
the batch.

**Endpoint**: `POST /ontology-agent/validate`

**Input** — `{ "axioms": [ { "axiom_type", "subject", "object" }, ... ] }`.

**Output**

```json
{
  "success": true,
  "valid": true,
  "errors": [],
  "hints": [],
  "axiom_count": 3
}
```

`valid` is `true` only when no errors were produced across all submitted axioms.

---

## ontology_status

Service health and capability listing. No input.

**Endpoint**: `GET /ontology-agent/status`

**Output**

```json
{
  "service": "ontology-agent",
  "status": "healthy",
  "capabilities": [
    "ontology_discover",
    "ontology_read",
    "ontology_query",
    "ontology_traverse",
    "ontology_validate"
  ]
}
```

The `capabilities` list names the callable tools (this example is shortened); `status`
itself is the introspection endpoint and is not listed.

---

## Retired: the ontology bridge

A separate MCP server with ten tools of its own once proxied agents to this REST API. It belonged to
Agentbox and was retired with it on 19 December 2026; nothing serves those tools now. What to use
instead:

- **The live graph:** call the native endpoints above. They are plain HTTP, and this repository ships no
  MCP server that wraps them.
- **The authored vault or a published build:** the `ontology-augment` skill and its `stratum-ontology`
  command, published in [Stratum](https://github.com/DreamLab-AI/stratum/blob/main/commands/ontology/README.md), read those
  files directly and do not contact VisionClaw.
- **Changing the ontology:** `vault propose`
  ([ADR-2116](../adr/ADR-2116-ontology-proposals-are-forum-action-requests-not-prs.md)).

---

## MCP TCP `:9500`

VisionClaw polls an external MCP TCP server (`MCP_HOST`, `MCP_TCP_PORT`, default port `9500`) every
2 s for agent-state snapshots (`bots_client.rs`); it is the live, sole source of
those snapshots, and it is off unless `MCP_HOST` is set
([ADR-2088](../adr/ADR-2088-bots-client-status-resolved-values.md)).
The swarm-orchestration methods once carried over this transport (`swarm_init`,
`agent_spawn`, `task_orchestrate`, `swarm_status`, `agent_terminate`) are legacy.
No server ships with this repository, and Stratum does not provide one. The WebSocket
cutover once planned will not be built. There is no `ENABLE_MCP_BRIDGE`
gate. New integrations must use the native ontology tools above and the
REST/WebSocket surfaces — not the TCP transport.

---

## See also

- [Reference index](README.md)
- [REST API reference](rest-api.md) — the underlying `/ontology-agent/*` endpoints
- [Ontology pipeline](../explanation/ontology-pipeline.md) — Whelk, SHACL, and PROV-O concepts
- [Agent control surface](../explanation/agent-control-surface.md) — how agents drive these tools
- [Subsystems](../explanation/subsystems.md#the-agent-runtime-contracts) — what an external agent runtime can connect to
