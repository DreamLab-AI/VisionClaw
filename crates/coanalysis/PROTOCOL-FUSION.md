# Protocol: is a fused list better than its best part? (test `coanalysis-fusion-1`)

Status: DRAFT, not registered

> **Nothing may be run on real data under this text.** The kit reads the status line above and refuses. Section 9 says
> what registration needs. "`PROTOCOL.md` n" is a section of the recovery test `coanalysis-1`, and "the screen" is
> `PROTOCOL-MODEL-SCREEN.md`. Records: ADR-2275, ADR-2276. No page is named here.

**Who made this.** The rules and the kit are the work of language-model sessions directed by the owner of the corpus.
Those sessions had seen the results of the recovery test, of the screen, and of an exploratory analysis on the pairs of
the recovery test, whose run is spent. **That analysis tried four fused rankings.** SN+KW was picked because it was the best
of them by the overall ranking; by another measure SN+TS was. That is why the rule needs a test on links that were not
used to choose it. What was changed in the kit after results on made-up data were seen stands in section 11.

## 1. Question
**When recorded links are hidden, does one list of 1,000 pairs fused from shared neighbours (SN) and keyword search (KW)
serve at least a fifth more of them than the SN list and than the KW list, and is that due to the words of the pairs?**

It is not a test of discovery. A hidden link is one that the corpus already records. No person judges anything, and no
pair that the corpus does not record is said to be right or wrong. **Nothing is promoted by it**: no candidate, no
method, no interface. It counts for none of the points of ADR-2276 but the comparison with the best simple method, and
for that only as recovery.

*Why the list and not the overall ranking.* The exploratory gain was in the overall ranking: SN+KW 0.871, SN 0.811, KW
0.800, where 0.5 is chance. Among the first 2,000 of 20,000 matched pairs it was 1.5% more links, and among the first
100 there were three fewer. Nobody reads an overall ranking. People read the first pairs of a list.

**Nothing is decided about lists of 100**, though the screen served lists of that length. Such a list finds too few hidden
links. In a review's simulation of the first draft a true gain of a fifth was called "better" in 10% to 17% of tests at 100
places, and even 60,000 hidden links would have raised that only to 65% to 68%; the corpus had 34,067 eligible ones. A
corpus of this size cannot answer the question for lists of 100.

## 2. Data
**A new snapshot**, public pages only, loaded as in `PROTOCOL.md` 3.

* **Which commit.** Let T be the second at which the beacon round of section 7 is due: 6 hours after GitHub recorded the
  registering push. The snapshot is **the head of the branch `main` of the corpus repository at T, as GitHub recorded the
  pushes**: what the last push with a time of GitHub's not after T left there. The times that commits carry count for
  nothing. T is known when the rules are pushed, and the seed is not known before T.
* **How it is found.** `fusion source` and `fusion freeze` ask GitHub's list of repository activity. If its answer does not
  reach back to T, is not in order, or cannot be read, they refuse; there is no second way. The SHA-256 of the answer is in
  the freeze. The answer itself names who pushed, and stays in the private folder.
* **Who can move it.** Whoever may push to `DreamLab-AI/visionGraph` can add commits until T: the owner, anybody else with
  write access, and every tool and workflow that holds a token of theirs. This kit cannot see who that is. After T nobody can
  change what GitHub recorded by then. Waiting for T hides the seed, not the corpus.
* **How it is taken.** A whole clone, checked out at that commit, with no other file in it. Any changed, added or ignored
  file is refused.
* **What is recorded.** In the freeze: the commit, T and the snapshot digest. In the report: pages, linked pairs,
  eligible pairs, those added since the recovery test, links matched, links hidden, those whose hiding took no text, those
  in the pool, and the smallest pool. The snapshot of the recovery test is refused by its digest.

**Links used before are left out.** A new snapshot of the same corpus holds mostly the same links, and the fused rule was
chosen on 10,000 of them. So no link that the recovery test scored or tried is hidden here. The list is the one that the
screen uses; its salted digest stands below, and the kit refuses another list.

