# Protocol: is a fused list better than its best part? (test `coanalysis-fusion-1`)

Status: DRAFT, not registered

> **Nothing may be run on real data under this text.** The kit reads the status line above and refuses. Section 9 says
> what registration needs. "`PROTOCOL.md` n" is a section of the recovery test `coanalysis-1`, and "the screen" is
> `PROTOCOL-MODEL-SCREEN.md`. Records: ADR-2275, ADR-2276. No page is named here.

**Who made this.** The rules and the kit are the work of language-model sessions directed by the owner of the corpus.
Those sessions had seen the results of the recovery test, of the screen, and of an exploratory analysis that tried
several fused rankings on the pairs of the recovery test. The rule tested here was the best of those. That is why it
needs a test on links that were not used to choose it.

## 1. Question
**When recorded links are hidden, does one list fused from shared neighbours (SN) and keyword search (KW) serve more of
them among its first K pairs than the SN list and than the KW list?**

It is not a test of discovery. A hidden link is one that the corpus already records. No person judges anything, and no
pair that the corpus does not record is said to be right or wrong. **Nothing is promoted by it**: no candidate, no
method, no interface. It counts for none of the points of ADR-2276 but the comparison with the best simple method, and
for that only as recovery.

*Why the list and not the overall ranking.* The exploratory gain was in the overall ranking: SN+KW 0.871, SN 0.811, KW
0.800, where 0.5 is chance. Among the first 2,000 of 20,000 matched pairs it was 1.5% more links, and among the first
100 there were three fewer. Nobody reads an overall ranking. People read the first pairs of a list.

## 2. Data
**A new snapshot**, public pages only, loaded as in `PROTOCOL.md` 3.

* **Which commit.** Let T be the second at which the beacon round of section 7 is due: 6 hours after GitHub recorded the
  registering push. The snapshot is the last commit on the first-parent line of the branch `main` of the corpus
  repository whose committer time is not after T. T is known when the rules are pushed, and the seed is not known before
  T. "The first commit after T" was not chosen: that commit could be written with the seed in hand.
* **How it is taken.** A whole clone, not shallow, checked out at that commit, with no other file in it. `fusion freeze`
  fetches the branch, works out the commit again, and refuses any other, and any changed, added or ignored file.
* **What is recorded.** In the freeze: the commit, T and the snapshot digest. In the report: pages, linked pairs,
  eligible pairs, fresh links matched, links hidden, those whose hiding took no text, those in the pool, and the
  smallest pool. The snapshot of the recovery test is refused by its digest.

**Links used before are left out.** A new snapshot of the same corpus holds mostly the same links, and the fused rule was
chosen on 10,000 of them. So no link that the recovery test scored or tried is hidden here. The list is the one that the
screen uses; its salted digest stands below, and the kit refuses another list.

Seen-pairs digest: to be filled in

What is left is **fresh links, not a fresh corpus**: links added since, and the reserved pairs of `PROTOCOL.md` 4.4 as
they stand in the new snapshot. 21,578 were reserved. Those pairs alone, on the old snapshot, would be a valid
alternative with less to say: the text and links around them would be exactly those on which the rule was chosen. They are
not used so. Limits:

* A page that has another name now is not found, and a pair used before could come back under it. The report says what
  share of the list was not found.
* 60 of the reserved pairs were shown to language models as known links in the screen. No method score came of that, and
  they are not left out.
* The pages, the tools that wrote them and most of the graph are the same as before.

**No public replication set is named.** A test on another corpus would say more than any second run on this one. The
exploratory analysis had two, and neither can be specified exactly enough now. Its set of encyclopaedia pages was
fetched as current revisions, by the first members of some categories, without revision numbers, so nobody can fetch it
again; a fair one needs a dated dump, a sampling rule and a converter that gives pages typed relations and domains, and
none of those is built. Its set of software packages asks another question, of links that appear later, by other
methods, and has been scored. It is better to have none than one that cannot be checked.

## 3. The lists
**Pool.** In each round (section 4) the pairs that

1. have no recorded link, or one that is hidden in this round; and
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
| **SN+KW** | the primary claim |
| SN+TS | the registered rival |
| SN, KW, TS, NL | the single methods |
| SN with ties by KW; KW with ties by SN | controls without a label (section 5) |

