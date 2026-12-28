---
id: ADR-2276
title: A discovery method must beat the simplest method that could have found the same thing
date: 2026-12-28
decision_status: proposed
implementation_status: none
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit:
verified_paths: []
relates: [ADR-2147, ADR-2113, ADR-2174, ADR-2204, ADR-2206, ADR-2275, ADR-2277, ADR-2278]
owner: jjohare
review_trigger: "The census is published, the first scored run ends, or the corpus gains links from a new bulk import."
repo: visionclaw
domain: BASELINE-architecture
evidence_class:
acceptance_boundary:
---

# ADR-2276 — A discovery method must beat the simplest method that could have found the same thing

## Context
Our own tests warn against trusting a plausible method. A layout that learned typed links did no better than an
untyped one, and 78% of its gain over a uniform layout remained when links were shuffled with each page's number
of links kept (`crates/relational-field/PREREGISTRATION.md`). A small pilot predicted later links with an AUC of
about 0.6, where 0.5 is chance (`PREREGISTRATION-D3-PILOT.md`).

The corpus carries traces of how it was made. Eleven tool names are stamped on all but 42 of 9,900 public pages.
37% of linked pairs share a stamp, against 30% when links are shuffled and 35% when the two domains are kept as
well, so most of the excess comes from domains. A stamp does not say who wrote each link. For 37% of `bridges-to`
links a page body repeats the link. With links taken out of the text, one page still names the other in 29%,
against 3% for similar unlinked pairs. "Finding" such a link again may only repeat the text.

## Decision
1. **Census first.** Each corpus snapshot gets one reproducible report: size, links, components, communities,
   relations, sources, domains, stamped tools, unresolved links, lexical variant and homonym collision groups
   (ADR-2278), asserted against inferred. It claims no discovery.
2. **Each kind of candidate (ADR-2275) is tested on its own terms.** Its simple method, comparison and measure
   are named before its run, and a kind without them is not run. For a missing link the simple methods are: number
   of links, shared neighbours, one page naming the other, keyword search and text similarity.
3. **Passing.** At the same fixed number of candidates reviewed `K`, the lower end of the 95% interval for the
   paired gain in valid candidates (method minus best simple method on the same draw) must exceed the smallest
   useful gain. Intervals use a paired page-cluster bootstrap (resampling pages, not pairs, with induced-pair
   weights defined without self-pairs), widened by Bonferroni's correction for the methods registered within the
   kind. That interval decides. One corrected for all kinds together is reported beside it, and a method that
   passes only the first is called provisional. If the simple method does as well, it is used.
4. **Chance is measured** where links are the evidence. Inverse and repeated links are merged into one record per
   pair, and pairs are shuffled with their relations, keeping each page's number of neighbours. Further shuffles
   keep the pair of domains, or of stamped tools. The report shows what each shuffle kept. An effect that vanishes
   when tools are kept is reported as a trace of how the corpus was made.
5. **No claim of significance for a single pair.** There are 49 million. The share of false finds in a list comes
   from blind review of a random sample of it, with its interval, never from the shuffles.
6. **Hidden links do not leak.** A pair is hidden whole, with its inverses and equivalents, and its link and
   wording leave both page bodies. The same is done for every pair scored, linked or not, so the method of one
   page naming the other is judged in the blind review, not here. To check the removal itself, the same removal
   is made at random places in other pages, and a simple classifier must not tell, from the text around the
   gaps, which were real. Linked pages may still be told apart by their subject, which is no leak. A pair still
   derivable from what remains is left out. Results are also given with whole stamped tools held out. This tests
   recovery, not discovery: whether failing internal recovery stops a method before blind review (or only flags
   closed-corpus behaviour for cross-domain kinds such as (e)) is committed before the run.
7. **Similarity is compared part by part**: ancestors, typed neighbours, sources, domains, text, position in the
   graph. A combined score must beat the best single part.
8. **Novelty is a level, not a score**: D0 stated in the material; D1 reworded; D2 follows by logic; D3
   confirmed by a source outside the corpus; D4 supported but unconfirmed; D5 new and independently confirmed. A
   missing link, missing step or chain is valid at D3 or D5. D5 takes longer than a review, so in practice D3
   counts: known elsewhere, missing here. D2 and D4 are reported apart. Conflicting evidence is valid if blind
   reviewers agree that the passages really conflict; an unexpected link, if they agree that it is both correct
   and unexpected. These two are reported as findings about the corpus, not as discoveries. Blind review uses at
   least two independent reviewers per sampled item, with an agreement threshold committed beforehand and a
   tie-break rule (third blind reviewer or conservative invalid scoring); no method passes if agreement falls
   below the threshold. If few candidates are valid, kappa can be low though reviewers agree, so the measure is
   one that allows for this (such as Gwet's AC1), with raw agreement beside it. A language model may search for
   earlier work using one standardised retrieval packet regardless of generating method, but does not set the
   level; corpus snapshot date and external search date are recorded with every D3 judgement.
9. **Rules before results.** Question, measure, smallest useful gain, sample, agreement threshold and stopping
   rule are committed before scoring. Each question has one scored run per snapshot. Failures are published in
   the same place.

## Consequences
- The order is census, shuffles, hidden links with planted false ones, then blind review. Each can stop the work.
- `relational-field` has a pair-level split, label shuffling and AUC, which move to a shared crate. Its link
  shuffle splits pairs that hold several links, so it cannot serve point 4 and a new one is needed.
- Reviewers' time is the scarce resource: two are needed, and a third where ties go to a person. They do not
  know the method, and some candidates are known to be false.
- Famous rediscoveries (fish oil and Raynaud's) prove nothing: language models have read about them.
- Page dates mostly record a migration, so tests over time need git history or outside literature.

## Verification
Nothing is built. Corpus figures are from visionGraph `2ca362545`, public pages, by one-off scripts that leave
some link names unresolved; the census replaces them. An independent review reproduced them. Sources: link counts alone
predict links ([Zietz et al. 2024](https://pmc.ncbi.nlm.nih.gov/articles/PMC10848215/)); the choice of shuffle
matters ([Fosdick et al.](https://arxiv.org/abs/1608.00607)); inverse links inflate tests
([Akrami et al. 2020](https://doi.org/10.1145/3318464.3380599)); tests against literature after a cut-off date
([Yetisgen-Yildiz and Pratt 2009](https://doi.org/10.1016/j.jbi.2008.12.001)); language models are unstable
judges of novelty ([2026 preprint](https://arxiv.org/abs/2610.02022)).