Seen-pairs digest: to be filled in

**Links added since the recovery test are not hidden either.** A person or a tool may have added them from a bundle, a
search or a list of similar pages, and then they favour SN, KW or TS by construction. Only a link that the snapshot of the
recovery test already had can be hidden. The kit reads that snapshot beside the new one and refuses any other in its
place. How many eligible links were added is reported; they are not scored. They stay in the graph as neighbours, and that
may still help SN a little.

What is left is **links that no test has scored, not a fresh corpus**: in the main the reserved pairs of `PROTOCOL.md`
4.4 as they stand in the new snapshot. 21,578 were reserved. On the old snapshot they would be a valid alternative with
less to say: the text and links around them would be exactly those on which the rule was chosen. They are not used so.
Limits:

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
| **SN+KW** | the registered comparison, at 1,000 places |
| SN+TS | reported beside it, without a label |
| SN, KW, TS, NL | the single methods |
| SN + exchanged KW; SN + exchanged TS | the control for the words (below) |
| SN with ties by KW; KW with ties by SN | figures on ties (section 5) |

**The control for the words.** KW falls as pages have more links. That alone lets SN+KW push pairs of pages with very many
links down the list, and hidden links are then found that have nothing to do with the words. So the question is whether the
words *of the pair* add anything.

* In each round the KW scores are exchanged at random among **pairs of equal SN and of the same band of NL**,
  `floor(log2(NL + 1))`. The exchanged scores are fused with SN by the same rule and served in the same way.
* 20 such exchanges are made for each round, each with a stream of its own of the seed. The finds of the control are the mean
  of the 20. The same is done with TS for SN+TS.
* *Why not a simpler exchange.* Random scores, or KW exchanged over the whole pool, lose what KW knows of the number of
  links. As the second part they do worse than SN alone (in the review's harm vault 25 and 16 finds at 100 places against
  49, where SN+KW had 77). SN+KW would beat such a control even where words say nothing. Exchanged among pairs
  of equal SN alone, KW found 27. Only the exchange within SN *and* NL keeps that knowledge (79) and takes away just the
  words of the pair.

