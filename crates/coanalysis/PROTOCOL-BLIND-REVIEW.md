# Protocol: blind review of missing links by the simple methods (review `coanalysis-blind-1`)

> **DRAFT, NOT REGISTERED: nothing may be prepared under it.** On 30 December 2026 a review of the first text found
> that it must not be registered, and the owner decided that language models screen first (`PROTOCOL-MODEL-SCREEN.md`,
> another question with its own rules). This text has the faults of that review mended and waits. Before it can be
> registered, three things are needed: the owner's answers to section 15, an amendment of ADR-2276 point 3 (section 8),
> and a kit. The kit written for the first text (one HTML file per reviewer, reader of verdicts) is in commit `1f4744602`
> and was taken out: its list, interval, seed and log did not follow these rules. It must be built anew on the parts
> that now serve the screen.

Governing record: ADR-2276. The recovery test that allowed this review is `PROTOCOL.md`, run `coanalysis-1`;
"`PROTOCOL.md` n" below is a section of it. Candidate kind: (c), the missing link. Corpus: public pages only. Counts only
appear here; no page is named. When this is registered, changes go only in Deviations (section 16).

## 1. What this review settles
The recovery test showed that shared neighbours (SN), keyword search (KW) and text similarity (TS) find hidden recorded
links again. That says nothing about the pairs they propose which are **not** recorded. This review asks people.

| ADR-2276 point | This review | Still open |
|---|---|---|
| 2 simple methods | Compares SN, KW, TS and NL | NM (section 3) |
| 3 passing | Finds which simple method sets the bar. **Nothing can pass in it**: every method in it is a simple one | The pass of a discovery method |
| 5 false finds | The share of each list of 150 that is not confirmed by a source, with its interval | Any other length of list |
| 8 novelty, reviewers | D3, D4 and D2 by reviewers; two reviewers, tie-break, agreement | D5 |
| 9 rules first | Settled for this question | – |

**The screen by models** settles nothing here. Its answers count for no measure of this review, and nobody who saw them may
review.

**Kinds.** This registration covers (c). Open chains (e) are the pairs of (c) whose pages are of two domains and share a
neighbour: they are counted apart, and no label rests on them, because their number in a list cannot be set beforehand.
Conflicts (a), missing steps (b) and unexpected links (d) are left to a later registration. They come from exact rules
and not from ranking methods, they ask reviewers other questions, and `NL` is no comparison for them. One question with
one answer sheet is the smaller and cleaner test.

## 2. Question
- **Question.** Do people who do not know where a pair comes from judge more of the first 150 pairs of a method to be
  right missing links than of the first 150 pairs by number of links (NL), and than of random unlinked pairs?
- **Primary measure.** `s_m`, the share of items judged right (section 8) in the list of method `m`. Gains `s_m − s_NL`
  and `s_m − s_random`, for `m` in {SN, KW, TS}.
- **A "yes" would show** that on this corpus the first pairs of the method are more often links worth recording, by the
  judgement of these reviewers, than those of the simplest method. **It would not show** that the links are true, new
  or useful, that a method is a discovery method, or that the interface helps anybody (section 14).

## 3. Arms

| Arm | Items | What it is |
|---|---|---|
| SN, KW, TS | 150 each | The first pairs by each method that the recovery test labelled *recovers* |
| NL | 150 | The first pairs by number of links, the simplest method |
| Random | 100 | Unlinked pairs, each built for a recorded link by the matching of `PROTOCOL.md` 5 |
| Known true | 100 | The recorded links that those pairs were built for, hidden as in `PROTOCOL.md` 4.1 |

- The methods, their candidate set, scores and order are those of `PROTOCOL.md` 6 and of the `bundle` command. Ties are
  broken by the seed.
- A pair that several arms propose is one item. It is judged once and counts in each of them. So there are at most 800
  items, and fewer where the lists overlap.
- **At most 5 pairs a page.** Going down each method's order, a pair is passed over if either page already has 5 pairs in
  that list. The same rule holds for every method. The report gives, for each list, the rank of its last pair, the pairs
  passed over by each rule, and a table of pairs shared between lists.
- Each share describes that list of that length on this snapshot, and nothing below it. The list is read whole, so it is
  no sample of "a method's proposals".
- **NM is not judged here.** One page naming the other scores 0 or 1, so its list would be a draw from ties, and its
  evidence is hidden from the reviewer. Its bar stays open, so "best simple method" means the best of SN, KW, TS and NL.
  This departs from `PROTOCOL.md` section 2 and ADR-2276 point 2.

