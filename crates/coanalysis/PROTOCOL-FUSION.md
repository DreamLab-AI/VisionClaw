# Rules: is a fused list better than its best part? (test `coanalysis-fusion-1`)

Status: RULES FIXED 1 January 2027

**Development test. Rules written before the run; not a preregistered study.** The rules are committed and pushed before
anything is scored. There is one run, and everything is reported, whatever it shows. The kit refuses real data until the
line above says `RULES FIXED` with a date. "`PROTOCOL.md` n" is a section of the recovery test `coanalysis-1`; "the
screen" is `PROTOCOL-MODEL-SCREEN.md`. Records: ADR-2275, ADR-2276. No page is named here.

The rules and the kit are the work of language-model sessions directed by the owner of the corpus. What they had seen
before stands in section 9.

## 1. Question and claim
**When recorded links are hidden, does one list of 1,000 pairs fused from shared neighbours (SN) and keyword search (KW)
serve at least a fifth more of them than the SN list and than the KW list, and is that due to the words of the pairs?**

It is recovery, not discovery. A hidden link is one that the corpus already records. No person judges anything, and
nothing is promoted by it.

**The claim holds when all of this is so, for SN+KW at 1,000 places:**

1. it is statistically better than both parts: the one-sided 97.5% lower end of the gain over SN, and of that over KW, is
   above 0, which is a ratio above 1.0;
2. the **estimated** ratio is at least 1.2 over each part, and so over the better one. The estimate is the finds of the
   fused list, added up over the 20 rounds, divided by those of the part. Exactly 1.2 is enough;
3. it beats the control for the words (section 3) with a lower end above 0, at the same 97.5%;
4. it has none of the other marks of section 4.

**Why the estimate, and what it costs.** The owner decided this on 1 January 2027, before any real data was scored, after the
power table of the draft had shown that the stricter claim could not be met by a realistic gain. That claim asked for a
lower end above 1.2. A corpus of this size cannot place a lower end above 1.2 unless the true gain is about a half. The
price: at a true gain of exactly a fifth the estimate reaches 1.2 in only about half of tests, and a true gain somewhat
below a fifth can meet the claim by chance (section 6). So "the claim holds" means a gain over both parts, with an estimate of
a fifth or more. It does not mean that the true gain is shown to be a fifth. The interval of the ratio is reported beside it.

**Nothing is decided about lists of 100, or about SN+TS.** They are reported without a label. Lists of 100 find too few
hidden links in a corpus of this size.

## 2. Data
* **Snapshot.** The head of the corpus repository's `main` at the time it is cloned for this test, public pages only, loaded as
  in `PROTOCOL.md` 3. Its commit and date are in the freeze and in the report. The corpus repository can be pushed to only by
  the owner and by agent sessions acting for the owner.
* If the snapshot is the same as that of the recovery test, it is used all the same. The result is then one of the same
  corpus, with a fresh draw of hidden links that leaves out every pair the earlier run scored.
* **Left out:** every pair that the recovery test scored or tried, and every link that the snapshot of the recovery test did
  not have yet. Somebody may have added those with a search or a list of similar pages. They are counted, not scored.

Seen-pairs digest: `5ab2113dfc46c0d95977e1cf670cfaab7c044172edff035a2437e6db0ee90c2d`

* So the hidden links are links that the recovery test did not score, not a fresh corpus. The pages, the tools that wrote
  them and most of the graph are the same as before. 60 of the pairs were shown to language models as known links in the
  screen; no method score came of that, and they are not left out.

## 3. The lists
**Pool.** In each round (section 4) the pairs that

1. are unlinked as in `PROTOCOL.md` 3, or have a link that is hidden in this round. Two pages of which one has a wikilink to
   the other in its body are linked in that sense, though no relation is recorded: they are not in the pool; and
2. share a neighbour in what is left of the graph, **or** a folded word of two or more characters in title or aliases
   that at most 50 pages hold; and
3. have pages that the server can name, and are not excluded by `PROTOCOL.md` 4.3 (1) to (3).

A bundle has a third way into its pool: one body names the other page. It is left out here, as such names are what
hiding removes. On the snapshot of the recovery test the pool of a bundle had close to 4 million pairs.

**Scores.** SN, KW, TS (text similarity) and NL (number of links) as in `PROTOCOL.md` 6. Of every pair, hidden or not,
the removal blocks for the other page are first taken out of both texts. So a hidden pair cannot stand out by a gap or
by a name.

**The fused rule.** There is one, and it is that of the exploratory analysis:

* Each part ranks **all n pairs of the pool** by rising score, from 0 to n − 1. Pairs with equal scores share the mean of
  their ranks.
