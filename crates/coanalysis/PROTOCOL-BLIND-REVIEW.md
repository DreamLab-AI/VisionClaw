# Protocol: blind review of missing links by the simple methods (review `coanalysis-blind-1`)
**Registered** by the commit that adds this file, pushed before any list exists. After that commit, changes go only in
Deviations (section 16). Governing record: ADR-2276. The recovery test that allowed this review is `PROTOCOL.md`, run
`coanalysis-1`; "`PROTOCOL.md` n" below is a section of it.
Candidate kind: (c), the missing link. Corpus: public pages only. Counts only appear here; no page is named.

Nothing real starts until the owner has answered the six **OWNER DECISIONS** of section 15. The defaults named there are
used on made-up data and decide nothing else.

## 1. What this review settles
The recovery test showed that shared neighbours (SN), keyword search (KW) and text similarity (TS) find hidden recorded
links again. That says nothing about the pairs they propose which are **not** recorded. This review asks people.

| ADR-2276 point | This review | Still open |
|---|---|---|
| 2 simple methods | Compares all five | – |
| 3 passing | Finds which simple method sets the bar. **Nothing can pass in it**: every method in it is a simple one | The pass of a discovery method |
| 5 false finds | The share of each list that is not valid, with its interval | – |
| 8 novelty, reviewers | D3, D4 and D2 by reviewers; two reviewers, tie-break, agreement | D5 |
| 9 rules first | Settled for this question | – |

**Kinds.** This registration covers (c). Open chains (e) are the pairs of (c) whose pages are of two domains and share a
neighbour: they are counted apart, and no label rests on them, because their number in a list cannot be set beforehand.
Conflicts (a), missing steps (b) and unexpected links (d) are left to a later registration. They come from exact rules
and not from ranking methods, they ask reviewers other questions, and `NL` is no comparison for them. One question with
one answer sheet is the smaller and cleaner test.

## 2. Question
- **Question.** Do people who do not know where a pair comes from judge more of the first 150 pairs of a method to be
  valid missing links than of the first 150 pairs by number of links (NL), and than of random unlinked pairs?
- **Primary measure.** `s_m`, the share of valid items (section 8) among the first 150 of method `m`. Gains
  `s_m − s_NL` and `s_m − s_random`, for `m` in {SN, KW, TS, NM}.
- **A "yes" would show** that on this corpus the first pairs of the method are more often links worth recording, by the
  judgement of these reviewers, than those of the simplest method. **It would not show** that the links are true, new
  or useful, that a method is a discovery method, or that the interface helps anybody (section 14).

## 3. Arms

| Arm | Items | What it is |
|---|---|---|
| SN, KW, TS | 150 each | The first pairs by each method that the recovery test labelled *recovers* |
| NM | 150 | The first pairs by one page naming the other. The recovery test could not judge it: "blind review only" |
| NL | 150 | The first pairs by number of links, the simplest method |
| Random | 100 | Unlinked pairs, each built for a recorded link by the matching of `PROTOCOL.md` 5 |
| Known true | 100 | The recorded links that those pairs were built for, hidden as in `PROTOCOL.md` 4.1 |

- The methods, their candidate set, scores and order are those of `PROTOCOL.md` 6 and of the `bundle` command. Ties are
  broken by the seed.
- A pair that several arms propose is one item. It is judged once and counts in each of them. So there are at most 950
  items, and fewer where the lists overlap.
- NL often names the same few pages. That is how it works, so nothing limits how often a page occurs. The intervals
  allow for it (section 8).

## 4. Which pairs, and how they are drawn
**Exclusions**, the same for every arm:
1. The exclusions of `PROTOCOL.md` 4.3. So no page has an equivalent, no page is a domain root, no name contains the
   other, and no pair follows from the recorded links by the rules there.
2. Either page has fewer than 80 words to show (section 6).
3. Something that hiding would remove lies within the words shown of either page. No cut can then be seen.
4. The pair was in the sample of the recovery test, as a linked or as an unlinked pair, if the snapshot is the same.
5. The pair was shown to a person or a language model before: the proposals judged on 19 November 2026 (`PROTOCOL.md`,
   Deviation D3) and any candidate of the real corpus that anybody has looked at. These stand in a private file, whose
   digest is part of the freeze. If a list of that check no longer exists, a dated entry in
   section 16 says so before the freeze.

