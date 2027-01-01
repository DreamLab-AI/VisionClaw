---
id: ADR-2276
title: A discovery method must beat the simplest method that could have found the same thing
date: 2026-12-28
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 3916f1033ce2dea6084e4fbf229958eaf3720247
verified_paths: [crates/coanalysis/PROTOCOL.md, crates/coanalysis/PROTOCOL-MODEL-SCREEN.md, crates/coanalysis/PROTOCOL-BLIND-REVIEW.md, crates/coanalysis/PROTOCOL-FUSION.md, crates/coanalysis/results/coanalysis-1/report.md]
relates: [ADR-2147, ADR-2113, ADR-2174, ADR-2204, ADR-2206, ADR-2275, ADR-2277, ADR-2278, ADR-2279]
owner: jjohare
review_trigger: "The census is published, the first scored run ends, or the corpus gains links from a new bulk import."
repo: visionclaw
domain: BASELINE-architecture
evidence_class: source
acceptance_boundary: "The published report was read; the run was not repeated. It covers the recovery test of point 6 for the simple methods only, on one snapshot."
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
   passes only the first is provisional: it may be run again on a new snapshot, but does not allow the
   interface of ADR-2279 to be switched on for users. If the simple method does as well, it is used.
4. **Chance is measured** where links are the evidence. Inverse and repeated links are merged into one record per
   pair, and pairs are shuffled with their relations, keeping each page's number of neighbours. Further shuffles
   keep the pair of domains, or of stamped tools. The report shows what each shuffle kept. An effect that vanishes
   when tools are kept is reported as a trace of how the corpus was made.
5. **No claim of significance for a single pair.** There are 49 million. The share of false finds in a list comes
   from blind review of a random sample of it, with its interval, never from the shuffles.
6. **Hidden links do not leak.** A pair is hidden whole, with its inverses and equivalents, and its link and
   wording leave both page bodies. Each linked pair is compared with an unlinked pair that has the same number
   and kind of removals; where a page names the other too seldom, mentions of unrelated pages go instead. Pairs
   with no match are left out and counted. The method of one page naming the other is therefore judged in the
   blind review, not here. Two checks follow. A simple classifier sees only the gaps (number, place and nearby
   words, page names masked) and must not separate linked from unlinked pairs: the upper end of the 95% interval
   of its AUC stays below a limit set beforehand. A search of the remaining text for the other page's title,
   aliases, slug and abbreviations must find none. Each check must first catch leaks of its own kind planted on
   purpose. Linked pages may still be told apart by their subject, which is no leak. A pair still derivable from
   what remains is left out. Results are also given with whole stamped tools held out. This tests recovery, not
   discovery: whether failing internal recovery stops a method before blind review (or only flags closed-corpus
   behaviour for cross-domain kinds such as (e)) is committed before the run.
7. **Similarity is compared part by part**: ancestors, typed neighbours, sources, domains, text, position in the
   graph. A combined score must beat the best single part.
8. **Novelty is a level, not a score**: D0 stated in the material; D1 reworded; D2 follows by logic; D3
   confirmed by a source outside the corpus; D4 supported but unconfirmed; D5 new and independently confirmed. A
   missing link, missing step or chain is valid at D3 or D5. D5 takes longer than a review, so in practice D3
   counts: known elsewhere, missing here. D2 and D4 are reported apart. Conflicting evidence is valid if blind
   reviewers agree that the passages really conflict; an unexpected link, if they agree that it is both correct
   and unexpected. These two are reported as findings about the corpus, not as discoveries. Blind review uses at
   least two independent reviewers per sampled item, with a tie-break rule (third blind reviewer or conservative
   invalid scoring). Agreement is given as Gwet's AC1, as raw agreement, and as agreement on the candidates that
   either reviewer called valid; kappa can be low when few are valid, and AC1 high when reviewers never agree on
   a valid one. AC1 and the last have thresholds set beforehand, and no method passes below them. With too few
   such candidates the result is undecided. A language model may search for earlier work using one standardised
   retrieval packet regardless of generating method, but does not set the level; corpus snapshot date and
   external search date are recorded with every D3 judgement.