**What is served.** Going down an order, a pair is passed over if `PROTOCOL.md` 4.3 excludes it, or if one of its pages
is in 5 pairs of this list already (the screen's rule). Whether a pair is derivable is worked out without the links
hidden in the round. The other rules of the screen concern what can be shown to a model, and are not used.

## 4. Measure and labels
**Hiding in rounds.** Eligible fresh links are shuffled and matched with unlinked pairs as in `PROTOCOL.md` 4.4 and 5,
until 20,000 are matched or the list ends. Matching serves the leak checks and the secondary measure. The matched links
are put into **20 rounds of at most 1,000**, each into the emptiest round that has room and holds neither of its pages, so
that all rounds are of about one size. **Below 10,000 links in rounds the test is over**, unscored: the program pushes
`void` with the reason "too few links". That is no failed check, and there is no second try. A link that finds no room,
as on pages with very many links, is not hidden, and is counted.

In a round no page loses more than one link. So each hidden link is seen just as in the recovery test: hidden alone. The
program compares the scores of every hidden pair with those of the recovery test's own view and stops if one differs.
About 1% of the links are out in a round, so the rest of the graph is nearly whole.

**K is 1,000.** That is the most that a group could read. The finds, gains and intervals at 100 are reported without a label:
nothing is decided about them (section 1). The shorter list is the beginning of the longer.

**Finds.** A hidden link is found by a list if it is among its first K pairs in the round in which it is hidden. Finds
are added up over the rounds and given per 100 places. An unlinked pair in a list counts as a miss, though it may be a
good link that nobody has recorded.

**Gain.** `F − c·P`, with `F` the finds of the fused list and `P` those of a part. `c = 1` asks for a gain, `c = 1.2` for
the minimum gain. Link `i` contributes `a_i − c·b_i`, less the mean of that over all hidden links. The variance is the
largest of three: that of unrelated links; that with the links of one page together, as in the screen; and that between
the rounds, whose links compete for the same places.

**One comparison is registered:** SN+KW at 1,000 places. It has to beat **both** SN and KW. A lower end is one-sided at 97.5%
(1.960 standard errors): the weaker of two statements decides, so nothing is shared between them. An upper end is at 98.75%
(2.241), as falling short of either part is enough. SN+KW at 100 and SN+TS at both lengths are reported with the same
figures and ends, **without a label or a mark**. Nothing follows from them, whatever they show.

**Minimum gain: a fifth more finds than each part.** Then 83 pairs hold what 100 held before. A fused list needs a
second index, a pool and one more thing to explain, and less than that would not repay it. It is a ratio because the
number of finds depends on how many links are hidden, which is a choice of this test. It was not taken from the
exploratory figures, which at the head of the list are far below it (+1.5% and −3%).

The first of these labels that fits is given:

| Label | When |
|---|---|
| too few found to compare | neither the fused list nor a part found 50 in all rounds |
| **worse than its best part** | the upper end of the gain over one part is below 0 |
| **better by the minimum gain** | with `c = 1.2`, the lower ends over both parts are above 0 |
| **better, but by less than the minimum gain** | with `c = 1`, the same, and with `c = 1.2` the upper end over one part is below 0 |
| **better, but not shown to be by the minimum gain** | with `c = 1`, both lower ends are above 0, and nothing more is known |
| **no gain worth having** | with `c = 1.2`, the upper end over one part is below 0 |
| **undecided** | anything else; this is not evidence of no gain |

**Marks**, on any label that says "better":

| Mark | When |
|---|---|
| the words are not shown to add to it | the gain over the control of section 3 has no lower end above 0, at the same 97.5% |
| may rest on leftover wording | on the hidden links that lost no text, the relative gain over SN or over KW is less than half of that on all links |
| not the best simple method | the gain over TS or over NL has no lower end above 0 |
| may be a trace of how the corpus was made | the recovery test's own mark: SN does as well on links shuffled within domain and tool (`PROTOCOL.md` 8.3, S3) |

The second compares points, not ends: on fewer than half of the links a lower end would throw away true gains. The finds on
the links that lost no text are published. The last is all but settled beforehand: in the recovery test SN had 0.8186
against 0.5062 on the links so shuffled. If the shuffle does not mix, nothing is known, no mark is set, and the report says
"not known".

**The claim holds only if SN+KW at 1,000 is "better by the minimum gain" and has no mark.** "Better" by less, or not shown
to be by as much, does not count.

**Secondary: the overall ranking.** `A` of `PROTOCOL.md` 2 on the matched pairs, for the four single methods and the two
fused ones, with the fused ranks taken over those pairs as in the exploratory analysis, and 95% intervals from the page
bootstrap. It has no label. It cannot rescue or sink the primary claim.

**Stop rule.** Unless the claim holds, the fused list is not put in the place of a single one. If it holds, that is said of
lists of 1,000 alone, and it only makes the fused list the simple method that others have to beat in recovery. Nothing is
decided about lists of 100. If SN+TS does well and SN+KW does not, nothing is changed either: SN+TS was not registered.
**"Undecided" and "too few found" say nothing for or against fusion, and are not a reason for another run.**

## 5. Leaks
**Before any score**, the checks of `PROTOCOL.md` 7.1 to 7.4 on all matched pairs, with their plants: balance of what was
removed, the gap classifier, the search for remaining names, and whether planted leaks are caught. If one fails, nothing
is scored. **With the scores**, the shuffles of `PROTOCOL.md` 8.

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
**Drawn outcomes** (`coanalysis fusion power`) for the registered comparison: 19,500 hidden links spread evenly over the
rounds; finds with page effects as in the screen's simulation (30% of the variance); the weaker part at 80% of the better
one; a fused list that shares half of the rest with its parts; 40% of the links without loss of text and found like the
others. The control is drawn too: 20 exchanged lists that know the pages and SN but not the words. It has none, 40% or 70%
of the gain; in the first draft's gain vault it had 43%. Share of 1,000 tests:

| Finds per 100, better part | True ratio | Control has of the gain | Better, any label | By the minimum gain | No gain worth having | Worse | Better, no mark | **The claim holds** |
|---|---|---|---|---|---|---|---|---|
| 2 | 1.0 | – | 0.02 | 0.00 | 0.71 | 0.01 | 0.01 | **0.00** |
| 2 | 1.2 | 0 | 0.87 | 0.02 | 0.01 | 0.00 | 0.77 | **0.02** |
| 2 | 1.2 | 0.4 | 0.86 | 0.02 | 0.01 | 0.00 | 0.55 | **0.02** |
| 2 | 1.2 | 0.7 | 0.86 | 0.01 | 0.01 | 0.00 | 0.18 | **0.01** |
| 2 | 1.3 | 0 | 0.99 | 0.27 | 0.00 | 0.00 | 0.94 | **0.27** |
| 2 | 1.3 | 0.4 | 0.99 | 0.27 | 0.00 | 0.00 | 0.88 | **0.27** |
| 2 | 1.3 | 0.7 | 0.99 | 0.26 | 0.00 | 0.00 | 0.33 | **0.17** |
| 2 | 1.5 | 0 | 1.00 | 0.98 | 0.00 | 0.00 | 0.99 | **0.98** |
| 2 | 1.5 | 0.4 | 1.00 | 0.98 | 0.00 | 0.00 | 1.00 | **0.98** |
| 2 | 1.5 | 0.7 | 1.00 | 0.97 | 0.00 | 0.00 | 0.71 | **0.71** |
| 4 | 1.0 | – | 0.02 | 0.00 | 0.97 | 0.01 | 0.00 | **0.00** |
| 4 | 1.2 | 0 | 0.99 | 0.01 | 0.00 | 0.00 | 0.96 | **0.01** |
| 4 | 1.2 | 0.4 | 0.99 | 0.02 | 0.00 | 0.00 | 0.90 | **0.02** |
| 4 | 1.2 | 0.7 | 0.99 | 0.02 | 0.01 | 0.00 | 0.34 | **0.02** |
| 4 | 1.3 | 0 | 1.00 | 0.53 | 0.00 | 0.00 | 1.00 | **0.53** |
| 4 | 1.3 | 0.4 | 1.00 | 0.53 | 0.00 | 0.00 | 1.00 | **0.53** |
| 4 | 1.3 | 0.7 | 1.00 | 0.52 | 0.00 | 0.00 | 0.65 | **0.44** |
| 4 | 1.5 | 0 | 1.00 | 1.00 | 0.00 | 0.00 | 1.00 | **1.00** |
| 4 | 1.5 | 0.4 | 1.00 | 1.00 | 0.00 | 0.00 | 1.00 | **1.00** |
| 4 | 1.5 | 0.7 | 1.00 | 1.00 | 0.00 | 0.00 | 0.97 | **0.97** |

"Better, no mark" and "the claim holds" take in the mark of the control and that on leftover wording. The other two marks
are not simulated and can only lower them. With two parts that are equally good every chance is lower: by the review's
simulation 67% in place of 80% for a true gain of a fifth at 2 finds per 100, at the levels of the first draft.

How many finds there will be is not known. An earlier check on this corpus, reported but not verified
(`PROTOCOL.md` 16), withheld a tenth of the relations and got about 22% right among 2,000 proposals. A round hides about
1,000 links, a tenth of that, so 2 to 4 finds per 100 are a fair guess. This is a guess by proportion, not a measurement.

* **A true gain of 30% is shown to be worth having, without a mark, in 17% to 27% of tests at 2 finds per 100 and in 44% to
  53% at 4.** That is far below 70%. The usual outcome is then "better, but not shown to be by the minimum gain".
* A true gain of a half is shown in 71% to 98% of tests at 2 finds per 100, and in 97% or more at 4.
* A true gain of exactly a fifth is almost never shown to be one (1% to 2%), as it must not be.
* Equal finds are called "no gain worth having" in 71% and 97%, and the claim held in none of 1,000 tests.

**Made-up vaults** (`coanalysis fusion synthetic-tests`). Each is written to disk, loaded, drawn, checked and scored as a
real snapshot would be. In these rows **every** comparison is given its label and marks, at 100 places too, so that a false
gain shows wherever it is. The rows without pages draw outcomes 2,000 times.

| Row | Planted | Must come out |
|---|---|---|
| gain | links that follow both neighbours and words | the claim holds |
| harm | links that follow neighbours alone | both fused lists worse at 1,000; no gain without a mark, of any size, at 100 |
| no-signal | links that follow degree and domain | no gain without a mark, anywhere |
| leak | links that follow neighbours a little, and words about the linked page that survive hiding | SN+KW at 1,000 seems better and is marked "leftover wording"; no gain without a mark elsewhere |
| drawn-no-gain | equal finds | "better" and "worse" each in at most 2.5% (and four standard errors) |
| drawn-least-gain | a true gain of exactly a fifth | "by the minimum gain" and "no gain worth having" each in at most 2.5% |
| drawn-gain | half as many finds again | better in 95%, by the minimum gain in 80% |
| drawn-harm | three quarters of the finds | worse in 80%, better never |

**The vaults of the table are not those on which the kit was made.** Their seed is the first 8 bytes of SHA-256 of
`coanalysis-fusion-1 vaults|<commit>`, with the last commit that changed the code (`--fresh`). Whoever makes that commit
could make it again until they liked the table; the program cannot see that, and this text says that it was not done.
`fusion freeze` refuses a table that is not of the frozen code and of that seed, or in which a row failed or is missing.
The table for this draft stands in section 11, whatever it shows.

The lists are also held, in the kit's tests, against a slow reference written from this text, on small made-up graphs,
with wikilinks, with title words that 50 and 51 pages hold, and with the exchanged lists.

## 7. Steps, seed and log
The mechanics are those of the screen (its sections 4 and 10), with the same code: the seed is the first 8 bytes of
SHA-256 of `coanalysis-fusion-1|<commit>|<code digest>|<round>|<value>`; the commit is the last one on the branch that
changed this file, the kit, the parser or the two shared crates; the round of the drand beacon "quicknet" is the first at
or after GitHub's time for that push plus 6 hours; a push of more than one commit, a rewritten branch and a merge that
sets the rules back are refused. Branch: `coanalysis/fusion-test` of `github.com/DreamLab-AI/VisionClaw`. Log:
`results/coanalysis-fusion-1/fusion-runs.jsonl`.

| Step | Public first | Then |
|---|---|---|
| `freeze` | rules, code, table of section 6 | `fusion-freeze.json`: seed, source, snapshot, code, machine; the line `frozen` |
| `prepare` | the freeze and the line `frozen`; the line `listing`, pushed by whoever runs the test | the links to hide, and the checks; `checks-failed` if one fails; `void` if there are too few links |
| `score` | the line `scoring` with a digest of the draw, pushed by the program | the report, pushed with the line `complete` |
| `void` | – | the line `void` with one of four reasons: the program fails, data lost, the owner ends it, too few links |

* **The seed hardly changes the result.** On the gain vault three seeds gave the same labels, with finds within 7% of each
  other at 1,000. Whoever has a snapshot could work the result out before the push, and nothing public would show it.
  **Nobody has: no list, score or count of finds was made from any real snapshot for this test.** The sessions that wrote
  the rules and the kit say so of themselves; the owner confirms it of everybody else before the push (section 9). The seed
  keeps the draw from being chosen, and no more.
* **A rehearsal is not a way round.** `--rehearsal` takes only a folder with the file `SYNTHETIC`. It refuses one that lies in
  a git clone with the corpus, or a repository of its name, as any remote; the known snapshot by its digest; and whatever has
  its number of pages and of linked pairs to 2%. The number of pages alone decides nothing, as the made-up vaults of full
  size have 9,900 too. This stops a mistake. **It does not stop somebody who means it**: a copy without its git folder that
  has grown by a few per cent passes, and so does a changed kit.
* **One run, and one share of error for all.** After `complete` or `void` this question is not run again, on this snapshot or
  another. **Any later test of a fused list on this corpus, with another K, weight or part, names this one and its outcome,
  and shares the 5% with it.**
* **Every freeze, failed check and void is in the public log.** A freeze that is not pushed is not seen there; `prepare`
  refuses it.
* **No merge of `main` into the branch after the registering push**, nor any other commit there but those of the
  steps. A merge that brings a change of the kit, the parser or the shared crates moves the registering commit. `prepare`
  then refuses the freeze. A merge that changes none of these does no harm, and is forbidden all the same.
* **Nothing is scored before `scoring` is public.** If the program stops after that, the same command goes on: same code,
  seed and draw, so the same report. A `scoring` line that neither `complete` nor `void` follows is to be read as a
  result that was seen and not published.
* After a failed check a repair changes the code. So it needs a new push, and with it a new T, seed, snapshot, table
  and freeze. After three failed checks the owner decides.
* **What is published:** counts, rates, intervals, labels, digests. No page, title or pair. A count from 1 to 4 is printed
  as `<5`, and a figure that would give it away is held back. An interval gives away how many links two lists share, so the
  gain over a part is held back if fewer than 5 links were found by one of the two alone, or by both. The label is still
  given. How many pairs were seen before is not published. What each hidden link came to stays in the private folder.
* Any change of the kit changes its code digest, and with it the seed. Drafts of this text that were pushed count among the
  registering commits that `freeze` prints.

## 8. What it cannot show
* That a link is true, new or useful, or that either list is good. All of them may be poor.
* Anything about pairs that are not recorded. A list that finds good unrecorded links loses places to them here.
* Anything about another corpus. One corpus, largely written by tools, may favour words and neighbours in its own way. On
  the set of encyclopaedia pages of the exploratory analysis, where pages have few links, text similarity alone was
  better than SN+KW.
* Anything about lists of 100, or about SN+TS (sections 1 and 4).
* **That there is no gain, if the claim does not hold.** A true gain of 30% would be missed in about half of tests or more
  (section 6). Only a gain of about a half is likely to be shown.
* For certain, why SN+KW gains. If the claim holds, that speaks for the words of the pairs, against SN and the rough number
  of links alone. It does not prove it. **The control is a little too kind to the words.** Its bands of NL are a factor of
  two wide, and KW still knows the number of links within a band. In the harm vault, where words say nothing, SN+KW found
  264 against 232 for the control at 1,000 places, and 84 against 71 at 100. With pairs of exactly equal NL that surplus
  was gone (266 and 89). But then the cells are so small that hardly anything is exchanged, and the planted gain of the
  gain vault was not seen either (1,078 against 1,061, where the bands give 898). So the bands stay. A gain over the
  control of about a seventh may come from the number of links alone.
* That another fused rule, a weighted one, or three parts would do no better. One rule is tested.
* What a list would do with many links missing. Each round hides about one in a hundred.
* That eligible links stand for all. Derivable links, links of pages with an equivalent, and many links of the largest
  pages are not hidden.

## 9. Before registration
1. The owner decides that the test shall run, and accepts the minimum gain, K = 1,000 and the stop rule.
2. **The owner confirms that nobody has made a list, a score or a count of finds from a real snapshot for this test**, and
   says here who may push to the corpus repository.
3. It is seen that GitHub's list of activity for the corpus repository can be read, with the ignored test
   `github_tells_of_the_pushes_to_the_corpus`. No page is read by it. If the repository is not public, the variable
   `COANALYSIS_GITHUB_TOKEN` must hold a token that may read it. This was not tried for the draft. If it cannot be read, the
   rule of section 2 is replaced **before** registration by this one: the head of `main` in GitHub's first answer after T,
   with the digest of the answer published; and the kit is changed to it.
4. A reviewer who did not write this reads the mended text and kit.
5. `main` is merged for the last time. That may change the frozen code.
6. If the code is still that of section 11, its table is committed as
   `results/coanalysis-fusion-1/fusion-synthetic-tests.md`. Otherwise a table is made with `--fresh`, once, and is published
   whatever it shows.
7. The digest of the list of pairs seen before is filled in, from the private list that the screen used.
8. The status line is changed to `Status: REGISTERED`, as the **last** commit, and pushed alone.
9. After 6 hours: a clone of the corpus at the commit that `fusion source` prints, and `freeze`, soon: GitHub's answer goes
   back 100 pushes.

**Not enforced.** Somebody with the right to push can change the corpus until T, and could know what the change does to the
result (section 7). Somebody could also dislike a seed and push another change of the kit. The history would show it, and
`freeze` prints how many registering commits there were.

## 10. Changes after registration
None. This is a draft.

## 11. What was changed after results on made-up data, 31 December 2026
Nothing here comes from the corpus.

**First table, of the first draft's code, on the vaults of the tests.** Finds at 100 and at 1,000 places:

| Row | SN+KW | SN | KW | SN+TS | TS | Labels at 1,000 | Came out as planted |
|---|---|---|---|---|---|---|---|
| gain | 130 / 481 | 145 / 716 | 10 / 98 | 67 / 375 | 2 / 24 | both worse | **no** |
| harm | 82 / 262 | 46 / 1,134 | 0 / 2 | 102 / 424 | 0 / 5 | both worse | yes |
| no-signal | 4 / 58 | 8 / 73 | 1 / 6 | 7 / 53 | 1 / 3 | undecided; no gain worth having | yes |
| leak | 22 / 200 | 3 / 41 | 0 / 4 | 3 / 86 | 0 / 3 | too few found | yes, but for want of finds |

**What was changed then, with these figures in view:**
1. The *gain* vault got topics of 20 pages, not 50, and bodies in which 60%, not 30%, of the words are of the topic.
   Before, the fused list lost there.
2. The *leak* vault lost its links by domain, so that the false gain is large enough to be labelled and marked.
3. The *scoring* once: a comparison is labelled if the fused list **or** a part found 50, not only if a part did.

With these changes all rows came out as planted. The harm row had a gain without a mark at 100 places that was not asked
about, and the draft said that it had no control for it.

**What was changed after the review of 31 December 2026:** the control for the words and its mark; one registered comparison
at 1,000 places; the source by GitHub's record; links added since are not hidden; the mark on leftover wording; the label
"better, but by less than the minimum gain"; links spread evenly over the rounds; more figures held back; the harm row is
asked about 100 places too. The code was then tried on the vaults of the tests: all four rows with
pages came out as planted at the first try, and nothing was changed for them. In the harm row the gains at 100 places got the
mark of the control. On these vaults, too, the control was tried with pairs of exactly equal NL (section 8); it was not
adopted. After that only a test was added.

**One table with the final code, on fresh vaults.** It was made once.

All rows came out as planted. **It does not show the mark of the control at work:** in its harm row SN alone found more at 100
places than in the earlier vaults (69), and no list was called better there. That mark was seen in the harm row only on the
vaults of the tests, and in the kit's own tests. "Shuffled" is the control of section 3.

Code `aa1bf0e8a762266c952a9fa0f8ccbc00b17588b08d1a04c94033011f1ef29cf8`, as in `fusion-freeze.json`. Nothing here comes from the corpus.
Vault seeds from commit `cf053de11e39610b1110e25f773fe16f35a77e1f`, the last that changed the code.

| Row | Pages | Found | Passes |
|---|---|---|---|
| gain | 9900 | leak checks failed: [] (as planted)<br>19503 links hidden, 13793 without loss of text; smallest pool 4392572<br>SN+KW at 1000: 1108 found, SN 782, KW 218, shuffled 938; without loss of text 800, 568 and 133: better by the minimum gain (as planted)<br>SN+KW at 100: 316 found, SN 47, KW 44, shuffled 241; without loss of text 228, 37 and 28: better by the minimum gain<br>SN+TS at 1000: 1102 found, SN 782, TS 70, shuffled 963; without loss of text 802, 568 and 51: better by the minimum gain<br>SN+TS at 100: 228 found, SN 47, TS 2, shuffled 193; without loss of text 166, 37 and 2: better by the minimum gain | yes |
| harm | 9900 | leak checks failed: [] (as planted)<br>19497 links hidden, 13784 without loss of text; smallest pool 4372800<br>SN+KW at 1000: 264 found, SN 1132, KW 2, shuffled 236; without loss of text 197, 809 and 2: worse than its best part (as planted)<br>SN+KW at 100: 74 found, SN 69, KW 2, shuffled 74; without loss of text 57, 48 and 2: undecided (as planted)<br>SN+TS at 1000: 349 found, SN 1132, TS 6, shuffled 394; without loss of text 252, 809 and 6: worse than its best part (as planted)<br>SN+TS at 100: 89 found, SN 69, TS 0, shuffled 91; without loss of text 63, 48 and 0: undecided (as planted) | yes |
| no-signal | 9900 | leak checks failed: [] (as planted)<br>19420 links hidden, 13790 without loss of text; smallest pool 4932289<br>SN+KW at 1000: 41 found, SN 66, KW 6, shuffled 35; without loss of text 31, 52 and 3: worse than its best part (as planted)<br>SN+KW at 100: 7 found, SN 10, KW 1, shuffled 5; without loss of text 4, 10 and 1: too few found to compare (as planted)<br>SN+TS at 1000: 46 found, SN 66, TS 4, shuffled 37; without loss of text 36, 52 and 1: no gain worth having (as planted)<br>SN+TS at 100: 3 found, SN 10, TS 0, shuffled 5; without loss of text 3, 10 and 0: too few found to compare (as planted) | yes |
| leak | 9900 | leak checks failed: [] (as planted)<br>19260 links hidden, 8889 without loss of text; smallest pool 4929058<br>SN+KW at 1000: 220 found, SN 37, KW 4, shuffled 15; without loss of text 21, 21 and 0: better by the minimum gain [may rest on leftover wording] (as planted)<br>SN+KW at 100: 17 found, SN 2, KW 1, shuffled 2; without loss of text 2, 1 and 0: too few found to compare (as planted)<br>SN+TS at 1000: 81 found, SN 37, TS 1, shuffled 26; without loss of text 15, 21 and 0: better by the minimum gain [may rest on leftover wording] (as planted)<br>SN+TS at 100: 10 found, SN 2, TS 0, shuffled 2; without loss of text 4, 1 and 0: too few found to compare (as planted) | yes |
| drawn-no-gain | 0 | called better: 2.4% (as planted)<br>called worse: 0.7% (as planted)<br>called no gain worth having: 96.0% | yes |
| drawn-least-gain | 0 | called better by the minimum gain: 2.1% (as planted)<br>called no gain worth having: 0.4% (as planted)<br>called better: 99.5% | yes |
| drawn-gain | 0 | called better: 100.0% (as planted)<br>called better by the minimum gain: 100.0% (as planted) | yes |
| drawn-harm | 0 | called worse: 100.0% (as planted)<br>called better: 0.0% (as planted) | yes |