Exclusion 3 costs NM most: a page that names the other in its first 80 words cannot be used. NM is therefore judged on
pairs named further down, and the reviewer does not see the sentence that names the page.

**Draw.**
1. All recorded links left by the exclusions are shuffled and matched, as in `PROTOCOL.md` 4.4 and 5, until 5,000 are
   matched or none is left. A link and its counterpart are dropped together if either fails exclusion 3. At least 2,000
   must be left. The first 100 are the known-true arm, their counterparts the random arm. The others are shown to
   nobody; the third check of section 7 uses them.
2. From each method's order the first 150 pairs that pass the exclusions are taken. The whole list is reviewed, so the
   list is not sampled.
3. The items are shuffled and numbered. Which page stands on the left is drawn for each item.

There is no stratification.

**Seed.** The master seed is the first 8 bytes, big-endian, of the SHA-256 of
`coanalysis-blind-1|<rules commit>|<code digest>`. The rules commit is the last commit on the public branch that changed
this file; the code digest is that of the freeze. Seeds for each purpose follow as in `PROTOCOL.md` 12, with purposes
that begin with `blind/`. The program has no option to set it. Somebody who kept changing a comment could in principle
try many seeds. It would gain little, since the five lists do not depend on the seed except in ties, and every pushed
change is public.

## 5. Why these numbers
The simulation in `src/review/power.rs` draws outcomes for lists of a given size and applies section 9 to them.

**Assumptions, not findings:** 3% of random pairs are judged valid; NL's pairs lie among 30 much linked pages; 30% of the
variance of "valid" belongs to pages; the margin is 0.05; no gate of section 9 fails.

Chance that a method is labelled "holds up", from 100 drawn reviews of four methods each:

| True share: NL → method | 100 per method | **150 per method** | 200 per method |
|---|---|---|---|
| 0.05 → 0.25 | 12% | **20%** | 30% |
| 0.05 → 0.30 | 33% | **54%** | 71% |
| 0.05 → 0.35 | 60% | **80%** | 92% |
| 0.15 → 0.35 | 4% | **10%** | 13% |
| 0.15 → 0.45 | 27% | **46%** | 57% |
| 0.15 → 0.50 | 46% | **66%** | 82% |
| 0.30 → 0.70 | 52% | **70%** | 87% |

- **Only a large gain can be shown**: about 0.30 if NL does badly, 0.35 to 0.40 if it does not. A smaller gain will most
  likely end as "undecided". That must not be read as "no gain".
- A method with no gain, or a gain of exactly the margin, was never labelled "holds up". The intervals held the truth in
  every setting, so they are wider than they need to be. That is the price of the bootstrap that ADR-2276 asks for.
- **"Fails" is rare, even for a method with no gain at all**: about 3% if both true shares are 0.05, and almost never if
  both are 0.15. So "undecided" is what a useless method will most likely get, and the stop rule of section 10 does not
  treat it as leave to go on.
- 150 is a compromise between this table and the reviewers' time. At 3 minutes an item, 950 items are at most 47.5 hours
  of work for each of two reviewers, or 23.75 hours for each of four. 200 per method would add 12.5 hours for each of
  two, and 100 would save as much and lose much of the power above.
- 100 controls of each sort give a share with a standard error of at most 0.05 for each of two reviewers, and 0.07 for
  each of four. That is enough to tell a reviewer who says yes to most things, or tosses a coin, from a careful one.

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
| No: there is no particular relation, or it would be false | `wrong` | Not valid |
| I cannot tell | `cannot-tell` | Not valid |

The first answer needs a source, named well enough for somebody else to find it. The program checks that it is there, not
that it says so. A reviewer may add the relation in a sentence. These are the verdicts of ADR-2275 point 5 made finer:
"worth pursuing" is `right-no-source`, "already known" is `known-elsewhere`.

- **Outside sources**: OWNER DECISION 3. If allowed, the reviewer ticks a box for every item on which they looked
  something up. The time of each answer is stored, which is the external search date that ADR-2276 point 8 asks for.
- **Not allowed in any case**: the corpus itself, any site or tool that shows it, a chatbot or other AI, and talking
  about the items with anybody before `complete` is logged.