## 4. Which pairs, and how they are drawn
**Exclusions**, the same for every arm. Each leaves out one pair, never the list, and is counted by arm:
1. The exclusions of `PROTOCOL.md` 4.3. So no page has an equivalent, no page is a domain root, no name contains the
   other, and no pair follows from the recorded links by the rules there.
2. Either page has fewer than 80 words to show (section 6).
3. Something that hiding would remove lies within the words shown of either page. No cut can then be seen.
4. The second search of `PROTOCOL.md` 7.3 finds a name of the other page in the words shown, read as one text across
   bullets.
5. The pair was in the sample of the recovery test, as a linked or as an unlinked pair, by its page ids, **on any
   snapshot**.
6. The pair was shown to a person, or was among the proposals judged on 19 November 2026 (`PROTOCOL.md`, Deviation D3). Pairs
   of the screen by models stay in, unless a person has looked at them: leaving them out would take the top off every
   list, and models that saw a pair unblind no person. The excluded pairs stand in a private file. Its digest and the
   number of its pairs are part of the freeze. If a list of that check no longer exists, a dated entry in section 16 says so
   before the freeze.

Exclusions 3 and 4 cost KW most: it ranks first the pairs in which one page holds the other's title words. The counts by
arm and the rank of the last pair show how far down its order the list reaches.

**Draw.**
1. All recorded links left by the exclusions are shuffled and matched, as in `PROTOCOL.md` 4.4 and 5, until 5,000 are
   matched or none is left. A link and its counterpart are dropped together if either fails an exclusion. At least 2,000
   must be left. The first 100 are the known-true arm, their counterparts the random arm. The next 40, with their
   counterparts, are the trial of section 9. The others are shown to nobody; the third check of section 7 uses them.
2. From each method's order the first 150 pairs that pass the exclusions and the limit of 5 a page are taken.
3. The items are shuffled and numbered. Which page stands on the left is drawn for each item.
4. 40 items, spread evenly over the arms, are drawn to be asked again (section 6).

**Seed.** The master seed is the first 8 bytes of the SHA-256 of `<question>|<rules commit>|<code digest>|<round>|<value>`.
The value is the randomness of a round of the public beacon drand "quicknet" that is not out when the rules and the code
are pushed: the scheme, the delay, the checks and what they cannot see are those of `PROTOCOL-MODEL-SCREEN.md` section 4.
The program has no option to set the seed.

## 5. Why these numbers
**Assumptions, not findings:** the shares are those **observed**, after the reviewers' errors; 30% of the variance of
"right" belongs to pages; NL's pages have up to 5 pairs each; no gate of section 9 fails. From 1,500 drawn reviews for each
line, three methods each, in a script outside the crate. The kit needs the same figures from its own code before a freeze.

Chance that a method is labelled "holds up", with 150 per method:

| Observed share: NL → method | Margin 0.05 | Margin 0.10 | Margin 0.15 |
|---|---|---|---|
| 0.05 → 0.25 | 87% | 42% | 7% |
| 0.05 → 0.30 | 99% | 83% | 39% |
| 0.05 → 0.35 | 100% | 98% | 79% |
| 0.15 → 0.35 | 68% | 29% | 6% |
| 0.15 → 0.45 | 98% | 89% | 64% |
| 0.30 → 0.50 | 54% | 23% | 6% |

- A method with no gain was never labelled "holds up"; one with a gain of exactly the margin in at most 0.2%. The
  intervals held the truth in 98.0 to 99.0%, against a nominal 98.33%.
- A method with no gain is labelled "fails" in 31%, 93% and 100% at the three margins if both shares are 0.05, and in 10%,
  47% and 87% if both are 0.15. So "undecided" is common for a useless method at a small margin.
- **True shares are not observed shares.** If a reviewer sees 80% of right links and calls 10% of wrong ones right, a true
  gain is seen smaller. The table must be read with that in mind.
- 800 items at 3 minutes are 40 hours for each of two reviewers, or 20 hours for each of four. The trial adds 4 hours for
  each, the repeats 2.

## 6. What a reviewer sees, is asked and may do
**Sees**, for each of the two pages: its title, its domain, and its first 80 words of prose and bullets, with a wikilink
as its label and without marks of emphasis. This depends on the page alone and not on the arm. Before the first item: the
instructions, how many items there are, and that some should be linked and some should not.