9. **Rules before results.** Question, measure, smallest useful gain, sample, agreement thresholds and stopping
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
Corpus figures are from visionGraph `2ca362545`, public pages, by one-off scripts that leave
some link names unresolved; the census (`crates/coanalysis/results/census.md`) replaces them. An independent review reproduced them. Sources: link counts alone
predict links ([Zietz et al. 2024](https://pmc.ncbi.nlm.nih.gov/articles/PMC10848215/)); the choice of shuffle
matters ([Fosdick et al.](https://arxiv.org/abs/1608.00607)); inverse links inflate tests
([Akrami et al. 2020](https://doi.org/10.1145/3318464.3380599)); tests against literature after a cut-off date
([Yetisgen-Yildiz and Pratt 2009](https://doi.org/10.1016/j.jbi.2008.12.001)); agreement when few items are
valid ([Gwet 2008](https://doi.org/10.1348/000711006X126600)); language models are unstable judges of novelty
([2026 preprint](https://arxiv.org/abs/2610.02022)).

**Run `coanalysis-1`, 29 December 2026** (`crates/coanalysis/results/coanalysis-1/report.md`, rules in
`crates/coanalysis/PROTOCOL.md`). The report labels shared neighbours, keyword search and text similarity **recovers**,
with no marks: the lower ends of their gains over the number of links and over chance were above the registered 0.05. One
page naming the other has no recovery result, because hiding a link removes the name. By the stop rule, work may go on to
blind review under its own registration. Nothing has passed point 3: no list was reviewed by people, these are the simple
methods that another one would have to beat, and finding recorded links again is not discovery. The interface of ADR-2279
stays off.

Read again at `c24f0db3d` on 29 December 2026: `PROTOCOL.md` gained a note after the run. A sum in the code that holds back small
counts could overflow; in the build that made the run it held back more than was needed and never less. The report, its
labels and this record's reading of them are unchanged.

Read again at `7ed7f877a` on 29 December 2026: one sentence of the note in `PROTOCOL.md` was too broad, and so was the paragraph above. Where the old and the
new sum differ, the old one held back every part that is not 0, and the total; an overflow did not always change the result, and never was
less held back. The report, its labels and this record's reading of them are unchanged.

**A screen by language models, and a draft for people, 30 December 2026** (both read at `c5824f25d`). The owner decided that an
automatic review runs first, small and directional. It is **registered separately**, as `coanalysis-model-screen-1`
(`crates/coanalysis/PROTOCOL-MODEL-SCREEN.md`): two models of one maker judge the first pairs of SN, KW, TS and NL, matched random
pairs and recorded links. **It is not the review of point 3**, and it counts for neither point 5 nor point 8. No method,
candidate or interface is promoted by it, whatever it shows. No method is free of the models' liking for similar texts, so SN,
KW and TS all carry a mark in place of a label unless they also gain by titles alone. NM is not judged, a departure from point 2. Its kit was
tried on made-up data only; no list of the corpus exists, and no model was asked about it.

Read again at `fce3eccc7` on 30 December 2026: the rules now withhold every label if both models together accept more than 0.25 of the
random pairs, in place of a limit for each model. They ask about each repeated pair three times, with the swapped order alone as a gate,
leave out no pairs beyond those of the recovery test, refuse a seed that a merge brings back, and give the figures of the trials on made-up
pages. What a label means, the stop rule and every point of this record are unchanged. Still no list of the corpus exists, and no model was
asked about it.

The rules for a review by people (`crates/coanalysis/PROTOCOL-BLIND-REVIEW.md`) are a **draft and not registered**: nothing may
be prepared under them. A review of their first text found faults that are now mended in the text; the kit for them must be built anew. They need the
owner's decisions, and an amendment of point 3, which names a page bootstrap: on lists of 150 pairs that interval is about
three times too wide in variance. **This record is not amended here.** PROTOCOL.md and the report of `coanalysis-1` are unchanged.

Read again at `a3291d675` on 30 December 2026: the rules of the screen by language models gained the digest of the pairs seen before, as
their last commit, and were pushed once; six hours later the screen was frozen (`crates/coanalysis/results/coanalysis-model-screen-1/model-screen-freeze.json`).
No list of this screen had been made when the rules were pushed. The screen then ran once and is complete. Both models passed the gates; SN, KW and
TS have the label "clears the minimum gain (models only)", without the mark. This orders what may be worth a review by people and nothing else. Nothing of this counts toward points 3, 5 or 8, and no person has judged anything.

Read again at `f265f3931` on 30 December 2026, after the screen was complete: the draft of rules for people gained one dated sentence, that the
screen's report has published sizes and overlaps of lists of 100. The draft is still not registered, and this record is not amended.

Read again at `30dd23f97` on 31 December 2026: the rules of the screen by language models gained one dated note after the run, that for any later run
the folder in which the calls run must belong to the user alone, and that a changed one never hides a breach. The registered rules, the report, its labels and this record's reading of them are unchanged.

**Owner decision of 31 December 2026.** No review by people is being prepared now. The rules for it
(`crates/coanalysis/PROTOCOL-BLIND-REVIEW.md`) stay a draft, not registered.

**A test of fused lists, 1 January 2027** (read at `3916f1033`). `crates/coanalysis/PROTOCOL-FUSION.md` asks whether one list of 1,000 pairs fused from shared
neighbours and keyword search serves at least a fifth more hidden recorded links than the better of the two. It is a **development
test: rules written before the run, not a preregistered study**. It is recovery. It can promote no method, candidate or interface, and it
counts for none of points 3, 5 and 8. A gain would only make the fused list the simple method that another one has to beat.
By decision of the owner the claim asks for a gain over both parts that is statistically clear, and for an estimate of a fifth, not for
a proof of a fifth. This record's decision is not amended.

**Its outcome, the same day: the claim does not hold.** At 1,000 places the fused list was *worse than its best part*. Over 20 rounds it found
654 of 18,040 hidden links, shared neighbours 870 and keyword search 222: 0.75 times shared neighbours (95% interval 0.65 to 0.86). It did beat
the same list with exchanged keyword scores (426), so the words of the pairs add something, but less than fusing takes away. The overall
ranking was better with fusion (0.869 against 0.807), so a better overall ranking does not make a better list. The corpus was that of the recovery
test, with links it had not scored. This holds under this test's way of hiding, which also takes out the text that names the other page: on the 7,334 links that lost no text the two lists were level (129 against 123), and why the loss sits among the others was not tested. Shared neighbours stay the simple method that another one has to beat
(`crates/coanalysis/results/coanalysis-fusion-1/fusion-report.md`).

**The same test on a public corpus, 1 January 2027: undecided** (`crates/coanalysis/PROTOCOL-FUSION-PUBLIC.md`, rules fixed at `56771c858`, run once). Development test. Rules written before the run; not a preregistered study. On 11,823 English
Wikipedia articles the fused list again ranked balanced pairs better than its better part (0.746 against 0.717) and again found fewer hidden links at
1,000 places (447 against 494, of 16,286), but 0.91 times as many, with a 95% interval of 0.77 to 1.07, is not clear of chance: *no gain shown*. The
clear loss above was not reproduced; a smaller one is not ruled out. No split by lost text was possible, as every hidden link lost some.
This holds under this test's way of hiding: for every hidden link the sentences that name the other article, and the sentence after each, were taken out, which can weaken KW and TS but not SN.
Without a label, two results go against the private finding: in the first 100 places SN+KW found more than SN (82 against 44, 1.86 times, 95% interval 1.22 to 3.03), and SN+TS had both the best ranking (0.753) and the most finds at 1,000 (554, 1.12 times SN, 1.00 to 1.26), where on the private corpus it found fewer than SN (0.84 times, 0.77 to 0.93).
It counts for none of points 3, 5
and 8, and shared neighbours stay the simple method to beat by this record's rule. Text similarity, and its fusion with shared neighbours (554 finds), were reported
without a label (`crates/coanalysis/results/coanalysis-fusion-public-1/fusion-report.md`).