- **Time**: about 3 minutes an item. This is a guide. The time taken is stored and no answer is dropped for it.
- **Order**: drawn anew for each reviewer.
- **No going back.** The first answer counts. A reviewer may record a change of mind. It is kept apart, counted in the
  report, and used in no measure.
- **How**: each reviewer gets one HTML file. It opens in any browser, needs no network and is told by its own policy to
  make no connection. It keeps the answers in the browser and saves them to a file that the reviewer hands in. One file
  was chosen because nothing has to be installed, no server can log who answered what, and a spreadsheet would let a
  reviewer sort, change or lose items without a trace.

**Who may not review.**
- Anybody who has seen what a method proposed on the real corpus, the key, or this review's lists.
- The model sessions that wrote these rules, the kit or the methods. They know the arms and how each method behaves.
- **No language model gives a verdict that counts.** The result is made by people. A pass judged by a model may be run
  after `complete` as a separate analysis, under its own registration, labelled "judged by a model", never pooled with
  this one and never called the blind review.
- The owner saw earlier proposals of these methods and wrote many of the pages: OWNER DECISION 2.

**Independence.** Each item goes to exactly two reviewers, who judge it alone. With more than two reviewers the pairs of
reviewers take turns in the order of the items. Reviewers are known to the kit as R1, R2 and so on. Who they are stands
in no file of the kit and is not published.

**Tie-break: the careful one.** An item is valid only if both say so. No third person is asked. ADR-2276 point 8 allows
either way. This one needs a third less time in the worst case, and cannot be bent by the choice of a third person. It
makes every share lower, and that of a good method most.

## 7. Leak checks (before any item is shown)

| Check | On | Passes if |
|---|---|---|
| Same page, same words | Every side of every item | It equals the opening of its page, of exactly 80 words, made again from the page |
| Names | Every side of every item | The second search of `PROTOCOL.md` 7.3 finds no name of the other page in the words shown |
| Form and words | The matched pairs of section 4, step 1: recorded links against their counterparts | The upper end of the 95% interval of a classifier's AUC is below **0.55** |

The classifier sees what a reviewer sees: length of text and titles, shares of words by ending, capitals, figures and
marks, and every folded word of title, domain and text, hashed. All are sums over the two sides, so it can learn what
linked pages look like but not that two pages share a subject. A shared subject is no leak: judging it is the reviewer's
work. Model, folds, bootstrap and limit are those of `PROTOCOL.md` 7.2.

**What this cannot check.** The methods choose which pages appear, so their items differ from the controls in kind: NL
proposes much linked pages, for instance. A reviewer who knows the methods could guess an arm from that. No presentation
of the pages could hide it. This is why those who know the methods may not review, and why reviewers are told nothing of
the arms.

**If a check fails**, or an arm cannot be filled, nothing is shown to anybody, the list is not kept, and
`checks-failed` is logged. The fault may be mended; limits, features, arms and sizes may not change. A repair is a
deviation and needs new synthetic tests and a new freeze, which also gives a new seed. After two failed repairs the owner
decides.

## 8. Measures
**Outcome of an item**, from the two first verdicts:

| Outcome | Rule |
|---|---|
| Confirmed (D3) | Both answer yes, and at least one names a source |
| Right, no source (D4) | Both answer yes, and neither names a source |
| Follows (D2) | Both answer `follows` |
| Missing | A verdict is missing |
| Not valid | Anything else |

**Valid is "confirmed" alone**, as ADR-2276 point 8 has it. D4 and D2 are reported apart. If outside sources are not
allowed (OWNER DECISION 3), nothing can be confirmed. Then "right, no source" is what is compared, and the report says in
its head that valid means judgement alone.

`cannot-tell` counts as not valid and is reported apart. So does a missing verdict, up to the limit of section 9: a pair
that people cannot judge is of no use as a proposal.

**Intervals.** The page bootstrap of `PROTOCOL.md` 9: the pages of the corpus are drawn with replacement 9,999 times, an
item weighs the product of the counts of its two pages, and one draw serves every arm, so gains are paired. A draw that
leaves an arm without weight is drawn again. The two reviewers of an item are not a second sample: their answers become
one outcome first. The interval therefore allows for the draw of pages, and **not** for the draw of reviewers. Shares are
given at 95%, the registered gains at 98.75% (section 9).