**Never sees**: method, score, rank, arm, kind, page id, that a link is recorded, how many items there are of any sort,
or anything of another reviewer. The file they get does not hold any of these.

**The question.** "Should a direct link between these two be recorded? That is: is there a particular relation between
them that you could state in one sentence, more than being in the same field?"

| Answer, as shown | Code | ADR-2276 |
|---|---|---|
| Yes, and a source outside this graph states it (already known elsewhere, missing here) | `known-elsewhere` | D3 |
| Yes, in my judgement, but I have no source that states it | `right-no-source` | D4 |
| Only indirectly: it is true, but just because both have to do with some third thing | `follows` | D2 |
| They are two names for the same thing | `same-thing` | Not a missing link (ADR-2278) |
| No: there is no particular relation, or it would be false | `wrong` | Not right |
| I cannot tell | `cannot-tell` | Not right |
| I saw the graph for this pair | `saw-the-graph` | Missing |

The first answer needs a source, named well enough for somebody else to find it. The program checks that it is there, not
that it says so. A reviewer may add the relation in a sentence. These are the verdicts of ADR-2275 point 5 made finer:
"worth pursuing" is `right-no-source`, "already known" is `known-elsewhere`.

- **Outside sources**: OWNER DECISION 3. If allowed, the reviewer ticks a box for every item on which they looked
  something up. The time of each answer is stored, which is the external search date that ADR-2276 point 8 asks for.
- **Not allowed in any case**: the corpus itself, any site or tool that shows it, a chatbot or other AI, and talking
  about the items with anybody before `complete` is logged.
- **If the search shows the graph.** A list of sites that show the corpus or a copy of it is given to each reviewer and is to
  be blocked. Who meets the graph all the same answers "I saw the graph for this pair". That verdict counts as missing.
- **Asked again.** 40 items come once more, with the sides swapped, at least a week after the reviewer's last main item. The
  report gives the share of the same answer. It is no gate, and the first answer counts.
- **Time**: about 3 minutes an item. This is a guide. The time taken is stored and no answer is dropped for it.
- **Order**: drawn anew for each reviewer.
- **Where the files are.** Packs are written to a second folder, apart from the key. If reviewers work on this machine, it is
  under an account that cannot read the first folder.
- **No going back.** The first answer counts. A reviewer may record a change of mind. It is kept apart, counted in the
  report, and used in no measure.
- **How**: each reviewer gets one HTML file. It opens in any browser, needs no network and is told by its own policy to
  make no connection. It keeps the answers in the browser and saves them to a file that the reviewer hands in. One file
  was chosen because nothing has to be installed, no server can log who answered what, and a spreadsheet would let a
  reviewer sort, change or lose items without a trace.

**Who may not review.**
- Anybody who has seen what a method proposed on the real corpus, the key, or this review's lists.
- The model sessions that wrote these rules, the kit or the methods. They know the arms and how each method behaves.
- **No language model gives a verdict that counts.** The result is made by people. The screen by models is another
  question under its own registration, never pooled with this one and never called the blind review.
- The owner saw earlier proposals of these methods and wrote many of the pages: OWNER DECISION 2.

**Independence.** Each item goes to exactly two reviewers, who judge it alone. With more than two reviewers the pairs of
reviewers take turns in the order of the items. Reviewers are known to the kit as R1, R2 and so on. Who they are stands
in no file of the kit and is not published.

**Tie-break: the careful one.** An item is right only if both say so. No third person is asked. ADR-2276 point 8 allows
either way. This one needs a third less time in the worst case, and cannot be bent by the choice of a third person. It
makes every share lower, and that of a good method most.

## 7. Checks (before any item is shown)

| Check | On | Passes if |
|---|---|---|
| Same page, same words | Every side of every item | It equals the opening of its page, of exactly 80 words, made again from the page |
| Names | Every side of every item | No name of the other page is in the words shown. Section 4 has left out such pairs; a hit here is a fault of the kit |
| The renderer | The matched pairs of section 4, step 1: recorded links against their counterparts | The upper end of the 95% interval of a classifier's AUC is below **0.55** |

The third is a **test of the renderer** and no more. The classifier sees what a reviewer sees, with every word hashed; model,
folds, bootstrap and limit are those of `PROTOCOL.md` 7.2. Both sides come from one pool of pages and are shown by a function
of the page alone, so a value near 0.5 is built in, and it says nothing about the methods' pairs.

