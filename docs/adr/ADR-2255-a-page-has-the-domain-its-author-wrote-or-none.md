---
id: ADR-2255
title: A page has the domain its author wrote, or one its words point to, or none
date: 2026-12-25
decision_status: accepted
implementation_status: complete
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: ce152e3acbccd0b29b24dc9f899ab8660601fcf0
verified_paths: []
owner: jjohare
review_trigger: Many pages without a domain, or somebody wants the guess gone.
repo: visionclaw
domain: VAULT-corpus-format
evidence_class: source+test
acceptance_boundary: Shows what a sync writes for the pages it reads. Pages already in a store keep their old domain until they are read again.
---

# ADR-2255 — A page has the domain its author wrote, or one its words point to, or none

## Context
A node's domain colours it, hangs it on its domain root and feeds the layout's domain forces. Class
pages had the domain of their frontmatter. For every other page the sync ignored the key `domain`, and
overwrote even the older `source-domain`, with a guess from parts of words in the path and title:
"storage" and "fragment" contain "rag" and counted as AI, "supply chain" as blockchain. A page without
any such part became infrastructure. In the corpus of 25 December that was so for 145 of the 171 public
notes in `working/`. None of them writes a domain yet. The public pages in `knowledge/` are all class
pages, so a graph read from that folder alone does not change.

## Decision
The domain a page's frontmatter names stands, for every kind of page: `domain`, else `source-domain`.
A domain is a plain name of at most 64 letters, digits, spaces, `-`, `_` and `&`; anything else counts as not
written (`written_domain` in `vault-core/src/domains.rs`). A row already stored has only `source_domain`,
so the graph reads that one key by the same rule.
Without one the sync takes the domain that a word of the path or title points to
(`DOMAIN_WORDS` in `github_sync_service.rs`); short signs such as "AI" or "RAG" count only as whole
words. Without such a word the page has no domain: no line to a domain root, the neutral colour, class
0 in the layout.

## Consequences
- Where `working/` is read too, fewer lines run to the Infrastructure root, and its colour means
  something: 137 of the 171 notes have no domain now.
- A page without a domain is held in the layout by its links only, and pushes others away twice as hard
  as one with a domain (`domain_charge.rs`: 1.2 against 0.6).
- A draft for a class nobody has written still says `infrastructure` when no neighbour has a domain: the
  vocabulary asks class pages for one, and a person decides on the draft.
- A sync that skips unchanged files leaves their stored domain as it was. It is corrected when the page
  changes or at the next full sync.
- A name is kept as written: `domain: 42` makes a group "42", and `AI` or `Blockchain` is not taken for the
  root spelled in lower case, so it has no line to one.
- The guess is still a guess. Writing `domain` in the page is the way to be sure.

## Verification
`a_page_has_the_domain_its_author_wrote` in `tests/corpus_local_sync.rs` (a real sync into a real
store; class pages and others), the five lines that left `tests/fixtures/relation_edges.golden` (plain pages
without a domain that had a line to the Infrastructure root), `a_written_domain_is_a_plain_name` and `a_guess_needs_a_word_that_points_to_the_domain`.
