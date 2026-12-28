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
relates: [ADR-2147, ADR-2174, ADR-2176, ADR-2206, ADR-2275, ADR-2277]
owner: jjohare
review_trigger: "The census is published, the first scored run ends, or the corpus gains links from a new generation run."
repo: visionclaw
domain: BASELINE-architecture
evidence_class:
acceptance_boundary:
---

# ADR-2276 — A discovery method must beat the simplest method that could have found the same thing

## Context
Our own tests warn against trusting a plausible method. A learned layout with typed links did no better than an
untyped one, and 78% of its gain over a uniform layout remained when links were shuffled with each page's number
of links kept (`crates/relational-field/PREREGISTRATION.md`). Predicting later links reached an AUC of about 0.6
(`PREREGISTRATION-D3-PILOT.md`).

The corpus was largely written by agents. Eleven named generators ("runs" below) account for all but 42 of the
9,900 public pages. Pages of one
run are linked more than chance: 37% of linked pairs, against 30% when links are shuffled. Runs and domains
overlap, so this does not yet separate the two. For 52% of `bridges-to` links, one page names the other in its
text; for random pairs across domains, 0.4%. Hiding such links and "finding" them again may only repeat the text.

## Decision
1. **Census first.** Each generation gets one reproducible report: size, degrees, components, communities,
   relations, sources, domains, generation runs, asserted against inferred links. It is descriptive and claims no
   discovery.
2. **Simple methods set the bar**: number of links alone, shared neighbours, one page naming the other, keyword
   search and text similarity. A method is kept only if it finds more valid candidates than the best of these
   for the same number of candidates reviewed. If a simple method wins, that one is used.
3. **Chance is measured, not assumed.** The main comparison shuffles links within each relation and keeps every
   page's links in and out. Further shuffles also keep the pair of domains, or the pair of generation runs. The
   main one is named before the run. A result that disappears when runs are kept is reported as an effect of how
   the corpus was written.
4. **No significance claim for a single pair.** There are 49 million pairs, and 1,000 shuffles cannot give a
   p-value below 0.001. Methods are tested as a whole, with Holm's correction over the methods compared. A list
   carries an estimated share of false finds.
5. **Hidden-link tests do not leak.** A pair is hidden whole, with inverses, equivalents and anything derivable
   from it. Results are given separately for whole generation runs held out, and for pairs where one page names
   the other. Hidden links test recovery, not discovery.
6. **Footprints are compared part by part**: ancestors, typed neighbours, sources, domains, text, position in the
   graph. A combined score is allowed only after a part has passed point 2 alone, and must beat the best part.
7. **Novelty is a level, not a score**: D0 stated in the material; D1 reworded; D2 follows by logic; D3 confirmed
   by a source outside the corpus; D4 supported but unconfirmed; D5 new and independently confirmed. Only D3 and
   D5 count as finds. D2 and D4 are reported apart. A language model may search for earlier work but does not set
   the level. Agreement between pages of the corpus confirms nothing.
8. **Rules before results.** Question, main measure, smallest useful gain, sample and stopping rule are committed
   before scoring. There is one scored run, and failures are published in the same place.

## Consequences
- The order is census, shuffles, hidden links with planted false links, then a blind review of candidates.
  Each step can stop the work.
- `relational-field` already has the pair-level split, a shuffle that keeps link counts, label shuffling and AUC.
  They are moved to a shared crate, not copied. Shuffles that keep domains or runs are new.
- Reviewers' time is the scarce resource, so every comparison is per candidate reviewed. Reviewers do not know
  which method produced a candidate, and some are known to be false.
- Famous rediscoveries (fish oil and Raynaud's) are not used as proof: language models have read about them.
- The dates on pages mostly record a migration, so tests over time need git history or outside literature.

## Verification
Nothing is built. Corpus figures are from visionGraph `2ca362545`, public pages, by a one-off script; the shuffle
was repeated five times (30.3% to 30.5%). Method sources: link counts alone predict links
([Zietz et al. 2024](https://pmc.ncbi.nlm.nih.gov/articles/PMC10848215/)); the choice of shuffle matters
([Fosdick et al.](https://arxiv.org/abs/1608.00607)); inverse links inflate tests
([Akrami et al. 2020](https://doi.org/10.1145/3318464.3380599)); testing against later literature
([Yetisgen-Yildiz and Pratt 2009](https://doi.org/10.1016/j.jbi.2008.12.001)); language models are unstable
judges of novelty ([2026 preprint](https://arxiv.org/abs/2610.02022)).