**The arms do not look alike**, and nobody claims so: each method chooses which pages appear. So a table by arm gives words
shown, words of the titles, pairs dropped because text was removed, the share of pairs within one domain, and the most
pairs on one page. It is published with the report. A reviewer who knows the methods could guess an arm from the pages. This
is why those who know the methods may not review, and why reviewers are told nothing of the arms.

**If a check fails**, or an arm cannot be filled, nothing is shown to anybody, the list is not kept, and
`checks-failed` is logged. The fault may be mended; limits, features, arms and sizes may not change. A repair is a
deviation and needs new synthetic tests and a new freeze, which also gives a new seed. After two failed repairs the owner
decides.

## 8. Measures
**Outcome of an item**, from the two first verdicts:

| Outcome | Rule |
|---|---|
| Right, with a source (D3) | Both answer yes, and at least one names a source |
| Right, no source (D4) | Both answer yes, and neither names a source |
| Follows (D2) | Both answer `follows` |
| Missing | A verdict is missing, or a reviewer saw the graph for the pair |
| Not right | Anything else |

**The label rests on "right"** (both say yes, the first two rows). The share confirmed by a source is printed beside it,
with its own gain. If the two gains differ in sign, the label is marked **"depends on sources"**. ADR-2276 point 8 counts
only D3 to D5 as valid. That measures how often a subject has sources, not only how good a method is: right links about the
owner's own projects could never count. So a figure for ADR-2276 point 5 is the confirmed one, and the label is about right
ones.

`cannot-tell` counts as not right and is reported apart. So does a missing verdict, up to the limit of section 9.

**Gains.** A gain is the difference of two shares, each with one success and one failure added. Its variance is
`Σ_p S_p² − Σ_i u_i²`, where `u_i` is the contribution of pair `i` to the gain and `S_p` the sum of `u_i` over the pairs that
hold page `p`; it is never taken below the variance for unrelated pairs. A pair in both lists contributes to both. The ends
are the gain less and plus 2.394 standard errors (section 9). Shares are given at 95% in the same way.

**ADR-2276 point 3 names a page bootstrap.** On lists of 150 it gives about three times the variance needed, and useful
methods would end as undecided. The ADR must be amended before this is registered, and the owner decides that.

The two reviewers of an item are not a second sample: their answers become one outcome first. The interval allows for the
draw of pages, and **not** for the draw of reviewers.

**Agreement**, on the items of the four methods with two verdicts, yes (the first two answers) against anything else:
raw agreement; Gwet's AC1; of the items that either called right, the share that both did; and the share of the same answer on
the 40 items asked again. **No gate rests on them**: careful people whose errors are independent would fail such gates
often, as the review of the first text showed by simulation.

## 9. Labels
**The trial.** Before the main list is given out, each reviewer judges the 40 spare known-true items and their 40
counterparts, mixed. If a reviewer fails one of the first two gates on them, the main list is not given out. The rules or
the reviewers may then be changed, as a deviation with a new freeze and other trial items. The trial's answers count in no
measure.

**Gates.** The first two are checked again on the main list. If any fails, every method is **undecided**, the report says
which failed, and all shares and gains move to an appendix headed "not reliable, a gate failed":

| Gate | Needed |
|---|---|
| Each reviewer's yes to the known-true items minus yes to the random items | at least 0.25 |
| Each reviewer's yes to the random items | at most 0.25 |
| Missing outcomes in any arm | at most 0.05 of it |

These limits are conventions, chosen before any data. A reviewer who tosses a coin, says yes too easily or says no to
nearly all fails the first or the second. Two careful people who say yes to 65% of known-true and 15% of random items both
pass the trial in 94% and the main list in 99%; at 50% and 15% it is 73% and 90%. The recorded links are the owner's or a
tool's, some are weak, and 80 words may not show why they were made.

**Labels**, for each of SN, KW and TS, from the intervals of its two gains, before rounding:

| Label | Rule |
|---|---|
| holds up | The lower ends of both intervals are above the margin |
| fails | The upper end of either interval is below the margin |
| undecided | Anything else |

- **The margin** is the smallest useful gain: OWNER DECISION 4.
- **Several comparisons.** The family is the three methods, so intervals are at `1 − 0.05/3 = 98.33%`. A method must win
  both of its comparisons, which needs no further correction.
