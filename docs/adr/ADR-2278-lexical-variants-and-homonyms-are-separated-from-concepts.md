---
id: ADR-2278
title: Lexical variants and homonyms are separated from concepts before analysis
date: 2026-12-28
decision_status: proposed
implementation_status: none
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit:
verified_paths: []
relates: [ADR-2112, ADR-2113, ADR-2116, ADR-2128, ADR-2204, ADR-2275, ADR-2276, ADR-2277]
owner: jjohare
review_trigger: "The census of ADR-2276 reports how many names collide, or a new vault vocabulary version adds SKOS label fields."
repo: visionclaw
domain: BASELINE-architecture
evidence_class:
acceptance_boundary:
---

# ADR-2278 — Lexical variants and homonyms are separated from concepts before analysis

## Context
Names in the corpus vary by plural, hyphen, case and older namespace spelling, and one name can mean two things.
If a name is taken for the concept, near-duplicates split evidence over two nodes, and discovery methods
(ADR-2275, ADR-2276) spend reviewers' time on synonyms and homonyms.

Parts exist, in several places. `vault conflicts` and the server's conflict gate each have their own rule for
"same name". visionGraph keeps reviewed decisions in `ontology/collision-decisions.yaml`, from which its collision
register is generated and which its own script applies to the pages. After earlier merges the rest may be small:
ignoring case, spaces and punctuation, 9 names belong to more than one of 9,900 public pages. Plurals and true
synonyms are not in that count.

## Decision
1. **Concepts and surface forms are distinct layers.** OWL classes and properties (`urn:visionclaw:concept:*`)
   remain the conceptual model. Preferred labels, alternate labels (synonyms), hidden or retired spellings and
   disambiguating scope notes form a separate lexical layer (mapped to SKOS `prefLabel`, `altLabel`,
   `hiddenLabel` and `scopeNote` on RDF export) rather than creating duplicate classes or relying on ad-hoc
   string matching.
2. **Count first.** The census (ADR-2276, point 1) reports unresolved aliases, groups that differ by plural, hyphen
   or case, and names shared by several concepts. Points 3 to 6 are built only if that shows a real cost.
3. **One table and one rule.** An offline pass in the one corpus parser (ADR-2113) builds the lexical table of a
   generation from `title`, `aliases`, scope notes and the reviewed decisions in
   `ontology/collision-decisions.yaml`. No second register is made. Its rule for "same name" replaces those of
   `vault conflicts` and the server's gate.
4. **Merging and disambiguation are decided by people.** Two names of one concept resolve to one canonical IRI, and
   the retired name stays as a hidden label, so older links keep resolving. Two concepts with one name keep their
   IRIs and need scope notes; nothing automatic merges them. Page changes go through `vault propose` and a signed
   decision (ADR-2116). `vault propose` changes pages only, so a change to the decisions file is reviewed as a
   change to the visionGraph repository until a signed route for it exists.
5. **Before discovery.** Runs (ADR-2275) match names through the generation's table before they score. Likely
   duplicates go on a clean-up list beside the findings of `vault conflicts`, not to reviewers of missing links or
   conflicting evidence.
6. **Matching text writes nothing.** It may give passages or annotations outside the graph (ADR-2275), and never
   triples in the ontology or knowledge graphs.

## Consequences
- Discovery evaluations (ADR-2276) and human reviewers (ADR-2275, ADR-2277) spend effort on conceptual gaps
  rather than lexical duplicates and spelling drift.
- Exported RDF gains standard SKOS lexical labels beside OWL axioms, improving interoperability without
  changing Whelk's OWL 2 EL reasoning closure or `oo-cert/1` derivation certificates (ADR-2147).
- If the census shows that names cost little, this record is narrowed or rejected before anything is built.
- The vocabulary needs a scope-note field, and visionGraph's script must read the shared rule.

## Verification
Nothing is built. The count is from visionGraph `2ca362545`, public pages, by a one-off script. Grounded in
existing stored-node-id collision behaviour (`docs/IDENTIFIER-taxonomy.md`), single-parser ownership (ADR-2113),
the vault frontmatter contract (`docs/VAULT-corpus-format.md`) and the co-analysis gating rules (ADR-2275,
ADR-2276).
