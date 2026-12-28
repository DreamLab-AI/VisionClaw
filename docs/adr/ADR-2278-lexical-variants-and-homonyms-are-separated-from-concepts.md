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

Much of this exists. visionGraph's `scripts/ontology-hygiene/collision_lint.py` folds case, punctuation, plurals
and UK/US spelling in page titles, and its publication refuses unreviewed title collisions. Aliases are compared
exactly, apart from case. It finds nothing now, but the same folding over titles and aliases together gives 33
shared names. Reviewed merges are in `ontology/collision-decisions.yaml` and reviewed homonyms in
`ontology/collision-allowlist.yaml`. VisionClaw does not use these: `vault conflicts` and the server's conflict
gate hold two copies of a simpler rule. Synonyms are recorded by hand with `same-as`; nothing looks for missing
ones. 42,659 link targets match no title or alias: about 5,700 are a page's slug and about 2,300 are variants of
a known name.

## Decision
1. **Concepts and their names are distinct layers.** OWL classes, identified in the corpus by `urn:ngm:class:*`,
   and properties remain the conceptual model; no identifier changes. Preferred, alternate, hidden and retired
   names and scope notes form a separate layer, exported as SKOS `prefLabel`, `altLabel`, `hiddenLabel` and
   `scopeNote`. The vocabulary now maps `gloss`, a definition, to `skos:altLabel` without exporting it; that
   mapping moves to `skos:definition`.
2. **Count first.** The census (ADR-2276, point 1) reports what the existing check finds, names shared once
   aliases are folded too, likely synonyms, and unmatched link targets by cause. Points 3 to 6 are built only if
   that shows a real cost.
3. **One table and one rule.** An offline pass in the one corpus parser (ADR-2113) builds the table of names of
   a generation from `title`, `aliases`, scope notes and both reviewed files. No other register is made. Its
   rule for "same name" starts from the stricter one of `collision_lint.py` and replaces all three copies.
4. **Merging and disambiguation are decided by people.** Two names of one concept resolve to one canonical IRI, and
   the retired name stays as a hidden label, so older links keep resolving. Two concepts with one name keep their
   IRIs and need scope notes; nothing automatic merges them. Page changes go through `vault propose` and a signed
   decision (ADR-2116). `vault propose` changes pages only, so a change to either reviewed file is reviewed as a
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
- The vocabulary needs a scope-note field, and visionGraph's check must read the shared rule.

## Verification
Nothing is built. The 42,659 is what `collision_lint.py` reported at visionGraph `2ca362545` on 28 December
2026; the 33, 5,700 and 2,300 come from a one-off script that uses its folding, over all pages. The rules were
read in `crates/vault/src/conflicts.rs` and `src/services/ontology_conflict_gate.rs`; identifiers and fields in
`docs/IDENTIFIER-taxonomy.md` and `docs/VAULT-corpus-format.md`.