- The one mark is "depends on sources" (section 8).
- *Holds up* is not *passes*. ADR-2276 point 3 is about a discovery method against the best simple one.

**Reported without a label**: the shares of all arms; the five other outcomes and answers; open chains; agreement;
changes of mind. Differences between SN, KW and TS are not tested.

The known-true share says how far reviewers agree with what the corpus records. It is no ceiling and no measure of truth. If people call only 60% of the recorded links right, 40% for a
method means something else than if they call 95% right. No label uses it except through the first gate.

## 10. What follows, and what is published
**Stop rule.**
- If a gate failed, the question is not answered. It is not asked again on this snapshot. The owner decides whether
  another registration is worth reviewers' time.
- If a method **holds up**, work on missing links may go on. The best of SN, KW, TS and NL is the bar for a later
  discovery method, with NM still open.
- If every method **fails**, work on missing links stops for this snapshot, and ADR-2276 records it.
- Otherwise nothing was shown, and the work **rests**. Only the owner can take it up again, with a dated entry that says
  why. This case is kept apart because a useless method often ends as "undecided" at a small margin (section 5), and
  that must not read as leave to go on.
- In no case does the interface of ADR-2279 come on.

**Public**: this file, the owner's decisions, the synthetic tests, the freeze, the log, and the report. The report holds
counts, shares and intervals by arm, agreement, checks and the draw. Counts of verdicts name no page
and are printed. Counts of the corpus and of the lists from 1 to 4 are printed as `<5`, and so is any that would give one
away. Gates are published as passed or failed, without any reviewer's own figures.

**Private**, in two folders outside every git work tree, the packs apart from the rest (section 6): the items, the key, pages, verdicts, notes, sources, changes of
mind and the reviewers' files. Nothing of it goes into the repository, an issue or a chat.

## 11. Running it once
**Freeze** (`results/coanalysis-blind-1/FREEZE.json`): the rules commit and the SHA-256 of this file; digests of the code
and tests, of the parser and of the two shared crates; compiler, build and maths library; the round and value of the
beacon; the snapshot digest; the digest and the number of the pairs seen before; the owner's decisions. The program refuses
to make it without the owner's decisions on the public branch and a passing `synthetic-tests.md` of the same code.

**Log** (`results/coanalysis-blind-1/RUNS.jsonl`, on one branch of `github.com/DreamLab-AI/VisionClaw`; no other address and
no folder on disk is accepted, and no option names one). The branch is protected against rewriting before the first line,
and the time GitHub gives for each push is noted. The program writes a line, a person commits and pushes it, and the next
step goes on only after reading it back from there.

| Step | What happens | Log |
|---|---|---|
| 1 | freeze, then push | – |
| 2 | the list is made and checked | `listing`, before the list exists |
| 3 | the trial goes out, is collected, and its gates are checked | `trial`, then `trial-passed` or `trial-failed` |
| 4 | the main list goes out: one file for each reviewer | `reviewing`, before anybody sees an item, with a digest of list, key, size of the corpus, number of replicates and results of the checks |
| 5 | files are collected, once or more for each reviewer | – |
| 6 | the score, once | `scoring` before it, with a digest of every collected file; `complete` after it |

**Rules.** For this question, **on any snapshot**:
- After `reviewing`, `scoring`, `complete` or `void` no list is made again.
- `listing` under another freeze blocks a new list unless `checks-failed` or `trial-failed` is logged for it. The same
  freeze gives the same list, so step 2 may be repeated if the machine stops.
- The score is refused while an answer is missing. The one exception names the reviewer who left, and is logged with the
  `scoring` line. After `scoring` no answer is taken.
- **A `scoring` line that is not followed by `complete` is published as a run without a result.** A copy of the private
  folder does not help: the line is public before any figure exists.
- No file bound by a digest may change after `reviewing`.
- A file is refused if its items differ from those given out, a first verdict is changed or missing, an answer was not
  offered, a source is missing, or a change of mind from an earlier file is gone. Nothing binds a reviewer's first verdicts
  before the first hand-in.
- Nobody reads verdicts, or computes anything from them, before every reviewer has handed in the last file.

**Void.** The review is given up, with one of four reasons in the log, if a reviewer leaves and the missing verdicts
exceed the limit (`reviewer-left`); if somebody learnt an arm or reviewers talked (`not-blind`); if list, key or answers
are lost or changed (`data-lost`); or if the owner ends it (`owner-ends-it`). A void review has no result. Its verdicts
are not analysed, and it is not repeated on any snapshot.

