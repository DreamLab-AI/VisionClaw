# Rules: the test of fused lists again, on a public corpus (`coanalysis-fusion-public-1`)

Status: RULES FIXED 1 January 2027

**Development test. Rules written before the run; not a preregistered study.** The rules are committed and pushed before anything is
scored. There is one run, and everything is reported, whatever it shows. `PROTOCOL-FUSION.md` (here "the earlier rules") applies in
full: the measure, the lists, the fused rule, the control, the claim, the labels and the marks. Only what differs stands here.

## 1. Why
`coanalysis-fusion-1` ran on a private corpus, so nobody else can rerun it. The fused list SN+KW ordered balanced pairs better than
shared neighbours (SN) alone, yet found fewer hidden links in its first 1,000 places. The project's paper calls that the **serving gap**. This test
asks whether it shows on a corpus that anyone can rebuild.

## 2. What was known
* **The earlier result:** balanced-pair `A` 0.869 for SN+KW against 0.807 for SN and 0.800 for KW; finds at 1,000 places 654 against 870 and 222,
  a ratio over SN of 0.75 (95% interval 0.65 to 0.86). Label: worse than its best part. The people and sessions who wrote these rules knew it.
* **An earlier, smaller sample of the same encyclopaedia** (1,398 articles, 3,131 links, the same six fields): on balanced pairs SN+KW had 0.7000, TS 0.7271,
  KW 0.6586 and SN 0.6400. No list was ever served from it. Some of its articles and links are surely in this corpus too.
* **Nothing else.** No list, score or count of finds was made from the corpus of this test before these rules were fixed.

## 3. What differs
* **Corpus.** English Wikipedia at 2026-12-31T00:00:00Z, by the rule in `results/coanalysis-fusion-public-1/CORPUS-RULE.md`, which was
  committed before anything was fetched. Section 2 and 7 of the earlier rules on the snapshot and its repository do not apply; the manifest of
  revisions and the digest of the vault take their place.
* **As the kit reads it.** One page for each article. Its title is its only name given: **no aliases**, so a redirect's wording is not a name. Its
  domain is the root category that reached it; the six articles named as the roots are the domain roots of `PROTOCOL.md` 4.3 (2). No page has a tool stamp.
  Every link has the one relation `related-to`, written on the article whose text holds the wikilink. The vocabulary gives it no
  inverse and no transitivity, as the links of an encyclopaedia say only "see", so nothing is derivable. Links that go both ways are one pair.
  The wikilinks stay in the text, as hiding needs to see them.
* **Nothing is left out as scored before.** There are no such pairs, and no older snapshot.
* **The split by lost text will be empty on one side.** Here a link *is* a place in the text that names the other article. So
  hiding always takes text, and no hidden link can be one "that lost no text". The mark *may rest on leftover wording* cannot be tested then: by the
  earlier rules it is set on any gain. It stays so: **on this corpus the claim cannot hold in full, and a gain would be reported by its label with
  that mark explained.** It has no bearing on the label "worse than its best part", nor on whether the gap reproduces. In place of the split,
  finds are reported, without a label, for links that **one** text unit named and for links that **two or more** did.
* **Sizes.** See section 4.
* **Seed:** the first 8 bytes of SHA-256 of `coanalysis-fusion-public-1|<commit>|<code digest>`, with the commit that fixed these rules.
* **The kit** is that of `coanalysis-fusion-1`, with the same code digest. Its table of tests on made-up vaults is of this code and holds
  here. The steps are put in order by `examples/fusion_public.rs`, which is outside the digest and computes no score.
* **The log** is `results/coanalysis-fusion-public-1/fusion-runs.jsonl`. Its lines are written by the program and pushed by hand: `scoring`, with the
  digest of the draw, is public before anything is scored.
* **Published:** also the exact small counts, and which list found which hidden link, as the corpus is public.

## 4. K and the rounds
The rule, made before the size of the corpus was known: **the numbers of the earlier test stay** (20,000 links matched, 20 rounds of at
most 1,000, K = 1,000, and 100 beside it) if the vault has at least 40,000 linked pairs, at least 20,000 of them eligible, and at least 1,000,000
pairs of articles two steps apart, so that 1,000 places are at most a thousandth of the pool. With these the corpus is of the order of the
made-up vaults of full size (9,900 pages, about 107,000 links), on which the kit gave each planted outcome. Otherwise the links matched
are the eligible ones, and K is 1,000 times their number over 20,000, rounded down to a hundred.

**As measured** on the graph alone, on 1 January 2027, with no score: 11,823 articles (1,965 to 1,976 in each domain), 91,968 linked pairs, 82,364 of them
eligible, 3,768,526 unlinked pairs two steps apart. Links per article: mean 15.6, median 7, quartiles 3 and 16, 90th percentile 35, largest 802, none for 656.
All three conditions hold, so **20 rounds of at most 1,000, and K = 1,000, stay**. An article hides one link in a round, so of 20,000 links of this graph
drawn at random about 15,600 find a place in 20 rounds; more than the 10,000 that the test needs. Digest of the vault:
`baf8205272de9338fdad137b7208f56fecae8b1cf8ed4863f809c34ae8509202`.

## 5. What is asked, and the prediction
**If the serving gap is general, SN+KW will again have a higher balanced `A` than its best part and fewer finds at K.** If it is not, one
of the two will be missing. Said before the run, by the first line that fits:

| Outcome | When |
|---|---|
| **reproduced** | `A` of SN+KW is above that of SN and of KW, each with a 95% interval of the difference above 0, **and** the label at K is "worse than its best part" |
| **not reproduced: no gap in ranking** | `A` of SN+KW is not so above both parts. Then a shorter list of finds would show only that the fused list is worse in both ways |
| **not reproduced: the fused list serves as well or better** | the label at K is one of a gain, or "no gain shown" with at least as many finds as the better part |
| **undecided** | "no gain shown" with fewer finds than the better part, or "too few found" |

* "Best part" is, as in the earlier rules, the better of **SN and KW**. Text similarity (TS) is no part of SN+KW. On a sparse graph TS alone may
  be the best single list; that is reported, and it would bear on the mark "not the best simple method", not on the label.
* **Reported without a label:** `A` of every list; finds at 100; SN+TS at both lengths, with its parts; TS and NL alone; the control; the split above.
* One more corpus is one more case. Whatever comes out holds for these fields of this encyclopaedia, cut in this way, and for this way of hiding.

## 6. The run
Leak checks come before any score, with their plants, as in the earlier rules. If one fails, or fewer than 10,000 links can be hidden, nothing is scored, that is
published, and there is no second try with changes. After the line above says `RULES FIXED`, neither the rules nor the code are changed, but for a dated
section "Deviations".

**Tried beforehand, without any list or score:** the converter and the leak checks, at the small scale, on 784 articles of another field (Geology,
by the same walk). 1,000 links were matched, 400 hidden, all lost text, and every check passed. The steps were also tried on a made-up vault.
After the first commit `corpus.py` was changed in its pace, in how it steps back to the revision at T, and in the version number of the vocabulary it
writes. The selection rule was not changed.