**Agreement**, on the items of the five methods with two verdicts, yes (the first two answers) against anything else:
raw agreement; Gwet's AC1; and, of the items that either called right, the share that both did.

## 9. Labels
**Gates.** If any of these fails, every method is **undecided**, and the report says which failed:

| Gate | Needed |
|---|---|
| Each reviewer answers yes to the known-true items | at least 0.50 of them |
| Each reviewer answers yes to the random items | at most 0.20 of them |
| Gwet's AC1 | at least 0.60 |
| Of the items called right by either, the share called right by both | at least 0.40 |
| Items called right by either | at least 30 |
| Missing outcomes in any arm | at most 0.05 of it |

These limits are conventions, chosen before any data; no theory gives them. A reviewer who tosses a coin fails the
second. One who says yes too easily fails it too. One who says no to nearly all fails the first. 0.50 is low on purpose:
the recorded links are the owner's, some are weak, and 80 words may not show why they were made. Random pairs may be
right by chance, so a few are allowed.

**Labels**, for each of SN, KW, TS and NM, from the intervals of its two gains, before rounding:

| Label | Rule |
|---|---|
| holds up | The lower ends of both intervals are above the margin |
| fails | The upper end of either interval is below the margin |
| undecided | Anything else |

- **The margin** is the smallest useful gain: OWNER DECISION 4.
- **Several comparisons.** The family is the four methods, so intervals are at `1 − 0.05/4 = 98.75%`. A method must win
  both of its comparisons, which needs no further correction.
- There are no marks. The marks of the recovery test stand as they are; no method carried one.
- *Holds up* is not *passes*. ADR-2276 point 3 is about a discovery method against the best simple one.

**Reported without a label**: the shares of all arms; the five other outcomes and answers; open chains; agreement;
changes of mind. Differences between SN, KW, TS and NM are not tested.

The known-true share is a yardstick and not a ceiling. If people call only 60% of the recorded links right, 40% for a
method means something else than if they call 95% right. No label uses it except through the first gate.

## 10. What follows, and what is published
**Stop rule.**
- If a gate failed, the question is not answered. It is not asked again on this snapshot. The owner decides whether
  another registration is worth reviewers' time.
- If a method **holds up**, work on missing links may go on. The simple method with the highest share is the bar for a
  later discovery method.
- If every method **fails**, work on missing links stops for this snapshot, and ADR-2276 records it.
- Otherwise nothing was shown, and the work **rests**. Only the owner can take it up again, with a dated entry that says
  why. This case is kept apart because "fails" is so rare (section 5) that a rule which waited for it would never stop
  anything.
- In no case does the interface of ADR-2279 come on.

**Public**: this file, the owner's decisions, the synthetic tests, the freeze, the log, and the report. The report holds
counts, shares and intervals by arm, agreement, checks and the draw. Counts of 1 to 4 are printed as `<5`; so is any count
that would give one away, and the value of a share or gain that stands for one is left out, though its interval is given,
with two decimals. Gates are published as passed or failed,
without any reviewer's own figures.

**Private**, in one folder outside every git work tree: the items, the key, pages, verdicts, notes, sources, changes of
mind and the reviewers' files. Nothing of it goes into the repository, an issue or a chat.

## 11. Running it once
**Freeze** (`results/coanalysis-blind-1/FREEZE.json`): the rules commit and the SHA-256 of this file; digests of the code
and tests, of the parser and of the two shared crates; compiler, build and maths library; the snapshot digest; the digest
of the pairs seen before; the owner's decisions. The program refuses to make it without the owner's decisions on the
public branch and a passing `synthetic-tests.md` of the same code.

**Log** (`results/coanalysis-blind-1/RUNS.jsonl`, branch `coanalysis/blind-review` of DreamLab-AI/VisionClaw). The program
writes a line, a person commits and pushes it, and the next step goes on only after reading it back from there.

| Step | Command (`coanalysis review …`) | Log |
|---|---|---|
| 1 | `freeze`, then push | – |
| 2 | `prepare`, push, `prepare` again: the list is made and checked | `listing`, before the list exists |
| 3 | `start`, push, `start` again: one file for each reviewer | `reviewing`, with a digest of list and key, before anybody sees an item |
| 4 | `collect`, once or more for each reviewer | – |
| 5 | `score`, then push | `complete` |

