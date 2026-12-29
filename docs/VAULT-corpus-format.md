---
title: VAULT — authored corpus format (Obsidian vault)
version: 5.1.1
status: living
verified_commit: 6cca64519e23585ebe2c99adb4080f5ce9f19a9b
verification_scope: ADR-2168 shared filesystem checks in V1; V10 (vocabulary 3 readers, ADR-2221) is verified by the vault-core and visionclaw-domain tests named there; other sections retain their existing evidence
owner: jjohare
domain: VAULT-corpus-format
ledger: [ADR-2112, ADR-2113, ADR-2114, ADR-2115, ADR-2116, ADR-2117, ADR-2118, ADR-2124, ADR-2125, ADR-2128, ADR-2168, ADR-2221]
agentbox_ledger: [ADR-2107, ADR-2108, ADR-2109, ADR-2129]  # history: records of the private ledger of Agentbox, retired 2026-12-19
proposed: [ADR-2126, ADR-2127]
---

# VAULT — authored corpus format

This is the governing document for the **authored knowledge corpus**: the markdown
files that VisionClaw ingests into the knowledge graph, that `vault build` turns
into the Loom bundle and narrativegoldmine.com, that the governance loop writes
back to, and that agent skills read and extend.

**v2.0.0 is a format break, not an amendment.** The ontology no longer lives in
two `json-ld` fences per page; it lives in typed Obsidian Properties. There is no
legacy tolerance: `vault validate` **rejects** a fence, a `key:: value` line, an
`{{embed}}`, a `((block-ref))`, an `a___b.md` filename or a Logseq journal. Git is
the rollback. See ADR-2112 (supersedes ADR-2040).

Related governing documents: [`DATA-authority-erasure.md`](DATA-authority-erasure.md)
(ownership of the "Authored content" class),
[`BASELINE-architecture.md`](BASELINE-architecture.md) (the corpus → Oxigraph →
client pipeline), [`IDENTIFIER-taxonomy.md`](IDENTIFIER-taxonomy.md) (IRIs and node
ids), and in the corpus itself `visionGraph/ontology/vocabulary.yaml` (the
normative vocabulary) and `visionGraph/vault.toml` (the manifest).

## Purpose