**What "once" rests on.** The log is public and the program obeys it. Somebody with the private folder and other code
could still look early. That cannot be prevented, only forbidden.

## 12. Synthetic tests that must pass first
On made-up vaults of 9,900 pages that hold known-true and known-false missing links, with simulated reviewers. They have a
set chance of calling a true link right and a false one, and lean the same way on a set share of items. 20 panels for each
row, 200 where a row is about a share.

| Row | Must show |
|---|---|
| `better` | Careful reviewers: KW and TS, whose pairs are truly right there, hold up in all 20 and no gate fails |
| `moderate` | True shares of 0.10 against 0.40 with **independent** errors: the gates pass in at least 90%, and the share of "holds up" is within 10 points of section 5 for the observed shares |
| `no-better` | Links that follow domain and degree only: SN, KW and TS hold up in at most 2% |
| `uneven-sources` | Sources found for 80% in one arm and 30% in another, no gain in "right": no method holds up in more than 2%; where the gains differ in sign, the mark is set |
| `uneven-false-yes` | No gain, but false yeses twice as often on similar pairs: no method holds up in more than 2% |
| `follows-similarity` | Reviewers who go by likeness of the texts: KW and TS may gain, and the report must show the rise within the known-true items |
| `lenient-reviewer`, `coin-reviewer`, `strict-reviewer` | The trial catches the reviewer in at least 95%, trial or main list in all 20; no label is given |
| `independent-reviewers` | Careful people with independent errors, 10% of candidates right: they are **not** stopped by a gate in more than 10% |
| `unfinished`, `peeking` | Missing answers stop the score; a copied folder cannot be scored without the public line |
| `leaks` | The planted leaks below are caught, and the list without a plant passes |
| `power` | Drawn outcomes: intervals hold the truth in at least 97.5%; no gain, or one of the margin, holds up in at most 1.7% |

Leaks planted: one word more on a side, the other page's title, and that title split over two bullets, in 1, 10 and 50
items of every arm; every one caught before the list is taken, by leaving out the pair, or by the check. A made-up word in 5, 10,
20 and 40% of the recorded links of the third check, caught at 20% and 40% for every seed, and reported below that.

Tests of the crate cover the rest: the log and its rules, changed files, first verdicts, held-back counts, seeds, and the
whole way from a made-up vault to a report. The interval is tested for coverage on data with known effects of pages.

Everything made from made-up data carries the label "Synthetic data: made-up test data". The program refuses to put it
into the public log, and refuses a real vault in a rehearsal.

## 13. Prior exposure
- On 19 November 2026 one language model judged 12 proposed pairs for each method, and the owner saw proposals then
  (`PROTOCOL.md`, Deviation D3). All 12 of text similarity were duplicate or alias pages. Pages with an equivalent are
  now excluded, and `same-thing` is an answer, because of that.
- The report of the recovery test was known when this was written: SN, KW and TS recover. The arms follow from it.
- **No list for this review exists**, and nobody has reviewed anything. If the screen by models has run when this is
  registered, its report is known then, and this section must say what it showed. The numbers of section 5 were chosen by
  simulation only. The size of lists and overlaps on the real corpus was not looked at. (Added on 30 December 2026: the report of the
  screen by language models has since published such figures for lists of 100.)
- These rules and the kit were written by a language model that had read the public report and no private output.

## 14. What this cannot show
- **One corpus.** It is one person's notes, mostly written with tools. Nothing carries over to another.
- **Judgement is not truth.** Two people can be wrong together. The interval does not cover the choice of reviewers:
  others might say something else.
- **A source is named, not checked.** The kit cannot see whether it says what the reviewer thinks. The owner may have
  sources checked after `complete`, and publish how many held; labels do not change by it.
- **Right is not useful.** A link can be right, and dull.
- **80 words.** A reviewer judges openings, not pages. Pages with fewer words, and pairs that name each other at the
  start, are left out. KW suffers most.
- **The first 150 pairs.** Nothing is known about those below them.
- **Random pairs** have the domains, tools and degree bands of recorded links. They are not a sample of all unlinked pairs, and
  a gain over them is not a gain over chance. They are not proven false either.
- **Known-true items** test whether a reviewer agrees with what the corpus records. Tools wrote many of the links, and the arm
  keeps only links that cannot be derived and are not named early. It is a test of habit and not of truth.