* The fused value of a pair is the mean of its two ranks, each divided by n − 1. Both parts weigh the same.
* **Pairs that one part does not find.** Both parts score every pair of the pool, so none is missing. A score of 0 is a
  score: all pairs with 0 share the mean rank of the bottom block. A pair that gets 0 from both parts has no place, as
  a pair with 0 has none in the list of a single method. This is the one addition to the exploratory rule, which left
  such a pair in the last places.
* **Equal fused values** are ordered by the seeded hash that orders equal scores in a bundle.
* Ranks are taken over the pool before any pair is passed over.

**The rule is the same, the pairs that it ranks are not.** The exploratory analysis ranked 20,000 matched pairs, half of
them linked. Here millions of pairs are ranked, nearly all unlinked, so the same score lies at another share of the
way, and the balance of the two parts may be another. A served list has to be made from a pool, so this is what is tested.

The kit computes it in whole numbers: twice the one mean rank plus twice the other. So two values are equal exactly when
they should be. The rule treats its parts alike, and only the order of their scores counts.

**The lists.**

| List | Part |
|---|---|
| **SN+KW** | the main comparison, at 1,000 places |
| SN+TS | reported beside it, without a label |
| SN, KW, TS, NL | the single methods |
| SN + exchanged KW; SN + exchanged TS | the control for the words (below) |
| SN with ties by KW; KW with ties by SN | figures on ties (section 5) |

**The control for the words.** KW falls as pages have more links, and that alone changes which links a fused list finds. So in
each round the KW scores are exchanged at random among **pairs of equal SN and of the same band of NL**,
`floor(log2(NL + 1))`, fused with SN by the same rule, and served in the same way. The finds of the control are the mean of 20
such exchanges. The same is done with TS for SN+TS. A random order, or an exchange over the whole pool, would be too weak a
control: it loses what KW knows of the number of links, and does worse than SN alone.