1. Define the **one** on-disk format the system reads and writes: an
   [Obsidian](https://obsidian.md) vault of plain markdown whose metadata is
   entirely YAML frontmatter.
2. Define the **two vault roles** — `knowledge/` as a governed
   [OKF v0.2](https://openknowledgeformat.org) bundle, `working/` as the curator's
   OKF-conformant space — and the type set each admits.
3. Point every rule at the **versioned vocabulary** (`ontology/vocabulary.yaml`)
   rather than restating it here, so the format and the ontology cannot drift.
4. Give every consumer (VisionClaw backend and client, Loom, agent skills,
   Quartz) a single path authority and a single parser.
5. State what the format **forbids**, so the check is mechanical.

## Current state

### Corpus census (2026-09-22, `/home/devuser/workspace/visionGraph`)

Measured by a pipeline-independent parse; full evidence in
[`visionGraph/docs/fence-census-2026-09-22.md`](https://github.com/DreamLab-AI/visionGraph/blob/main/docs/fence-census-2026-09-22.md).

| Statistic | knowledge/ | working/ |
|---|---|---|
| Markdown files | 8,671 (28 under `.deleted/`, since removed) | 574 |
| Pages with `public: true` in frontmatter | 8,608 | 193 |
| Pages with a `json-ld` fence | 8,454 | 0 |
| `@type: Class` fences | 8,446 | 0 |
| `@type: Page` fences | 8,454 | 0 |
| `vc:LinkResolutionsAnnotation` fences (undocumented until now; derived data) | 3,712 | 0 |
| Distinct relation predicates inside `relations` | 57 | — |
| Relation edges in the fences | 104,731 | — |
| Relation edges present **only** in `key::` lines | 36,632 (18,006 resolvable) | — |
| `key:: value` lines | 100,675 over 643 keys | 7,531 over 17 keys |
| `{{embed}}` occurrences | 35 across 14 files | 41 across 23 files |
| `a___b.md` namespace files | 0 | 0 |
| Logseq journals | 0 | 0 |
| Classes whose `definition` exists **only** in the fence | 5,053 of 8,446 | — |

Three facts from that census drive the design of v2 and are worth stating here
because they contradict v1.4.2:

- **The body `key::` lines are not decoration.** v1.4.2 §V3 classified them as
  "content, not metadata". They carry 18,006 relation edges that resolve to real
  pages and appear nowhere in the fences. Migration takes the **union**.
- **The `definition` is the content.** For 5,053 classes the fence is the only
  place the prose exists. It becomes the page's leading body paragraph, not a
  frontmatter key.
- **The build of that date silently lost data** (the first is fixed since
  2026-12-27, `6791e1e6e`). 955 classes declare
  `maturity: mature`, which the Turtle emitter coerces to `draft`; 744 classes
  carry a `qualityScore` the parser never reads and publish `quality 0.0`; and 75
  relation edges across 34 predicates are dropped because `rel_map` has twelve
  entries. v2 fixes the first two and makes the third visible.

### Readers and writers (post-ADR-2113)

**One parser, one vocabulary, one reasoner.** `vault-core` (VisionClaw
`crates/vault`) holds the frontmatter parser, the vocabulary model, the OKF types
and the promotion state machine. VisionClaw's ingest, the `vault` CLI and CI all
call it; nothing else parses the corpus.

| Component | Role | Contract |
|---|---|---|
| `vault-core::parse` | the one parser: frontmatter → `Page { type, title, resource, public, status, generated, verified, sources, relations, scalars }`. Visibility, stamps, the principal roster and recall are read by `vault_core::{visibility, okf, roster, lifecycle}`, which `visionclaw-domain` calls too, so the two parsers share one reading of the headers (V10) | ADR-2113, ADR-2221 |
| `vault validate` | OKF conformance + `vocabulary.yaml` + `types.json` agreement + link integrity + public gate | C2 |
| `ontomark find / retrieve / tree` | graph over frontmatter wikilinks, per-edge-type expansion depth, `max_documents` cap (ported from `vault`, ADR-OM-005) | C2 |
| `ontomark edit --expect docs=N blocks=M` / `create` / `apply` | guarded mutation; refused without a declared blast radius (ported from `vault`, ADR-OM-005) | C2 |
| `vault propose` | `PatchProposal` (C4) + Whelk and conflict blockers + the RDFS consequence delta (`consequences`, ADR-2147) + forum 31402 (single-page only: grouped proposals are assessed locally but event construction refuses them until the consumer applies a group atomically); a proposal carries no expiry (`stale_after` absent, owner decision 2026-12-28; `ontomark apply` needs 0.17.3 or later for it, ADR-2233); `--certificate-dir` writes the base and proposed derivation certificates for `oo-cert` | C4, C5 |
| `vault certify` | the `oo-cert/1` derivation certificate of the published graph, with the Whelk-parity check (ADR-2147) | C3 |
| `vault apply <case>` | writes a forum-decided page with a `verified` stamp citing the decision and the proposal; needs `--features apply`; ADR-2234, proposed, inactive | C2 |
| `vault verify` | checks stamped pages; offline it can only say consistent or invalid, with forum or saved events it checks the cited decision | C2 |
| VisionClaw corpus sync | runs the same offline check (`vault_core::apply::approval_state`) and reports it per page; refuses nothing (ADR-2267, proposed) | C2 |
| `vault gate` / `vault conflicts` | the autonomous quality gate and the conflict detector | C2 |
| `vault build` | the bundle (C3), Quartz `static/`, the Loom bundle | C3 |
| `CorpusSource::LocalDirectory` | VisionClaw ingest over the mounted named volume, via `vault-core` | ADR-2114 |
| Loom | consumes the `vault build` bundle; generation `visionGraph@<sha>` | Loom ADR-141 |
| Quartz v4 | renders narrativegoldmine.com from `knowledge/`, ExplicitPublish ⇐ `public` (the working half is staged by ontomark, which reads `visibility`) | PRD Q13 |
| Agent skills in Stratum (`ontology-core`, `ontology-enrich`, `ontology-augment`) | read with `ontomark`, and change pages through its guarded edit and `create`; a graph application is optional. The Agentbox skills `podcast-knowledge-ingest` and `ontology-curator` were retired with it on 19 December 2026 and have no published successor | [Stratum's ontology module](https://github.com/DreamLab-AI/stratum/blob/main/skills/ontology/README.md) |

Deleted by this change: `pipeline/*.py`, `publishing-tools/`,
`crates/vault-migrate`, `ontology-bridge.js` and `ontology-propose.js` (MCP
servers of the former Agentbox), `loom-mcp-stdio`, the ADR-2041 `serde(alias = "logseq")`.

## The vault contract

### V1 — Layout

```
visionGraph/
├── vault.toml                  # roles, vocabulary version, build targets, policy, publish
├── ontology/vocabulary.yaml    # the normative vocabulary; versioned; Schema-tier
├── knowledge/                  # the governed OKF bundle; pages sit at the root
│   ├── .obsidian/              # committed: core plugins, types.json
│   ├── <Title>.md, <Ns>/**.md  # frontmatter-only pages
│   ├── templates/              # Templater sources — furniture, never a page
│   ├── bases/                  # Obsidian Bases views — furniture
│   ├── assets/                 # binaries (see V9) — furniture
│   └── index.md                # OKF §8 index, generated by `vault build`, committed
├── working/                    # the curator's space; pages sit at the root
│   ├── .obsidian/              # committed: core plugins + Templater templates + Canvas
│   ├── <Title>.md, field-notes/**.md, namespace1/**.md
│   ├── journals/               # daily notes — its own tree, never graph pages
│   ├── templates/, bases/, assets/
├── quartz/                     # Quartz v4 config; content dir → ../knowledge
└── .github/workflows/publish.yml
```

The vaults are **flat** (owner decision 2026-10-16): the Logseq-era `pages/`
folder is gone and pages sit at each vault root. The folders beside them —
`templates/`, `bases/`, `assets/`, `journals/` and every dot-folder — are
Obsidian furniture: `vault-core` reports a markdown file under one of them as a
skip (`vault_core::page::FURNITURE_DIRS`) and the ingest never lists it
(`visionclaw_domain::vault::VAULT_FURNITURE_DIRS`). A namespace one level down
may reuse those names. Ingest applies one exclusion rule on every source,
`visionclaw_domain::vault::is_excluded_from_ingest`: furniture at the first
component, any dot-folder, and a `bak/` folder at any depth. `_misc/` is
**ingested** (it is an unpublished namespace, `vault_core::page::UNPUBLISHED_DIRS`,
a publication rule, not an existence rule); its nodes are visible or private by
`public:` like any page. Until 2026-11-06 the local walk skipped `_misc/` and any
furniture-named folder at any depth while the GitHub listings did not (ADR-2114
amendment).

- `vault.toml` is the single path authority. No consumer hard-codes a corpus path.
  The root comes from outside the vault: `VAULT_ROOT` for the VisionClaw server,
  `--repo` or the nearest ancestor with `ontology/vocabulary.yaml` for `vault`.
  **Not yet so in the code:** the server takes its ingest sub-paths from
  `VAULT_BASE_PATHS` (default `knowledge,working`,
  `src/services/corpus_source/local.rs`), not from `vault.toml`, which it reads only
  to find the build (`crates/visionclaw-ontology/src/open_world.rs`).
- **Shared filesystem checks (ADR-2168).** The default `vault/shared-layout`
  and server `shared-corpus-layout` crate features consume published
  `ontomark-compile` with its default features disabled. Configured roots are
  repository-relative, canonical, disjoint and contained by the repository:
  aliases, nested roots, parent traversal and escaping root symlinks are refused.
  A missing optional ingest half is still skipped. The local walk skips child
  symlinks, including cycles; explicit prefixes and fetched files must resolve
  inside configured roots. These are configuration checks, not a race-safe
  filesystem sandbox. Feature-off builds retain the compatibility path.
  `vault` shares canonical ancestor discovery while retaining `vault-core`'s
  vocabulary parser. This does not replace the producer or claim its parity gates.
- **Page identity** is the path relative to the configured base path
  (`GITHUB_BASE_PATH` / `VAULT_BASE_PATHS`, default `knowledge,working`)
  without `.md` (`knowledge/Knowledge Graph.md` ⇒ id `Knowledge Graph`;
  `working/field-notes/x.md` ⇒ `field-notes/x`), with `/` as the
  namespace separator (contract C2). The same relative path in `knowledge/` and
  `working/` is deliberately **one node** — the knowledge↔working twin join, 254
  such pairs. A path under no configured base is not a page.
- There are no `a___b.md` names and no `%2F` encodings. A namespace is a real
  directory.
- A dot-folder (`.deleted/`, `.trash/`) is not a namespace. It is deleted, not
  converted.

### V2 — Frontmatter is the whole of the metadata

Domain roots include the two linked additions in
[ADR-2118](adr/ADR-2118-append-space-earth-domain-identities.md): Space Science
and Systems, and Earth Observation and Geospatial Sensing. Graph domain IDs
0–5 retain their existing meanings; the additions occupy IDs 6 and 7. Domain
membership is independent of subclassing and never implies disjointness.
A page has the `domain` its frontmatter names, a plain name of at most 64 characters without punctuation other than `-`, `_`
and `&` (the older key `source-domain` is read too). Without one the server takes the
domain a word of its path or title points to, else none
([ADR-2255](adr/ADR-2255-a-page-has-the-domain-its-author-wrote-or-none.md)).

Every page begins with a YAML frontmatter block delimited by `---`. Keys are
lower-kebab-case. The reserved Obsidian keys `aliases`, `tags`, `cssclasses` keep
their Obsidian meaning. **There is no metadata anywhere else in the file.**

The key set is not listed here — it is `ontology/vocabulary.yaml`, and
`vault validate` reads that file, not this document. What this document fixes is
the *shape*:

| Group | Keys | Type | Source of truth |
|---|---|---|---|
| Identity | `type`, `title`, `resource` | text | `vocabulary.types`, `vocabulary.identity` |
| Gate | `public` (knowledge pages); `visibility` (working pages) | boolean; `private` \| `shared` \| `public` | `vocabulary.scalars.public`, V10 |
| Classification | `domain`, `maturity`, `quality`, `authority`, `gloss`, `aliases`, `tags`, `legacy-term-id` | per vocabulary | `vocabulary.scalars` |
| Relations | `is-a`, `requires`, `enables`, `uses`, `supports`, `has-part`, `part-of`, `related-to`, `depends-on`, `bridges-to`, `contrasts-with`, `implements`, `standardized-by`, `same-as`, + 35 provisional | list of wikilink strings | `vocabulary.relations` |
| OKF lifecycle | `status`, `stale_after` | text, date | `vocabulary.okf.lifecycle` |
| OKF trust | `generated {by, via, at, rule}`, `verified [{by, via, at}]`; `by` is a `did:nostr:` key (V10) | mapping, list | `vocabulary.okf.trust` |
| OKF provenance | `sources [{id, resource, rel, at, locator}]` (V10) | list | `vocabulary.okf.sources` |

Rules:

1. **Every relation value is a list of wikilink strings**, even a single target:
   `is-a: ["[[Algorithm]]"]`. Wikilinks in property values are quoted.
2. `public` is a real YAML boolean, never `"true"`. A working page says `visibility: public` instead (V10). On a knowledge page `visibility` cannot publish, and any value but `public` withholds.
3. `resource` is minted once from `namespace + slug(title)` and is **immutable
   thereafter**. It is never recomputed: 412 existing IRIs come from a
   case/digit-boundary slugifier (`3D Asset` → `3-d-asset`), they are the subject
   of 104,731 edges and of every published URL, and stability beats tidiness.
   `vault validate` checks presence, uniqueness and immutability.
4. `title` is display only, omitted when it equals the filename stem, and never
   the identity path.
5. `ancestors`, the inferred closure, backlinks and outbound-wikilink lists are
   **build outputs** (`<out>/api/`, `ontology-inferred.ttl`). Storing them in a
   page is a violation.
6. An unknown key in `knowledge/` **fails** `vault validate`. `working/` tolerates
   unknown keys (OKF v0.2 §4.1); the documented episodic extensions are in
   `vocabulary.working_extensions`.
7. A page with no frontmatter is **private and invalid** — fail-closed on the gate,
   and a validation error in `knowledge/`.

### V3 — Body dialect

The body is prose and wikilinks. Nothing in it is metadata.

| Construct | Vault form |
|---|---|
| The concept's definition | the **leading paragraph**, immediately after the frontmatter |
| Wikilinks | `[[Page]]`, `[[Page\|Alias]]`, `[[Ns/Page]]` |
| Page embeds | `![[Page]]` |
| Tasks | `- [ ] text`, `- [x] text` |
| Tags | `#multi-word` |
| Assets | `assets/<file>` — vault-root-relative, never `../assets/` |
| Code fences | any language **except `json-ld`** |

Rejected outright by `vault validate` (ADR-2112; no tolerance window, no flag):

- ` ```json-ld ` fences of any `@type`
- `key:: value` lines, in the leading block or in a bullet
- `{{embed [[Page]]}}` and `{{embed ((uuid))}}`
- `((block-ref))`
- `a___b.md` filenames and `%2F` in a path
- Logseq journals and `YYYY_MM_DD.md` filenames
- `TODO` / `DOING` / `NOW` / `LATER` / `DONE` markers
- `#[[multi word]]` tags
- a `### Relationships` section listing edges (regenerated from frontmatter)

### V4 — Inclusion and publish gates

Two gates, and they are now the same gate:

1. **Ingest.** A page is a KG node if its frontmatter says it is published
   (under V10) or carries a valid `owl-class` marker (`is_kg_included()`,
   ADR-2014 and ADR-2040 D2). The marker admits a page to the graph and never
   publishes it: the node of a page that is not published is hidden from readers
   who may not see it. `type` and `resource` make a page a class in the build;
   `public` decides only whether it is *published*. This describes what runs
   today. ADR-2112 decision 8 asks for the marker to be removed from this gate;
   the amendment of 2026-12-28 that would keep it is proposed, not accepted, and
   the owner has not chosen.
2. **Publish.** A page publishes to narrativegoldmine.com iff `public: true`
   (Quartz ExplicitPublish) or, for a working page,
   `visibility: public` — one reading, V10, chosen by vault. Fail-closed: absent, unknown, unreadable or contradictory means private.

`working/` is never ingested into the governed graph. It is not published as a
folder: a working page publishes only under the rule in item 2
(`visibility: public`, no field saying otherwise, and never under
`working/misc/`, `crates/vault-core/src/visibility.rs`). It is read by
`vault propose` to build proposals and by the curator in Obsidian.

**The publish gate decides visibility, not safety.** `public: true` answers
"should this be published?" and never "is this safe to publish?". Those are
different questions, and answering the first correctly is precisely what
publishes a secret. A 2026-09-22 sweep found 14 live API credentials across 5
files in `working/` — two OpenAI keys and a bearer token among them — one on a
page marked `public: true` and on the publication list; they surfaced only
because a `knowledge/` copy of a journal had been redacted and its `working/`
twin had not. `vault validate` has no credential check and would have passed
that page. Until it has one (`CREDENTIAL_RESIDUE`, error severity, **both**
vaults — the leak reached `public: true` from the ungated side), the gate is
not a safety control and must not be relied on as one.

### V5 — Writers emit frontmatter only

`ontomark edit`, `vault build` and VisionClaw's elevation path all emit
frontmatter pages. `vault build` renders them with `vault-core`'s emitter and the
elevation path with `visionclaw_domain::vault::render_page`; both leave the quoting
of `"[[Page]]"` and `mv:Foo` to the YAML serialiser. No writer emits a fence or a
`key::` line. A writer that must touch a page it did not create still goes through
`ontomark edit --expect` (ported from `vault edit`, ADR-OM-005), which refuses a
mutation without a declared blast radius and names the missing guards.

### V6 — Obsidian-only authoring (ADR-2117)

The one-shot converter, JSON-LD fence reader and migration vocabulary model
are retired. `vault migrate` is not a supported command. New source material
must be converted to canonical Obsidian Markdown and governed YAML frontmatter
before it is submitted through `vault propose` (landed with `ontomark create`).

`vault validate` continues rejecting obsolete syntax outside code examples.
`vault repair bodies` and `vault repair fences` remain current repair tools;
format repair does not establish semantic correctness or grant publication.

### V7 — Vocabulary is versioned and Schema-tier

`ontology/vocabulary.yaml` carries `version`. `vault.toml` pins it. `vault build`
stamps it into `.generation.json`. Changing the file — adding a relation, changing
an `owl:` value, flipping `emitted`, widening an enum — is a **Schema-level**
change: tier High by floor, human-signed forum 31403, Whelk-clean (PRD Q6/Q7).

The `owl:` value of every relation with `emitted: true` is byte-identical to the
property the retired Python emitter wrote. **Only the authoring syntax changed.** A
change to an `owl:` value is an ontology break.

`inverse:` in the vocabulary is an authoring and build hint, not an emitted
`owl:inverseOf`: inverse object properties are outside the OWL 2 EL profile Whelk
reasons over, so `vault build` materialises the reverse edge in the graph, page API
and scaffold index and emits no inverse axiom. The corpus uses exactly one inverse
pair in both directions (`has-part` / `part-of`).

### V8 — Obsidian tooling and the two type sets

Core plugins only: Bases, `types.json`, Templater, Canvas, obsidian-git. Both
`.obsidian/` directories are committed and validated by `vault build`; a `types.json`
that disagrees with `vocabulary.yaml` is a validation failure.

| | `knowledge/` | `working/` |
|---|---|---|
| Types | `Class`, `Property`, `Individual` | `Note`, `Episode`, `Transcript`, `Draft Concept`, `Journal`, `Canvas`, `Brief`, `Proposal`, `Belief`, `Procedure` (V10) |
| Unknown keys | fail | allow |
| Required | `type`, `title`, `resource`, `public`, `status`, `generated` | `type`, `title` |
| Reasoned | yes (Whelk EL++) | no |
| Published | `public: true` → Quartz | never |
| Documented extensions | — | `source`, `topic`, `episodes`, `assertions`, `promotion-status` |

`Draft Concept` + `status: draft` is what `vault propose` generates a proposal
from. Bases views over the same frontmatter give the curator the review queue,
the stale list and the by-domain browse with no plugin beyond core.

### V9 — Assets: one store, one symlink

`knowledge/assets` is a **symlink** into `working/assets`. It stays. A page
elevated from the working vault keeps its image and PDF links without a copy, and
the alternative — an independent copy per vault, as the v1 converter did — produced
two divergent multi-hundred-megabyte trees. `vault validate` follows the symlink
for link integrity, `vault build` resolves it, Quartz copies through it, and asset
links are always vault-root-relative `assets/<file>`.

### V10 — Vocabulary 3 headers

The corpus is written in vocabulary 3 (visionGraph ADR-VG-010 to ADR-VG-013).
VisionClaw reads version 3 or later and nothing older (ADR-2221, amendment of
2026-12-22): a vocabulary file of version 1 or 2 is refused when it is loaded,
which stops the `vault` command, the build and the corpus sync, and the message
names the migration, `ontomark migrate m0002-vocabulary-v3`.

| Fact | Header | One reading |
|---|---|---|
| Public | working pages: `visibility: public` (`private`, `shared`, default `shared`); knowledge pages: `public: true` | `vault_core::visibility::read(map, Rules)` |
| Who answers for a stamp | `by: did:nostr:<64 lowercase hex>`; the instrument that did the work is `via: agent:…` or `process:…` | `vault_core::okf::{Actor, Stamp}` |
| Who is human | the roster: a `did:nostr:` principal of `kind: human`, canonical or listed under `also` | `vault_core::roster::Roster::is_human` |
| Sources | `{id, resource?, rel, at, locator}`, `locator` carrying `fp:` or `sha256-v1:` pins | `vault_core::okf::Source` |
| Working types | `Note`, `Episode`, `Transcript`, `Draft Concept`, `Journal`, `Canvas`, `Brief`, `Proposal`, `Belief`, `Procedure` | `vault_core::lifecycle` |
| `status` | memory kinds (`Episode`, `Belief`, `Procedure`): `draft`, `approved`, `superseded`, `invalidated`, `archived`; every other type `draft`, `stable`, `deprecated`, unless the vocabulary states a set for the type | `lifecycle::status_is_valid` |

Rules:

1. **Which key publishes a page depends on the vault**
   (`vault_core::visibility::Rules`, the same choice as ontomark's
   `is_public_under`). `visibility: public` publishes a working page and
   `public: true` a knowledge page. A source that supplies no vocabulary has no
   such distinction, and `public: true` publishes every page of it. Everywhere
   the other key can only veto: a `public` that is not `true`, or a `visibility`
   that is not `public`, makes the page **not public**, and two keys that
   disagree are reported as `Problem::Conflict`, on which the publication census
   refuses to build. A page in a `misc` or `_misc` folder at any depth is never
   public. The KG gate (`is_kg_included`), `is_publishable`, `Page::is_public`,
   corpus history (through the node's `public` flag), the page API and the census
   all take a `Rules` and call `vault_core::visibility`; there is no context-free
   reading. A writer that re-renders a page writes each key as authored, never
   derives one from the other, and never adds `public` beside `visibility`; a
   conflicting page keeps both keys.
2. **A stamp names a principal by key.** The roster (`ontology/attribution.yaml`:
   `principals` with `kind` and `also`, and the `generators` that act for them)
   resolves a key, and an `also` key, to the canonical DID. The `human:<npub>`
   and `human:<name>` spellings of vocabulary 2 name nobody: the stamp is
   unreadable (rule 4).
3. **Human certification follows the roster kind.** A `verified` entry is human
   if its `by` is a `did:nostr:` principal the roster says is a human. An
   organisation, an unknown key, a generator, an agent and a process are not. The
   promotion state machine (`PromotionState::of`, `promotion::apply`) applies the
   same rule to an approval.
4. **Nothing is dropped silently.** A `generated`, `verified` or `sources` value
   the reader cannot parse stays out of the typed fields and is listed in
   `OkfBlock::problems` (and `PageMeta::stamp_problems`); `vault validate`
   reports it as `INVALID_STAMP` or `INVALID_SOURCE`, both errors. `via`, `rel`, `at`, `locator`, pins and unknown keys survive a read and a
   write.
5. **Current recall is one function.** `lifecycle::is_recallable` returns true
   only for an `approved` `Episode`, `Belief` or `Procedure` whose `valid-from`
   is not after now (absent reads as started, never back-filled) and whose
   `valid-to` is after now. Briefs, proposals and every `draft`, `superseded`,
   `invalidated` or `archived` page are excluded.
6. **Drift from ontomark is a test failure.** `vault-core/tests/ontomark_v3_parity.rs`
   and `visionclaw-domain/tests/ontomark_v3_parity.rs` assert the readers equal
   ontomark's answers over its vocabulary 3 fixture vault, vendored with a hash
   manifest. The differences are named in the tests: pages where VisionClaw fails
   closed, and stamps in the retired `human:` spelling, which ontomark still
   parses so that it can migrate them.

What the readers do **not** yet do: the corpus sync does not honour the authored
clocks of a page (`world-changed` / `corrected` / `withdrawn`); that is the
planned ADR-2022 P2 amendment, scoped in ADR-2221.

## Worked example

`knowledge/Knowledge Graph.md` after migration — the whole file:

```markdown
---
type: Class
title: Knowledge Graph
resource: urn:ngm:class:knowledge-graph
public: true
aliases: [KnowledgeGraph]
domain: spatial-computing
maturity: established
quality: 0.35
is-a: ["[[Content and Assets]]"]
requires: ["[[Ontology]]", "[[Schema Definition]]", "[[Triple Store]]"]
enables: ["[[Reasoning]]", "[[Knowledge Discovery]]", "[[Recommendation System]]"]
part-of: ["[[Semantic Web Infrastructure]]", "[[Knowledge Management System]]"]
status: stable
generated: { by: process:vault-migrate/1.0, at: 2026-09-22T00:00:00Z }
verified: [{ by: 'did:nostr:<64 hex>', at: 2026-09-22T00:00:00Z }]
sources: [{ id: origin, resource: "[[working/Knowledge graph notes]]" }]
---

A knowledge graph is a structured representation of entities and the relations
between them, expressed so that both people and machines can traverse it.

## Applications

Knowledge graphs underpin [[Semantic Search]] and [[Recommendation System]]s …
```

Note what is absent: no fence, no `key::` line, no `### Relationships` section, no
`ancestors`, no `slug`, no `schemaVersion`, no `@context`. The definition is the
leading paragraph. `resource` was copied from the fence's `@id`, not recomputed.

## Invariants (must not silently change)

1. **Frontmatter is the only metadata.** A fence, a `key::` line or a
   `### Relationships` section anywhere in `knowledge/` or `working/` is a
   validation failure, not a tolerance.
2. **One parser.** `vault-core::parse` is the only code that reads the corpus.
   A second parser — in VisionClaw, in a skill, in a script — is a violation.
3. **`resource` is immutable.** Minted once, never recomputed, never reused.
   A changed `resource` is the `RESOURCE_IMMUTABLE` blocker: an amendment that would change an existing page's resource IRI is refused by `vault propose` with it before it can be posted (`6b811f7a1`). `RESOURCE_MUTATED`, the name the corpus vocabulary's `validation.blockers` still uses, is an accepted alias read as `RESOURCE_IMMUTABLE` (`vault_core::promotion::BLOCKER_CODE_ALIASES`, the one place an alias lives); the vocabulary file should be updated by its owner.
4. **Identity is the vault-relative path.** Non-namespace page ids are
   byte-identical to their v1 values; namespace ids derive from `Ns/Title`.
5. **Path authority is `vault.toml`.** No consumer hard-codes a corpus path.
6. **The emitted OWL surface is fixed.** Every `emitted: true` relation keeps the
   `vc:` property the Python emitter wrote. Changing one, or flipping a
   provisional relation to `emitted: true`, is a signed Schema change. The
   provisional keys `defines-as` (`owl:equivalentClass`, EL only, ADR-2124) and
   `disjoint-with` (`owl:disjointWith`, siblings only, ADR-2125) are part of that
   surface, as is the per-generation `owl:versionIRI` header (ADR-2128); a
   property emits `rdfs:domain`/`rdfs:range` only when its vocabulary entry
   declares one.
7. **Fail-closed publish.** `public` absent or false (for a working page
   `visibility` absent, `shared`, `private`, unreadable or
   contradicted by `public`) means the page does not reach narrativegoldmine.com.
   Removing `public` from a working page that says `visibility: public` does not
   unpublish it.
8. **Derived data is never stored in a page.** Inferred closure, backlinks,
   outbound wikilinks, link resolutions and the OKF index are build outputs.
9. **Blockers are never approvable.** Whelk inconsistency, subclass cycles,
   relation contradictions, vocabulary violations and resource collisions block a
   proposal; no signature overrides them. The Whelk blocker is proven armed
   (ADR-2125): a standing probe (`P ⊑ A`, `P ⊑ B`, `A disjoint-with B`) must yield
   `WHELK_INCONSISTENT` on `vault propose` and on the elevation actor, and
   `vault build` fails on any unsatisfiable class.
10. **Agents never push.** `vault` writes working trees; the owner commits and
    publishes.
11. **No credential reaches either vault.** Keys, tokens and bearer strings are
    never committed to `knowledge/` or `working/`. The `public` gate does not
    catch them and is not a safety control; `working/` is not gated at all, and
    a credential there is one elevation away from the open web.
12. **Every inferred subsumption carries a re-checkable warrant** (ADR-2147).
    The RDFS derivation certificate `vault certify` writes reproduces Whelk's
    named-class closure exactly on the published corpus (`whelk_parity: true`
    is the command's exit condition), and the independent Lean checker
    `oo-cert` accepts it. A `vault propose` carries the consequence delta
    between the base and proposed certificates (`consequences`: verdict,
    counts by predicate, examples); it is shown to the signer, never used as a
    blocker. The rule table is RDFS, the format is `oo-cert/1`, and the
    checker is never vendored: its independence from the engine is the point.

## Expectations (EDD)

| ID | Priority | Expectation | Evidence |
|---|---|---|---|
| EXP-V01 | critical, regression | `vault validate` exits 0 on both vaults; zero fences, zero `key::` lines, zero `{{embed}}`, and every `knowledge/` page carries `type`, `resource`, `status`. | `vault validate --vault all --strict` |
| EXP-V02 | critical, regression | A page carrying a fence, a `key::` line, a `{{embed}}`, an `a___b.md` name or a journal filename fails `vault validate` with a named rule. One fixture per rejected construct. | `cargo test -p vault validate_rejects` |
| EXP-V03 | critical, regression | An unknown frontmatter key fails in `knowledge/` and passes in `working/`. | same |
| EXP-V04 | critical | The CLI rejects the retired `migrate` command; the core has no legacy fence reader or migration feature. | CLI regression test and source inspection |
| EXP-V05 | critical | Canonical Obsidian fixtures preserve published relations and identities against frozen reference output. | golden-parity test |
| EXP-V06 | high, regression | Body repair is idempotent and preserves YAML frontmatter. | body-repair tests |
| EXP-V07 | critical | `vault build` preserves scaffold, graph and ontology output against frozen references, with explicit test-documented differences. | golden-parity test (ADR-2113, ADR-2117) |
| EXP-V08 | critical | Loom `/health`, VisionClaw `/api/ontology/classes` and `vault build --stats` report the same class count from one generation. | PRD acceptance 2 |
| EXP-V09 | high | VisionClaw boots with no `PRIVATE_REPO_GITHUB_PAT`, ingests from the mounted volume, and its node/edge counts sit within the explainable delta of the 13,165 / 153,960 baseline. | PRD acceptance 3 |
| EXP-V10 | high | `ontomark edit` (formerly `vault edit`) without `--expect` is refused and names the missing guards; with a wrong `--expect` it is refused and names the actual blast radius. | ontomark's edit-guard tests (ADR-OM-005) |
| EXP-V11 | high | A `vault propose` on a test IRI posts a 31402; a human 31403 Approve writes `verified` + `status: stable` and a ledger entry with the same case id; Reject writes nothing; a Schema-level proposal is tiered High. | PRD acceptance 4 |
| EXP-V12 | medium | Quartz builds narrativegoldmine.com from `knowledge/` locally, `static/api/search-index.json` and `static/data/ontology.ttl` are present, and only `public: true` pages are rendered. | PRD acceptance 6 |
| EXP-V13 | medium | `grep -ri logseq` across loom, VisionClaw, VisionFlow and visionGraph returns only ADR and history references. | PRD acceptance 7 |

## Reasoning and integrity amendments (PRD-029; re-checked 2026-10-19)

Scope and sequencing: [PRD-029](proposals/visiongraph-executable-reasoning.md);
domain model: [DDD-023](proposals/visiongraph-executable-reasoning-domain.md).
ADR-2124, ADR-2125 and ADR-2128 are **accepted and implemented** in `vault` /
`vault-core` and are folded into Invariants 6 and 9 above; each was re-checked against
the code at b4a175412. All three are `activation_status: staged`. At that date the
working visionGraph registers both keys, but no page uses `defines-as` (the real build
runs the `Skip` reasoner mode) and exactly one page uses `disjoint-with`.

- **ADR-2126: integrity is closed-world validation, never OWL.**
  "Must have" rules live in `vault validate`; the emitted OWL stays inside EL, and a
  vocabulary key mapping to `allValuesFrom`, a cardinality or `hasValue` is refused at load.
  (Accepted per its own record; not re-checked in this pass.)
- **ADR-2128 (accepted, partial): the ontology names its generation.** The header carries
  `owl:versionIRI` from `ontology_digest`, a sha256-12 over the emitted graph excluding the
  header (`turtle.rs:615`); `.generation.json` records it beside `content_digest`. Property
  `rdfs:domain`/`rdfs:range` are opt-in per property instead of blanket `owl:Thing`. Open: the
  Loom report and the "newly entailed classes" build report.
- **ADR-2125 (accepted): the Whelk gate is provably armed.** `disjoint-with` is
  emitted as `owl:disjointWith`, sibling-only, on both write paths (never domain roots:
  see the `turtle.rs` note on the 98.8% failure), with `DISJOINT_NOT_SIBLINGS` in `vault
  validate`, standing probe cases on `vault propose` and the elevation actor, and a
  zero-unsatisfiable `vault build` gate.
- **ADR-2124 (accepted): curated EL defined classes.** An opt-in `defines-as` key
  emitted as `owl:equivalentClass`; `whelk::reason` uses the `Relevant` restriction mode
  when a definition exists and `Skip` otherwise, refuses a definition over a transitive
  property (`DEFINITION_OVER_TRANSITIVE`, backed by the `WHELK_RELEVANT_CAP` of 2,000).
- **ADR-2127: answers distinguish silence from "no"** (its counterpart ADR-2129 was in
  the ledger of the retired Agentbox).
  Agent-facing answers carry `basis`, a tri-valued truth and the generation; an empty
  result is "not asserted", never "false". (Accepted, partial, per its own record.)

## Change process

This is a living document. Amend it in the same change that alters a reader,
writer, gate rule or the path authority — and note that most such
changes belong in `ontology/vocabulary.yaml` instead, which is where the key set,
the OWL mapping live. This document governs the
*shape*; the vocabulary governs the *content*.

Bump `version`: patch for wording, minor for a new rule or section, **major for a
change to identity, the gate, or what the format rejects**. Refresh
`verified_commit`. A change to the vocabulary is separately a signed Schema-level
decision (V7).

## Version history

| Version | Date | Change |
|---|---|---|
| 5.1.1 | 2026-12-29 | Agentbox was retired on 19 December 2026: its skills, its manifest and its writers are no longer named as readers, writers or the source of the root. V1 says where the root and the ingest paths come from in the code. No format change. |
| 5.1.0 | 2026-12-28 | Owner decision "drop expiries for now": `PatchProposal.stale_after` is optional, left out of new proposals, and kept on those already signed with it. Page `stale_after` (OKF) is unchanged. |
| 5.0.0 | 2026-12-28 | V4 rule 1 describes the graph-inclusion gate that runs today: published, or a valid `owl-class` marker. No code change. It replaces the statement that there is no `owl-class` bypass. Which gate is wanted is not decided: the ADR-2112 amendment is proposed, not accepted. |
| 4.0.1 | 2026-12-24 | The corpus sync added to the readers of the decision stamp (ADR-2267, proposed). No format change. |
| 4.0.0 | 2026-12-21 | ADR-2221 amendment: VisionClaw refuses a vocabulary older than version 3, and reads the `human:` stamp spelling as unreadable, now that the corpus holds neither. V10 describes one header form. V2 rule 2 also says, as ADR-2221 has since 2026-12-20, that a `visibility` other than `public` withholds a knowledge page. |
| 3.1.2 | 2026-12-21 | Readers and writers table names vault apply and vault verify (ADR-2234, proposed). No format change. |
| 3.1.1 | 2026-11-25 | V10 rule 1 corrected after the independent review: `visibility` is honoured only for working pages under vocabulary 3 or later; vocabulary 2 and knowledge pages read `public: true` alone, as ontomark does; a conflict fails closed. |
| 3.1.0 | 2026-11-25 | ADR-2221: V10 records vocabulary 3 (decided, being rolled out) and how VisionClaw reads both header forms: one visibility reading, `did:nostr:` stamps with `via`, the roster and human certification by kind, typed sources, the new working kinds and per-type statuses, one recall rule, and the ontomark parity fixture. The corpus is still written in vocabulary 2; no rule of vocabulary 2 was loosened. |
| 3.0.0 | 2026-11-01 | ADR-2168: shared Ontomark filesystem checks reject ambiguous or escaping roots; local child symlinks are skipped. Default crate features enable the checks; runtime deployment is separate. |
| 2.4.0 | 2026-10-20 | ADR-2147: Invariant 12 (derivation certificates and the consequence delta); `vault certify` and `vault propose --certificate-dir` added to the readers/writers table. No rule was loosened. |
| 2.3.0 | 2026-10-19 | ADR-2124, ADR-2125 and ADR-2128 re-verified at b4a175412 and moved from "proposed, not ratified" to accepted: Invariant 6 names the `defines-as` / `disjoint-with` keys and the version IRI; Invariant 9 records the armed-gate probe. No rule was loosened. |
| 2.2.0 | 2026-10-05 | Proposed-amendments section for ADR-2124–2128 and agentbox ADR-2129 (PRD-029 / DDD-023, reasoning and integrity). Not ratified; Invariants unchanged. |
| 2.0.1 | 2026-09-22 | Invariant 11 (no credentials in either vault) and the V4 note that the publish gate is a visibility control, not a safety one, after credentials were found; see the private register detail. |
| 2.0.0 | 2026-09-22 | **Format break.** Frontmatter-only; the two json-ld fences fold into typed Obsidian Properties; `ontology/vocabulary.yaml` becomes the normative key set and `vault.toml` the manifest; two vault roles with distinct type sets and unknown-key policies (PRD Q9); the `owl-class` gate bypass removed; all legacy tolerance removed — `key::`, `{{embed}}`, `((block-ref))`, `a___b.md` and journals are now validation failures; `vault` (Rust) replaces `vault-migrate`, the Python pipeline and the ontology MCP servers. ADR-2112, supersedes ADR-2040. |
| 1.4.2 | 2026-09-05 | ADR-2096 remediation: `LocalFileSyncService` gate delegates to `vault::parse`; the last raw carrier scan removed. |
| 1.4.1 | 2026-09-05 | ADR-2064 and ADR-2070 remediation: real-corpus ontology loader; typed `owl-class` grammar. |
| 1.4.0 | 2026-09-04 | Converter, inclusion and settings closeout qualifications recorded. |
| 1.3.0 | 2026-09-02 | Shortest-path wikilink resolution rule (EXP-V08); namespace folders; identity via `page_name_from_path`. |
| 1.2.0 | 2026-09-02 | Corpus survey; `vault-migrate` converter contract (ADR-2042). |
| 1.1.0 | 2026-08-31 | Settings and wire vocabulary rename `logseq` → `knowledge` (ADR-2041). |
| 1.0.0 | 2026-08-31 | Initial: Obsidian vault frontmatter, inclusion gate, bounded legacy tolerance (ADR-2040). |

## Superseded qualifications

The v1.4.x closeout qualifications for ADR-2040 (inclusion typing, local
fallback), ADR-2041 (settings migration) and ADR-2042 (converter collision,
dry-run boundaries) are **closed by supersession**, not by remediation: the gate
they qualified is replaced (V4), the alias they qualified is deleted (ADR-2114),
and both successive converters are deleted (ADR-2113, ADR-2117). Their evidence is retained in
[`docs/estate-review/authored-vault-transition.md`](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/authored-vault-transition.md)
for rationale and history, never as authority.

### Space and Earth vocabulary publication (2026-10-01)

ADR-2118 appends the two domain identities after the legacy six. `vault-core::domains` is the shared registry for exporter IDs, live navigation roots and GPU class mapping; long canonical slugs and historical short names resolve consistently. Domain grouping remains navigation rather than an invented OWL subclass axiom. The owner authorised publication of 922 draft vocabulary pages with empty article bodies. Public visibility does not assert scientific verification. Site deployment dispatches the exact corpus revision to VisionClaw’s ontology release workflow; validation and build use the same source commit. The local ingest path consumes that frontmatter independently of the Solid pod release pull.


## Proposed shared ontology workspace extension — 2026-10-11

[Shared workspace proposal](adr/ADR-2137-consume-shared-ontology-workspace.md) is proposed, unimplemented and inactive. Share the parser, lossless writer, ontology model, reasoning and export contracts across native and WASM consumers, with explicit corpus policies and Markdown authority. Existing accepted invariants and running behaviour are unchanged. OCR and document ingestion are outside this scope.