- **Departures from ADR-2276 point 8**: agreement is taken among pairs called right, not valid; and with a source the date of
  the answer is stored, while the date of the snapshot stands once, in the freeze.
- **A small gain stays unseen** (section 5).
- **It is no test of the interface**, of a desktop or headset view, or of working together in a room. Those are the
  matter of ADR-2277 and ADR-2279.
- **Kinds (a), (b) and (d)** are not touched, and (e) is only counted.

## 15. OWNER DECISIONS
The answers go into `results/coanalysis-blind-1/DECISIONS.json`, pushed before the freeze. The program takes no default
for a real corpus: without that file it refuses.

**OWNER DECISION 1. Who reviews, and how many?** (`reviewers`: 2, 3 or 4; names stay with the owner)
- Two: up to 46 hours each, trial and repeats included. One who leaves ends the review.
- Three: up to 33 hours each. Four: up to 26 hours each. Each is measured on fewer controls of the main list, and any one of
  them can fail a gate for all.
- Whoever reviews should know the fields of the corpus, or `cannot-tell` will fill the sheet.
- Default for made-up data: 2.

**OWNER DECISION 2. Is the owner one of them?** (`owner_reviews`)
- No: the reviewers have seen no proposal. The knowledge of the person who knows the corpus best is not used.
- Yes: he saw earlier proposals of these methods, wrote many pages, and may remember which links are recorded. That also helps
  him through the gates, and with "both say yes" he holds a veto over each item he judges. So then there must be **at least three
  others** (four reviewers), and the report prints the results of the items he did not judge beside the main ones, and
  says that he was a reviewer.
- Default for made-up data: no.

**OWNER DECISION 3. May reviewers look things up outside the corpus?** (`outside_sources`)
- Yes: links can reach D3, the only level besides D5 that ADR-2276 counts as valid. A search may show the graph itself
  (section 6: list of blocked sites, "I saw the graph"). It takes longer, and reviewers may differ in how
  hard they search.
- No: quicker, and the same for everybody, but nothing is confirmed, and no figure of the review can be used for ADR-2276
  point 5.
- Default for made-up data: yes.

**OWNER DECISION 4. What is the smallest useful gain?** (`margin_percent`: 5, 10 or 15)
- The δ = 0.05 of the recovery test is a difference of AUCs. It does not carry over by itself to a share of a list. This
  is a judgement of worth, not of statistics: how many more good links in 100 repay the reading?
- 0.05: five more in 100. Easiest to hold up, hardest to fail. 0.10 and 0.15: a stricter "holds up", and a true gain must
  be larger by as much to show (section 5). The screen by models uses 0.10.
- Default for made-up data: 0.05.

**OWNER DECISION 5. Which snapshot?** (`snapshot`: `recovery` or `fresh`)
- The one of the recovery test (digest `ec968ec1…39b315`). It is sound for this question: no unlinked pair that a method
  proposes was scored for a result, nothing was tuned on it, and the pairs of its sample are excluded. The result is about
  the same pages as the recovery test. The pages are some weeks old: a link added since would be judged as missing.
- A fresh one: current, but needs its own census first, and the recovery result does not cover it.
- Default for made-up data: `recovery`, which has no effect there.

**OWNER DECISION 6. Where do reviewers work?** (`place`: `this-machine` or `handed-over`)
- On this machine: their file never leaves it. This fits the owner's words "local and private". Reviewers must come to it.
- Handed over: reviewers work where they like. Titles and openings of up to 880 pairs of **public** pages, and nothing
  else, leave the machine. It needs the owner's word, because he said that the kit's output stays local.
- Default for made-up data: `this-machine`.

**OWNER DECISION 7. Is ADR-2276 point 3 amended?** It names a page bootstrap; section 8 uses another interval for lists of
this size, and says why. No default: without it this text is not registered.

**Chosen without waiting for the owner.** He may overrule each before the freeze, as a deviation: the sizes 150, 100 and 40; 5 pairs a page;
80 words; the careful tie-break; 3 minutes; the limits of section 9; kinds (a), (b) and (d) left for later.

## 16. Deviations
Each entry gives date, commit, what changed, why, and whether a list or a verdict had been seen. A change before `listing`
is allowed and changes the seed. After `listing` nothing changes but wording that proves ambiguous, by a dated entry.