**Rules.** For one snapshot, whatever the freeze:
- After `reviewing`, `complete` or `void` no list is made again.
- `listing` under another freeze blocks a new list unless `checks-failed` is logged for it. The same freeze gives the
  same list, so step 2 may be repeated if the machine stops.
- `score` needs `reviewing` as the last line, for this very list and key, and the same code. It works once.
- `collect` refuses a file whose items differ from those given out, a changed or missing first verdict, an answer that
  was not offered and a source that is missing.
- Nobody reads verdicts, or computes anything from them, before every reviewer has handed in the last file.

**Void.** The review is given up, with one of four reasons in the log, if a reviewer leaves and the missing verdicts
exceed the limit (`reviewer-left`); if somebody learnt an arm or reviewers talked (`not-blind`); if list, key or answers
are lost or changed (`data-lost`); or if the owner ends it (`owner-ends-it`). A void review has no result. Its verdicts
are not analysed, and it is not repeated on the same snapshot.

**What "once" rests on.** The log is public and the program obeys it. Somebody with the private folder and other code
could still look early. That cannot be prevented, only forbidden.

## 12. Synthetic tests that must pass first
`coanalysis review synthetic-tests`, on made-up vaults of 9,900 pages that hold known-true and known-false missing links,
with simulated reviewers. They have a set chance of calling a true link right (accuracy) and a false one (leniency), and
lean the same way on a set share of items (agreement). 20 panels for each row. The table is
`results/coanalysis-blind-1/synthetic-tests.md`.

| Row | Must show |
|---|---|
| `better` | Careful reviewers: KW, TS and NM, whose pairs are truly right there, hold up in all 20 and no gate fails |
| `no-better` | Links that follow domain and degree only: SN, KW and TS never hold up |
| `lenient-reviewer`, `coin-reviewer` | The random items catch the reviewer in all 20; no label is given |
| `strict-reviewer` | The known-true items catch the reviewer in all 20; no label is given |
| `disagreeing-reviewers` | The agreement gates catch it in all 20; no label is given |
| `unfinished` | A reviewer who stops after 80% is caught in all 20; no label is given |
| `leaks` | The planted leaks below are caught, and the list without a plant passes |
| `power` | Drawn outcomes: intervals hold the truth in at least 98%; no gain, or one of the margin, holds up in at most 1.25% |

In the vault of `better` the first pairs by shared neighbours are mostly pairs of much linked pages, and about three in ten
are right. A list of 150 seldom shows so small a gain (section 5), so SN is reported there and not required. In that of
`no-better` pages that name each other are truly linked, so NM rightly holds up. Both were seen in trials on made-up vaults
while the kit was built, before this table was fixed.

Leaks planted: one word more on a side, and the other page's title, in 1, 10 and 50 known-true items, every one caught;
a made-up word in 5, 10, 20 and 40% of the recorded links of the third check, caught by the classifier at 20% and 40% for
every seed, and reported below that.

Tests of the crate cover the rest: the log and its rules against a local git remote, changed files, first verdicts,
small counts, seeds, and the whole way from a made-up vault to a report.

Everything made from made-up data carries the label "Synthetic data: made-up test data". The program refuses to put it
into the public log, and refuses a real vault in a rehearsal.

## 13. Prior exposure
- On 19 November 2026 one language model judged 12 proposed pairs for each method, and the owner saw proposals then
  (`PROTOCOL.md`, Deviation D3). All 12 of text similarity were duplicate or alias pages. Pages with an equivalent are
  now excluded, and `same-thing` is an answer, because of that.
- The report of the recovery test was known when this was written: SN, KW and TS recover. The arms follow from it.
- **No list for this review exists**, and nobody has reviewed anything. The numbers of section 5 were chosen by
  simulation only. The size of lists and overlaps on the real corpus was not looked at.
- These rules and the kit were written by a language model that had read the public report and no private output.

## 14. What this cannot show
- **One corpus.** It is one person's notes, mostly written with tools. Nothing carries over to another.
- **Judgement is not truth.** Two people can be wrong together. The interval does not cover the choice of reviewers:
  others might say something else.