**What is served.** Going down an order, a pair is passed over if `PROTOCOL.md` 4.3 excludes it, or if one of its pages
is in 5 pairs of this list already (the screen's rule). Whether a pair is derivable is worked out without the links
hidden in the round. The other rules of the screen concern what can be shown to a model, and are not used.

## 4. Measure and labels
**Hiding in rounds.** Eligible fresh links are shuffled and matched with unlinked pairs as in `PROTOCOL.md` 4.4 and 5,
until 20,000 are matched or the list ends. Matching serves the leak checks and the secondary measure. The matched links
are put into **20 rounds of at most 1,000**, each into the first round that has room and holds neither of its pages.
Below 10,000 links in rounds the test stops unscored. A link that finds no room, as on pages with very many links, is
not hidden, and is counted.

In a round no page loses more than one link. So each hidden link is seen just as in the recovery test: hidden alone. The
program compares the scores of every hidden pair with those of the recovery test's own view and stops if one differs.
About 1% of the links are out in a round, so the rest of the graph is nearly whole.

**K is 100 and 1,000.** 100 is what the screen served; 1,000 is the most that a group could read. The shorter list is the
beginning of the longer.

**Finds.** A hidden link is found by a list if it is among its first K pairs in the round in which it is hidden. Finds
are added up over the rounds and given per 100 places. An unlinked pair in a list counts as a miss, though it may be a
good link that nobody has recorded.

**Gain.** `F − c·P`, with `F` the finds of the fused list and `P` those of a part. `c = 1` asks for a gain, `c = 1.2` for
the minimum gain. Link `i` contributes `a_i − c·b_i`, less the mean of that over all hidden links. The variance is the
largest of three: that of unrelated links; that with the links of one page together, as in the screen; and that between
the rounds, whose links compete for the same places.

**Four comparisons are registered:** SN+KW and SN+TS, each at 100 and at 1,000. SN+KW at 100 is the primary one. The 5%
is shared by all four. A lower end is one-sided at 98.75% (2.241 standard errors). A fused list must beat **both** of its
parts, so the weaker of two statements decides and nothing more is shared. An upper end is at 99.375% (2.498), as
falling short of either part is enough.

**Minimum gain: a fifth more finds than each part.** Then 83 pairs hold what 100 held before. A fused list needs a
second index, a pool and one more thing to explain, and less than that would not repay it. It is a ratio because the
number of finds depends on how many links are hidden, which is a choice of this test. It was not taken from the
exploratory figures, which at the head of the list are far below it (+1.5% and −3%).

The first of these labels that fits is given:

| Label | When |
|---|---|
| too few found to compare | neither the fused list nor a part found 50 in all rounds |
| **worse than its best part at the served list** | the upper end of the gain over one part is below 0 |
| **better by the minimum gain at the served list** | with `c = 1.2`, the lower ends over both parts are above 0 |
| **better at the served list, but not shown to be by the minimum gain** | with `c = 1`, the same |
| **no gain worth having at the served list** | with `c = 1.2`, the upper end over one part is below 0 |
| **undecided** | anything else; this is not evidence of no gain |

**Marks.** A label that claims a gain does not count if it carries one:

| Mark | When |
|---|---|
| may rest on leftover wording | on the hidden links that lost no text, the gain over both parts has no lower end above 0 |
| not the best simple method | the gain over one of the other single methods has no lower end above 0 |
| may be a trace of how the corpus was made | the recovery test's own mark: SN does as well on links shuffled within domain and tool (`PROTOCOL.md` 8.3, S3) |

The first mark is severe. It asks for a gain from fewer than half of the links, so it can also stand on a true gain.

**Secondary: the overall ranking.** `A` of `PROTOCOL.md` 2 on the matched pairs, for the four single methods and the two
fused ones, with the fused ranks taken over those pairs as in the exploratory analysis, and 95% intervals from the page
bootstrap. It has no label. It cannot rescue or sink the primary claim.

**Stop rule.** If SN+KW at 100 is not better, or is marked, the fused list is not put in the place of a single one at the
length that is served. If only the list of 1,000 is better, that is said of lists of 1,000. Even a gain only makes the
fused list the simple method that others have to beat in recovery.

## 5. Leaks
**Before any score**, the checks of `PROTOCOL.md` 7.1 to 7.4 on all matched pairs, with their plants: balance of what was
removed, the gap classifier, the search for remaining names, and whether planted leaks are caught. If one fails, nothing
is scored. **With the scores**, the shuffles of `PROTOCOL.md` 8.

**What fusion adds:**

| Risk | Check |
|---|---|
| Wording left after hiding helps KW, and through KW the fused list | the first mark; a planted row in section 6 |
| SN has very many ties, and any second score that orders them gains, leak or not | the two lists that use the second method for ties only are reported beside the fused one. If SN with ties by KW finds as much as SN+KW, the gain is to be read as one of ordering ties |
| Hidden pairs are treated otherwise than the rest, so that a rank over the whole pool tells them apart | names are taken out of the texts of every pair, by one function; each hidden pair is held against the recovery test's own view |
| A name lets a hidden pair into the pool | the pool has no way in by naming |
| Links hidden together disturb each other | one link of a page in a round; what is derivable is worked out without any of them |
| A tie falls to the hidden pair | ties are ordered by a seeded hash of the names alone |

## 6. Power, and the kit on made-up data
**Drawn outcomes** (`coanalysis fusion power`): 15,000 hidden links, finds with page effects as in the screen's
simulation (30% of the variance), the weaker part at 80% of the better one, and a fused list that shares half of the rest
with its parts. Share of 1,000 tests that got each label:

| K | Finds per 100, better part | True ratio | Better | By the minimum gain | No gain worth having | Worse | Undecided or too few |
|---|---|---|---|---|---|---|---|
| 100 | 3 | 0.8 | 0.00 | 0.00 | 0.28 | 0.10 | 0.62 |
| 100 | 3 | 1 | 0.00 | 0.00 | 0.07 | 0.01 | 0.93 |
| 100 | 3 | 1.1 | 0.02 | 0.00 | 0.02 | 0.00 | 0.96 |
| 100 | 3 | 1.2 | 0.09 | 0.00 | 0.01 | 0.00 | 0.91 |
| 100 | 3 | 1.3 | 0.21 | 0.02 | 0.00 | 0.00 | 0.79 |
| 100 | 3 | 1.5 | 0.60 | 0.16 | 0.00 | 0.00 | 0.40 |
| 100 | 5 | 0.8 | 0.00 | 0.00 | 0.44 | 0.18 | 0.39 |
| 100 | 5 | 1 | 0.00 | 0.00 | 0.11 | 0.01 | 0.88 |
| 100 | 5 | 1.1 | 0.05 | 0.00 | 0.02 | 0.00 | 0.93 |
| 100 | 5 | 1.2 | 0.19 | 0.00 | 0.00 | 0.00 | 0.81 |
| 100 | 5 | 1.3 | 0.44 | 0.04 | 0.00 | 0.00 | 0.56 |
| 100 | 5 | 1.5 | 0.89 | 0.34 | 0.00 | 0.00 | 0.11 |
| 100 | 15 | 0.8 | 0.00 | 0.00 | 0.38 | 0.62 | 0.00 |
| 100 | 15 | 1 | 0.01 | 0.00 | 0.45 | 0.01 | 0.53 |
| 100 | 15 | 1.1 | 0.16 | 0.00 | 0.07 | 0.00 | 0.76 |
| 100 | 15 | 1.2 | 0.67 | 0.01 | 0.00 | 0.00 | 0.33 |
| 100 | 15 | 1.3 | 0.96 | 0.13 | 0.00 | 0.00 | 0.04 |
| 100 | 15 | 1.5 | 1.00 | 0.89 | 0.00 | 0.00 | 0.00 |
| 1,000 | 2 | 0.8 | 0.00 | 0.00 | 0.20 | 0.80 | 0.00 |
| 1,000 | 2 | 1 | 0.01 | 0.00 | 0.62 | 0.00 | 0.37 |
| 1,000 | 2 | 1.1 | 0.23 | 0.00 | 0.12 | 0.00 | 0.64 |
| 1,000 | 2 | 1.2 | 0.80 | 0.01 | 0.00 | 0.00 | 0.19 |
| 1,000 | 2 | 1.3 | 0.99 | 0.19 | 0.00 | 0.00 | 0.01 |
| 1,000 | 2 | 1.5 | 1.00 | 0.95 | 0.00 | 0.00 | 0.00 |
| 1,000 | 4 | 0.8 | 0.00 | 0.00 | 0.00 | 1.00 | 0.00 |
| 1,000 | 4 | 1 | 0.01 | 0.00 | 0.97 | 0.00 | 0.02 |
| 1,000 | 4 | 1.1 | 0.53 | 0.00 | 0.33 | 0.00 | 0.14 |
| 1,000 | 4 | 1.2 | 0.99 | 0.01 | 0.01 | 0.00 | 0.00 |
| 1,000 | 4 | 1.3 | 1.00 | 0.41 | 0.00 | 0.00 | 0.00 |
| 1,000 | 4 | 1.5 | 1.00 | 1.00 | 0.00 | 0.00 | 0.00 |
| 1,000 | 8 | 0.8 | 0.00 | 0.00 | 0.00 | 1.00 | 0.00 |
| 1,000 | 8 | 1 | 0.01 | 0.00 | 0.98 | 0.01 | 0.00 |
| 1,000 | 8 | 1.1 | 0.91 | 0.00 | 0.09 | 0.00 | 0.00 |
| 1,000 | 8 | 1.2 | 1.00 | 0.00 | 0.00 | 0.00 | 0.00 |
| 1,000 | 8 | 1.3 | 1.00 | 0.81 | 0.00 | 0.00 | 0.00 |
| 1,000 | 8 | 1.5 | 1.00 | 1.00 | 0.00 | 0.00 | 0.00 |

How many finds there will be is not known. An earlier check on this corpus, reported but not verified
(`PROTOCOL.md` 16), withheld a tenth of the relations and got about 22% right among 2,000 proposals. A round hides about 1,000 links, a tenth of that, so 2 to 4
finds per 100 are a fair guess at 1,000 places, and a little more at 100. This is a guess by proportion, not a
measurement. If it holds:

* **At 1,000 places** a true gain of a fifth is found "better" in 80% to 99% of tests, and a true gain of a half is found
  to be "by the minimum gain" in 95% or more. No gain at all is called "no gain worth having" in 62% to 97%.
* **At 100 places the test is weak.** A true gain of a fifth is found in 9% to 19%, one of a half in 60% to 89%. Unless
  the gain is large the likely label of the primary comparison is "undecided", and then nothing is changed.
* A true gain of exactly a fifth is never likely to be shown to be one. That takes a true gain of about a half.

**The first mark makes it harder still.** The table does not contain it. In the snapshot of the recovery test the hiding
took no text from about 40% of the links. If those are found at the same rate, so that they give 40% of the finds, this
share of 1,000 drawn tests has a lower end above 0 on them alone:

| K | Finds per 100, better part | True ratio 1.2 | 1.3 | 1.5 | 2 |
|---|---|---|---|---|---|
| 100 | 3 | 0.03 | 0.06 | 0.20 | 0.76 |
| 100 | 5 | 0.05 | 0.13 | 0.42 | 0.95 |
| 100 | 15 | 0.28 | 0.58 | 0.96 | 1.00 |
| 1,000 | 2 | 0.37 | 0.73 | 0.99 | 1.00 |
| 1,000 | 4 | 0.73 | 0.98 | 1.00 | 1.00 |
| 1,000 | 8 | 0.98 | 1.00 | 1.00 | 1.00 |

So a gain that counts can be expected at 1,000 places from a true ratio of about 1.3, and at 100 places only from about
2. The other two marks can lower this further.

100 places stay primary, because that is the list that is served. A test of 1,000 places alone would answer with more
certainty a question that matters less. The label of 1,000 places does not depend on that of 100. More hidden links would
help, but some 21,500 fresh eligible links are to be expected (section 2), and more in a round would thin the graph.

**Made-up vaults** (`coanalysis fusion synthetic-tests`). Each is written to disk, loaded, drawn, checked and scored as a
real snapshot would be. The rows without pages draw outcomes 2,000 times.

| Row | Planted | Must come out |
|---|---|---|
| gain | links that follow both neighbours and words | SN+KW at 1,000 better, without a mark |
| harm | links that follow neighbours alone | both fused lists worse at 1,000 |
| no-signal | links that follow degree and domain | no gain that counts, anywhere |
| leak | links that follow neighbours a little, and words about the linked page that survive hiding | SN+KW at 1,000 seems better, and is marked "leftover wording"; so is any other gain |
| drawn-no-gain | equal finds | "better" and "worse" each in at most 1.25% (and four standard errors) |
| drawn-least-gain | a true gain of exactly a fifth | "by the minimum gain" and "no gain worth having" each in at most 1.25% |
| drawn-gain | half as many finds again | better in 95%, by the minimum gain in 80% |
| drawn-harm | three quarters of the finds | worse in 80%, better never |

Every row came out so with the code of this draft, on 31 December 2026. The table itself is made again for registration.
**One result was not planted.** In the harm row both fused lists found more than SN at 100 places (82 and 102 against 46),
although words say nothing about links there and KW and TS found none; at 1,000 places both were far worse. The likely
reason, which was not tested, is that the first pairs of SN are pairs of pages with very many links, and that ranks take
away their lead. See section 8.

`fusion freeze` refuses a table that is not of the frozen code, or in which a row failed or is missing. The lists are
also held, in the kit's tests, against a slow reference written from this text, on small made-up graphs.

## 7. Steps, seed and log
The mechanics are those of the screen (its sections 4 and 10), with the same code: the seed is the first 8 bytes of
SHA-256 of `coanalysis-fusion-1|<commit>|<code digest>|<round>|<value>`; the commit is the last one on the branch that
changed this file, the kit, the parser or the two shared crates; the round of the drand beacon "quicknet" is the first at
or after GitHub's time for that push plus 6 hours; a push of more than one commit, a rewritten branch and a merge that
sets the rules back are refused. Branch: `coanalysis/fusion-test` of `github.com/DreamLab-AI/VisionClaw`. Log:
`results/coanalysis-fusion-1/fusion-runs.jsonl`.

| Step | Public first | Then |
|---|---|---|
| `freeze` | rules, code, table of section 6 | `fusion-freeze.json`: seed, source, snapshot, code, machine |
| `prepare` | the freeze; the line `listing`, pushed by whoever runs the test | the links to hide, and the checks; `checks-failed` if one fails |
| `score` | the line `scoring` with a digest of the draw, pushed by the program | the report, pushed with the line `complete` |
| `void` | – | the line `void` with one of three reasons: the program fails, data lost, the owner ends it |

* **One run.** After `complete` or `void` this question is not run again, on this snapshot or another. `void` spends it.
* **Nothing is scored before `scoring` is public.** If the program stops after that, the same command goes on: same code,
  seed and draw, so the same report. A `scoring` line that neither `complete` nor `void` follows is to be read as a
  result that was seen and not published.
* After a failed check a repair needs a new freeze. After three the owner decides.
* **What is published:** counts, rates, intervals, labels, digests. No page, title or pair. A count from 1 to 4 is printed
  as `<5`, and a figure that would give it away is held back. How many pairs were seen before is not published. What
  each hidden link came to stays in the private folder.
* Any change of the kit changes its code digest, and with it the seed.

## 8. What it cannot show
* That a link is true, new or useful, or that either list is good. All of them may be poor.
* Anything about pairs that are not recorded. A list that finds good unrecorded links loses places to them here.
* Anything about another corpus. One corpus, largely written by tools, may favour words and neighbours in its own way. On
  the set of encyclopaedia pages of the exploratory analysis, where pages have few links, text similarity alone was
  better than SN+KW.
* Why a fused list is better. At 100 places a second method that knows nothing of links can still help, by pushing pairs
  of pages with very many links off the top (section 6). A gain there is a gain of the list. It does not show that
  keywords add something that shared neighbours lack, and there is no control for it.
* That another fused rule, a weighted one, or three parts would do no better. One rule is tested.
* What a list would do with many links missing. Each round hides about one in a hundred.
* That eligible links stand for all. Derivable links, links of pages with an equivalent, and many links of the largest
  pages are not hidden.

## 9. Before registration
1. The owner decides that the test shall run, and accepts the minimum gain, K and the stop rule.
2. A reviewer who did not write this attacks the text and the kit. What is mended is mended before the push.
3. The table of section 6 is made with the final code and committed as
   `results/coanalysis-fusion-1/fusion-synthetic-tests.md`.
4. The digest of the list of pairs seen before is filled in, from the private list that the screen used.
5. The status line is changed to `Status: REGISTERED`, as the **last** commit, and pushed alone.
6. After 6 hours: the clone of the corpus at the commit that `fusion source` prints, then `freeze`, soon. The longer the
   wait, the more room there is for a commit with a false date.

**Not enforced.** Committer times can be set by hand: somebody with the right to push to the corpus could add a commit
dated before T after the seed is out. Whoever takes the snapshot late has more such room, so the time of the freeze is
part of the public record. Somebody could also dislike a seed and push another change. The history would show it, and
`freeze` prints how many registering commits there were.

## 10. Changes after registration
None. This is a draft.