**What is served.** Going down an order, a pair is passed over if `PROTOCOL.md` 4.3 excludes it, or if one of its pages
is in 5 pairs of this list already (the screen's rule). Whether a pair is derivable is worked out without the links
hidden in the round. The other rules of the screen concern what can be shown to a model, and are not used.

## 4. Measure and labels
**Hiding in rounds.** Eligible links are shuffled and matched with unlinked pairs as in `PROTOCOL.md` 4.4 and 5, until 20,000
are matched or the list ends. The matched links are put into **20 rounds of at most 1,000**, each into the emptiest round that
has room and holds neither of its pages. So no page loses more than one link in a round, and each hidden link is seen as if it
were hidden alone. Below 10,000 links in rounds the test is over, unscored.

**Finds.** A hidden link is found by a list if it is among its first 1,000 (or 100) pairs in the round in which it is hidden. An
unlinked pair in a list counts as a miss, though it may be a good link that nobody has recorded.

**Gain and ratio.** The gain is the finds of the fused list less those of the other. Its variance is the largest of three: that
of unrelated links; that with the links of one page together; and that between the rounds. A lower end is at the one-sided
97.5% point (1.960 standard errors). An upper end is at the 98.75% point (2.241), as falling short of either part is enough to be
worse. The ratio of the finds has a 95% interval by Fieller's method from the same variance, over each part and over the
control. **No label depends on that interval.** It shows how far above or below 1.2 the data can place the gain.

The first of these labels that fits is given to SN+KW at 1,000 places:

| Label | When |
|---|---|
| too few found to compare | neither the fused list nor a part found 50 in all rounds |
| **worse than its best part** | the upper end of the gain over one part is below 0 |
| **no gain shown** | the lower end of the gain over one part is not above 0. This is not evidence of no gain |
| **better by the minimum gain** | both lower ends are above 0, and the estimated ratio is at least 1.2 over each part |
| **better, but by less than the minimum gain** | both lower ends are above 0, and the estimated ratio over one part is below 1.2 |

**Marks**, on the last two labels. With any of them the claim does not hold:

| Mark | When |
|---|---|
| the words are not shown to add to it | the gain over the control has no lower end above 0 |
| may rest on leftover wording | on the hidden links that lost no text, the relative gain over SN or over KW is less than half of that on all links |
| not the best simple method | the gain over TS or over NL has no lower end above 0 |
| may be a trace of how the corpus was made | SN does as well on links shuffled within domain and tool (`PROTOCOL.md` 8.3, S3). The recovery test makes this unlikely. If the shuffle does not mix, it is "not known", and no mark is set |

**Secondary:** the overall ranking, `A` of `PROTOCOL.md` 2, on the matched pairs. It decides nothing.

**What follows.** If the claim holds, the fused list becomes the simple method that others have to beat in recovery, at 1,000
places. Nothing else follows. If it does not hold, nothing is changed. "No gain shown" and "too few" say nothing for or
against fusion.

## 5. Leaks
**Before any score**, the checks of `PROTOCOL.md` 7.1 to 7.4 on all matched pairs, with their plants. If one fails, nothing is
scored, and the test ends there.

**What fusion adds:**

| Risk | Check |
|---|---|
| KW knows how many links the pages have, and that alone moves hidden links up | the control of section 3 and its mark; the harm row of section 6 |
| Wording left after hiding helps KW, and through KW the fused list | the mark on leftover wording; the leak row of section 6 |
| SN has very many ties, and any second score that orders them gains, leak or not | the two lists that use the second method for ties only are reported beside the fused one. If SN with ties by KW finds as much as SN+KW, the gain is to be read as one of ordering ties |
| Hidden pairs are treated otherwise than the rest, so that a rank over the whole pool tells them apart | names are taken out of the texts of every pair, by one function; each hidden pair is held against the recovery test's own view |
| A name lets a hidden pair into the pool | the pool has no way in by naming |
| Links hidden together disturb each other | one link of a page in a round; what is derivable is worked out without any of them |
| A tie falls to the hidden pair | ties are ordered by a seeded hash of the names alone |

## 6. Power, and the kit on made-up data
Drawn outcomes for 19,500 hidden links, 2,000 tests a row, the weaker part at 80% of the better one, the control with 40% of the
gain (`coanalysis fusion power`):

| Finds per 100, better part | True ratio | Better, any label | By the minimum gain | **The claim holds** |
|---|---|---|---|---|
| 2 | 1.00 | 2% | 0% | **0%** |
| 2 | 1.10 | 33% | 8% | **5%** |
| 2 | 1.15 | 62% | 24% | **17%** |
| 2 | 1.20 | 85% | 50% | **39%** |
| 2 | 1.30 | 99% | 92% | **84%** |
| 2 | 1.50 | 100% | 100% | **100%** |
| 4 | 1.00 | 1% | 0% | **0%** |
| 4 | 1.10 | 62% | 1% | **1%** |
| 4 | 1.15 | 93% | 13% | **12%** |
| 4 | 1.20 | 99% | 50% | **49%** |
| 4 | 1.30 | 100% | 98% | **97%** |
| 4 | 1.50 | 100% | 100% | **100%** |

**In words:** a true gain of 30% meets the claim in most tests. When the true gain is *below* the minimum, the claim still holds by
chance: in 17% and 12% of tests at a true ratio of 1.15, in 5% and 1% at 1.10, and in 0.1% or fewer with no gain. When the true
gain is exactly the minimum, it holds in 39% and 49%. It is lower if the two parts are equally good (25% and 29% at exactly
the minimum) or if the control has more of the gain (at 70% of it: 33% and 65% at a true gain of 30%). The marks "not the best
simple method" and "may be a trace" are not simulated, and can only lower these.

`coanalysis fusion synthetic-tests` writes made-up vaults of full size and scores them as a real one. What must come out:

| Row | Planted | Must come out |
|---|---|---|
| gain | links that follow both neighbours and words | the claim holds |
| harm | links that follow neighbours alone | both fused lists worse at 1,000; no gain without a mark at 100 |
| no-signal | links that follow degree and domain | no gain without a mark, anywhere |
| leak | links that follow neighbours a little, and words that survive hiding | SN+KW at 1,000 seems better and is marked "leftover wording" |
| drawn rows | no gain; exactly a fifth; a half; a quarter fewer | better and worse in at most 2.5% each; better by the minimum gain in 40% to 60%; in 80% or more; worse in 80% or more |

The table made once with the final code is `results/coanalysis-fusion-1/fusion-synthetic-tests.md`. The kit does not run
on real data without it.

## 7. The run
Branch `coanalysis/fusion-test`, log `results/coanalysis-fusion-1/fusion-runs.jsonl`. The seed is the first 8 bytes of SHA-256 of
`coanalysis-fusion-1|<commit>|<code digest>`, with the last commit that changed these rules or the code. Steps: `freeze`;
`prepare`, which draws the links and checks for leaks; `score`, which makes the line `scoring` public first and then the report.

* **One run.** A finished, failed or void run spends the test. Nothing is repeated.
* After the rules are fixed, neither they nor the code are changed, but for a dated section "Deviations" if something forces one.
* **Published:** counts, rates, intervals, labels and digests. No page, title or pair. A count from 1 to 4 is printed as `<5`, and
  figures that would give it away are held back.
* **Not controlled:** whoever has the corpus can run the kit on it beforehand, and nothing public would show it. The exposure
  that is known stands in section 9.

## 8. What it cannot show
* That a link is true, new or useful, or that either list is good. All of them may be poor.
* Anything about another corpus. This one is largely written by tools.
* That the true gain is a fifth, if the claim holds; or that there is no gain, if it does not.
* For certain, that the words make the gain. The bands of the control are a factor of two wide, and KW still knows a little of the
  number of links within a band. In a vault where words say nothing, SN+KW found 264 against 232 for the control. A
  gain over the control of about a seventh may come from that alone.
* That another fused rule would do no better.

## 9. What was known or changed before the run
**Fused rankings on real data, before this test.** From the records of the project's exploratory work, as audited on
1 January 2027:

* **Of the comparison tested here, nothing.** SN+KW was never computed on any snapshot newer than that of the recovery test.
  A single served list over all pairs of the corpus was never computed for any fused ranking, on any snapshot. So no list,
  score or count of finds of the main comparison was made from any real snapshot.
* **Four fusions on the spent run.** On the 20,000 balanced pairs of the recovery test the overall ranking gave SN+KW 0.8708,
  SN+KW+TS 0.8696, SN+TS 0.8444 and KW+TS 0.8364, against 0.8107 for SN, where 0.5 is chance. SN+KW was picked because it was the
  best of these; by another measure SN+TS was. Among the first 2,000 of those pairs SN+KW had 1.5% more links than SN, and three
  fewer among the first 100. On balanced pairs of a public encyclopaedia sample SN+KW gave 0.7000 and SN+KW+TS 0.7341.
* **One experiment on a newer state of this corpus**, from another exploratory analysis by the project, on 31 December 2026, on a
  live copy of the corpus graph of that date with the pages' text. For each of 500 sampled pages one recorded link was
  hidden, and a list for that page was made by alternating the top 20 of a weighted shared-neighbour score (Adamic-Adar) and the
  top 20 of a TF-IDF cosine. It had no keyword search, no averaging of ranks, no list over all pairs, and none of this kit's hiding of
  text, exclusions or matched controls. Finds among 500:

  | Places | 1 | 3 | 5 | 10 | 20 |
  |---|---|---|---|---|---|
  | alternated | 46 | 88 | 118 | 158 | 214 |
  | shared neighbours alone | 46 | 80 | 110 | 151 | 199 |
  | TF-IDF alone | 29 | 63 | 78 | 112 | 155 |

  This is nearer to SN+TS, which is reported without a label, than to SN+KW. It is another method, another unit (a list for
  each page, not one list), another pool and another way of hiding. Its small gain at 20 places (214 against 199) was known to
  the people who wrote these rules, and was made before the claim took its present form. A reader should weigh the figures of
  SN+TS with that in mind. No label here depends on it.
* **Some of those 500 links may be hidden here too**, as they were drawn from the live graph. The links of this test are drawn by
  the seed of section 7, which was not known then.

**Changes after results on made-up data.** Nothing here comes from the corpus. The first table, of the first code, finds at 100 and at
1,000 places:

| Row | SN+KW | SN | KW | SN+TS | TS | Labels at 1,000 | Came out as planted |
|---|---|---|---|---|---|---|---|
| gain | 130 / 481 | 145 / 716 | 10 / 98 | 67 / 375 | 2 / 24 | both worse | **no** |
| harm | 82 / 262 | 46 / 1,134 | 0 / 2 | 102 / 424 | 0 / 5 | both worse | yes |
| no-signal | 4 / 58 | 8 / 73 | 1 / 6 | 7 / 53 | 1 / 3 | undecided; no gain worth having | yes |
| leak | 22 / 200 | 3 / 41 | 0 / 4 | 3 / 86 | 0 / 3 | too few found | yes, but for want of finds |

Then the *gain* vault got smaller topics and bodies with more words of the topic, because the fused list had lost there; the *leak*
vault lost its links by domain; and a comparison is labelled if the fused list or a part found 50, not only if a part did.
After a review on 31 December 2026 came the control for the words, one comparison that decides, the other marks as they stand,
and even rounds. A table on fresh vaults followed, under the stricter claim. All its rows came out as planted:

| Row | SN+KW | SN | KW | control | SN+TS | TS | control | SN+KW at 1,000 |
|---|---|---|---|---|---|---|---|---|
| gain | 316 / 1,108 | 47 / 782 | 44 / 218 | 241 / 938 | 228 / 1,102 | 2 / 70 | 193 / 963 | better by the minimum gain |
| harm | 74 / 264 | 69 / 1,132 | 2 / 2 | 74 / 236 | 89 / 349 | 0 / 6 | 91 / 394 | worse |
| no-signal | 7 / 41 | 10 / 66 | 1 / 6 | 5 / 35 | 3 / 46 | 0 / 4 | 5 / 37 | worse |
| leak | 17 / 220 | 2 / 37 | 1 / 4 | 2 / 15 | 10 / 81 | 0 / 1 | 2 / 26 | better, marked "leftover wording" |

**1 January 2027, by decision of the owner:** the claim rests on the estimate (section 1), and the labels follow it. The test was also loosened
from a preregistered study to a development test. Dropped: the wait of six hours and the public random number behind the seed, the
choice of the snapshot by GitHub's record of pushes, the rules for merges, and the rule that later tests share the error of
this one.