- **A source is named, not checked.** The kit cannot see whether it says what the reviewer thinks. The owner may have
  sources checked after `complete`, and publish how many held; labels do not change by it.
- **Right is not useful.** A link can be right, and dull.
- **80 words.** A reviewer judges openings, not pages. Pages with fewer words, and pairs that name each other at the
  start, are left out. NM suffers most.
- **The first 150 pairs.** Nothing is known about those below them.
- **Random pairs are not proven false.** They stand for what turns up without a method.
- **A small gain stays unseen** (section 5).
- **It is no test of the interface**, of a desktop or headset view, or of working together in a room. Those are the
  matter of ADR-2277 and ADR-2279.
- **Kinds (a), (b) and (d)** are not touched, and (e) is only counted.

## 15. OWNER DECISIONS
The answers go into `results/coanalysis-blind-1/DECISIONS.json`, pushed before the freeze. The program takes no default
for a real corpus: without that file it refuses.

**OWNER DECISION 1. Who reviews, and how many?** (`reviewers`: 2, 3 or 4; names stay with the owner)
- Two: up to 47.5 hours each. One who leaves ends the review.
- Three: up to 31.7 hours each. Four: up to 23.75 hours each. Each is measured on fewer controls, and any one of them can
  fail a gate for all.
- Whoever reviews should know the fields of the corpus, or `cannot-tell` will fill the sheet.
- Default for made-up data: 2.

**OWNER DECISION 2. Is the owner one of them?** (`owner_reviews`)
- No: the reviewers have seen no proposal. The knowledge of the person who knows the corpus best is not used.
- Yes: he saw earlier proposals of these methods, wrote many pages, and may remember which links are recorded. The pairs
  he saw are excluded, but he may still recognise a method's habits. The report then says that he was a reviewer, and
  his verdicts are not blind in the full sense: half of all with two reviewers, a quarter with four.
- Default for made-up data: no.

**OWNER DECISION 3. May reviewers look things up outside the corpus?** (`outside_sources`)
- Yes: links can reach D3, the only level besides D5 that counts as valid. It takes longer, and reviewers may differ in how
  hard they search.
- No: quicker, and the same for everybody, but nothing is confirmed. "Valid" then means judgement alone, and no figure of
  the review can be used for ADR-2276 point 3.
- Default for made-up data: yes.

**OWNER DECISION 4. What is the smallest useful gain?** (`margin_percent`: 5, 10 or 15)
- The δ = 0.05 of the recovery test is a difference of AUCs. It does not carry over by itself to a share of a list. This
  is a judgement of worth, not of statistics: how many more good links in 100 repay the reading?
- 0.05: five more in 100. Easiest to hold up, hardest to fail. 0.10 and 0.15: a stricter "holds up", and a true gain must
  be larger by as much to show (section 5).
- Default for made-up data: 0.05.

**OWNER DECISION 5. Which snapshot?** (`snapshot`: `recovery` or `fresh`)
- The one of the recovery test (digest `ec968ec1…39b315`). It is sound for this question: no unlinked pair that a method
  proposes was scored for a result, nothing was tuned on it, and the pairs of its sample are excluded. The result is about
  the same pages as the recovery test. The pages are some weeks old: a link added since would be judged as missing.
- A fresh one: current, but needs its own census first, and the recovery result does not cover it.
- Default for made-up data: `recovery`, which has no effect there.

**OWNER DECISION 6. Where do reviewers work?** (`place`: `this-machine` or `handed-over`)
- On this machine: their file never leaves it. This fits the owner's words "local and private". Reviewers must come to it.
- Handed over: reviewers work where they like. Titles and openings of up to 950 pairs of **public** pages, and nothing
  else, leave the machine. It needs the owner's word, because he said that the kit's output stays local.
- Default for made-up data: `this-machine`.

**Chosen without waiting for the owner.** He may overrule each before the freeze, as a deviation: the sizes 150 and 100;
80 words; the careful tie-break; 3 minutes; the limits of section 9; kinds (a), (b) and (d) left for later.

## 16. Deviations
Each entry gives date, commit, what changed, why, and whether a list or a verdict had been seen. A change before `listing`
is allowed and changes the seed. After `listing` nothing changes but wording that proves ambiguous, by a dated entry.
