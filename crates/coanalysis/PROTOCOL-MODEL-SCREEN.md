# Protocol: directional screen by language models (screen `coanalysis-model-screen-1`)

> **Directional screen by language models. No person judged anything.** This is not the blind review of ADR-2276 and
> counts for none of its points: not point 3 (passing), 5 (share of false finds) or 8 (novelty). It cannot switch on the
> interface of ADR-2279. "Supported" means that two models of one maker, reading the corpus alone, said yes and quoted it.
> It does not mean true, new or known elsewhere.

**Who made this.** These rules, the code and the run are the work of language-model sessions of the same maker as the
two models that judge, directed by the owner of the corpus. Those sessions had seen the results of the recovery test
when they wrote the rules. The calls that judge are separate calls and are given none of that. The head of the report
says so too.

**Registered** by the push of the last commit that changes this file or the code it names (section 4), before any list
exists. After that, changes go only into section 13, with a date. Records: ADR-2275, ADR-2276. The recovery test is
`PROTOCOL.md`, run `coanalysis-1`; "`PROTOCOL.md` n" is a section of it. The rules for a later review by people are
`PROTOCOL-BLIND-REVIEW.md`, a draft; this screen is no part of it. Corpus: public pages only. No page is named here.

## 1. Question and stop rule
The recovery test showed that shared neighbours (SN), keyword search (KW) and text similarity (TS) find hidden recorded
links again. It says nothing about the pairs they propose that are **not** recorded. This screen asks two language
models: among the first pairs of each method, do more seem worth a link than among the first pairs of the simplest
method, and than among matched random pairs?

**Stop rule.** The screen can only order what is worth a review by people. No result of it is quoted as a precision, a
false-find rate or a pass. Whatever the labels say, nothing is promoted by it: no candidate, no method, no interface.

## 2. What is compared
SN is the **main comparison** because it reads links only. It is not free of the bias that section 7 marks: pages that
share neighbours tend to have similar texts, and models may say yes to similar texts. KW and TS read the same texts as
the models, so the bias can be larger there. **No method here is free of it.** The pass by titles alone and the random
arm bound it for all three, by one rule. The simplest method, number of links (NL), is the baseline.

NM (one page naming the other) is not judged here. It scores 0 or 1, so its list would be a draw from ties, and what it
goes by is hidden from the models. Its bar stays open, so "best simple method" means the best of SN, KW, TS and NL. This
departs from `PROTOCOL.md` section 2 and ADR-2276 point 2.

## 3. The list

| Arm | Pairs | From |
|---|---|---|
| SN, KW, TS | the first 100 each | the method's own order of missing links, as in a bundle (ADR-2280) |
| NL | the first 100 | the same |
| random | 100 | unlinked pairs matched to recorded links as in `PROTOCOL.md` 5 |
| known true | 60 | recorded links, hidden as in the recovery test |

* Going down each arm's order, a pair is passed over by the first of these rules that forbids it: it is excluded by
  `PROTOCOL.md` 4.3; it was seen before (below); either page already has 5 pairs in that arm; either page has fewer than
  40 words left to show; the text of either page holds `[[`, `]]`, `urn:` or a property; either page still names the
  other. The same rules hold for every arm.
* The report gives, for each arm, the place of its last pair, the pairs passed over by each rule, and a table of pairs
  shared between arms. A pair in several arms is judged once and counts in each.
* Each share describes that list of that length on this snapshot, and nothing below it.
* The snapshot is that of the recovery test. No other is accepted, and one screen answers this question on any snapshot.
* Random pairs have the domains, tools and degree bands of recorded links. They are not a sample of all unlinked pairs,
  and a gain over them is not a gain over chance.
* Known true tests agreement with what the corpus records, not truth. Tools wrote many of its links.

**Pairs seen before.** They are every pair that the recovery test scored or tried, linked and unlinked, and no other.
`screen seen` makes the list from the private files of that run, which must have the digests in its public report,
before these rules are pushed. The list stays private. The line below holds SHA-256 over a random 32-byte salt, also
private, and the list. `screen freeze` refuses another list, or an empty line. So the list was chosen before the seed
was known. No digest without the salt is published: it would let anybody test whether a guessed list is the true one.

Seen-pairs digest: `5ab2113dfc46c0d95977e1cf670cfaab7c044172edff035a2437e6db0ee90c2d`

**What is missing from it.** A check of proposals on 19 November was never recorded as a list (deviation D3 of
`PROTOCOL.md` says that it is unrecorded), so its pairs cannot be left out. Some may be judged here. The models know
nothing of that check, but whoever wrote these rules may have been led by it, and a gain may lean on pairs that were
already looked at. For this too the screen counts as directional only.

## 4. Seed
Everything drawn, and the order of pairs with equal scores, follows from one master seed. It is the first 8 bytes of the
SHA-256 of `coanalysis-model-screen-1|<commit>|<code digest>|<round>|<value>`.

* **Commit**: the last commit on the public branch that changed this file, the crate, its tests, the parser or the two
  crates shared with the server. Any change of rules or code thus moves the seed.
* **Round**: a round of the public random beacon drand "quicknet", chain
  `52db9ba70e0cc0f6eaf7803dd07447a1f5477735fd3f661792ba94600c84e971`: the first at or after the time at which GitHub
  recorded the push of that commit, **plus 6 hours**. The time that the commit itself carries counts for nothing.
  `screen freeze` works out the number.
* **Value**: fetched from two public relays, which must agree. The signature of the round is checked with the crate
  `drand_core` against the public key written in the code. A round that is not out yet is refused.
* **Not known when pushed**, as the round is always 6 hours after the push. There is no deadline for the push.

**Trying for a better seed.** One push fixes one round, so a push must offer one commit only. `screen freeze` reads the
branch's history from GitHub and refuses if

* the registering commit was not the last commit of the push that first brought it;
* a merge set the rules or the code back to an earlier commit;
* the history shows any force push or any deletion of the branch, at any time;
* the history is longer than the 100 entries that one answer holds.

`screen prepare` makes the same checks. If the branch was rewritten or deleted before `listing`, the screen can be
registered only on a branch of another name. That name is changed in the code and in section 10, and section 13 names
the old branch, every registering commit pushed to it, and the reason. After `listing` there is no such way.

Not enforced: somebody could wait for a seed, dislike it, and push a further commit that changes rules or code. That
leaves both commits in the public history, and a freeze after more than one such commit since the first push of these
rules must be read with that in mind. `screen freeze` prints how many registering commits were pushed to the branch, and
the report states it. The program does not see other branches, deleted ones among them, or forks: seeds tried there
leave no trace that it could find. It accepts only the branch of section 10. What a seed can change is limited: the
orders of SN, KW, TS and NL depend on it only where scores are equal, so nearly all of those lists can be worked out
before the push. The random and known-true arms, the order of the items and the sides do depend on it.

## 5. What a model is shown
Of each page: its title, its domain, and its body as the recovery test edits it (`PROTOCOL.md` 4.1), up to 600 words.

* Every block that names or links the other page is removed, and what is left is joined with no mark. A random pair
  loses what its matched link makes it lose, as in the recovery test.
* Removed too: every unit with a wikilink and at most three words beside its wikilinks; every section headed as a list
  of other pages, such as "Related" or "See also"; properties (`key:: value`) and comments. Otherwise a model could
  count common neighbours, which would repeat SN.
* Never shown: front matter, ids, tools, relations, or that a link is recorded. Wikilinks appear as their labels.
* The whole text is then searched again for the other page's names, across bullets. A hit leaves out **that pair** and
  is counted by arm.

**By titles.** Every pair, of every arm, is also asked about by titles and domains alone, in a call of its own.

**Again.** 60 pairs, 10 from each arm, are asked about three times more: with the sides swapped, in the same order, and
in a second wording. Only the swapped order is a gate.

At most 560 pairs and 2,600 calls: 1,120 with the texts, 1,120 by titles, 360 again. Tries after a failure (section 9)
and one made-up question at each start of the runner come on top.

## 6. Checks before the first call
The screen stops if any text shown names the other page, holds markup that section 5 removes, or is over 600 words.
Section 3 passes over such pairs one by one, so no single page can cause this: a hit means a fault in the kit. After a
failed check a repair needs a new freeze; after three the owner decides.

A table by arm gives words shown, words of the titles, mean text similarity, pairs that lost text, pairs within one
domain, the most pairs on one page, and how far each of three figures alone tells an arm from all others. **It stops
nothing**, and the arms are not claimed to look alike: a model sees one pair in a fresh context and never learns what
became of another.

## 7. Outcome, gain and labels
A pair is **supported** if both models answer yes and the program finds each quote in the text shown for its page.
Anything else is not supported. By titles, yes from both is enough. The two models give **one** outcome per pair, never
two: they are of one maker and not independent. No level D0 to D5 is given.

**Quotes** are compared by folded words, with the function that the recovery test uses (`fold_tokens` in
`src/names.rs`). It brings the text to Unicode form NFKD, drops combining marks, makes it lower case, takes each
unbroken run of the letters a to z and the digits as a word, and folds plurals and British and American spellings. White
space and punctuation thus do not count. The words of the quote must stand in the text in the same order with none
between them, and there must be at least 4. A quote of fewer, or one that is not found, makes the answer unusable. The
prompt also asks that a quote have at most 40 words and not repeat the title; the program does not check that. It checks
only that the words are there, and not that they support the relation.

**Gain.** A gain is the difference of two shares, each with one success and one failure added. Its variance is
`Σ_p S_p² − Σ_i u_i²`, where `u_i` is the contribution of pair `i` to the gain and `S_p` the sum of `u_i` over the pairs
that hold page `p`; it is never taken below the variance for unrelated pairs. A pair in both lists contributes to both.
The lower end is the gain less 2.128 standard errors: one-sided 98.33%, 5% shared by three methods. In
simulation the lower end held in 97.8 to 99.0%, against 98.33% nominal.

**Minimum gain: 0.10.** Below one more supported link in ten read, choosing the method over NL hardly repays anybody. A
smaller gain is also within the instrument's own bias: if a model says a false yes to 20% of similar pairs and 10% of
others, a method with no gain shows about 0.07.

| Label | When |
|---|---|
| **clears the minimum gain** (models only) | the lower ends of the gains over NL and over random are both above 0.10, and each model alone shows both gains above 0 |
| **points upward** (models only) | both lower ends are above 0 |
| **no direction shown** (models only) | anything else; this is not evidence of no gain |

**Mark.** One rule for SN, KW and TS: a method is marked **"may only repeat text similarity"** unless its gain over NL
by titles alone has a lower end above 0. A marked method shows the mark in place of a label, whatever its label would
have been, and counts for no decision. The mark is a bound and not a proof: by titles a model uses what it knows
already, and it knows little of the owner's own projects. So a method may be marked although it finds more than similar
texts.

**Slope.** Within random pairs and within known links the report prints the supported share for the lower and the upper
half of text similarity. In known links the recorded status is the same for all, so a rise suggests that the models
follow similarity.

## 8. Gates
If one fails, no method gets a label, and all figures move to an appendix headed "not reliable, a gate failed".

| Gate | Limit |
|---|---|
| each model: yes to known true minus yes to random | at least 0.25 |
| both together: random pairs counted right | at most 0.25 |
| each model: same answer on the 60 pairs with the sides swapped | at least 0.80; an unusable answer counts as another |
| each model: unusable answers | at most 5% of any arm, with the texts and by titles |

**Of the random pairs, at most 0.25 are counted right (both models yes, with quotes found).** Each model's own share of
yes to random pairs is reported beside it and is no gate. The reason: a pair counts only when both models say yes, so
only what both let through can distort the result. On a made-up trial of 24 random pairs within tiny domains one model
said yes to 6 and the other to 1. A limit of 0.25 for each model would have left the first one's pass to chance, while
what the screen counts is the pairs that both accept. What this gives up: one lenient model alone no longer stops the
screen, as long as it tells known links from random pairs by 0.25.

**Same order.** How often a model gives the same answer when the very same request is sent again is reported beside the
gate on swapped sides. If it is much the higher of the two, the order of the pages matters; if both are low, the model
wavers.

Unusable: the call failed, the reply is not the JSON asked for, or a yes comes with a quote that is not in the text
shown. All count as no. The same order and the second wording are printed by arm and are no gates.

**How often honest models pass.** The gate on unusable answers, with the texts, worked out exactly for two models that
err independently, if so many of their yeses have a quote that is wrong even after folding. First with yes to 70% of
known links, 50% of each method's pairs, 30% of NL's and 10% of random ones, then with yes to 90%, 70%, 50% and 20%:

| Wrong quotes | 1% | 2% | 3% | 5% | 8% |
|---|---|---|---|---|---|
| fewer yeses | 99.8% | 97.7% | 90.3% | 55.0% | 7.1% |
| more yeses | 99.5% | 93.7% | 74.9% | 19.2% | 0.1% |

So it holds back a model that invents one quote in twenty, and is meant to. The other two, for shares that hold for
every pair alike, by the binomial distribution:

| Random pairs that both models truly accept | 10% | 15% | 20% | 25% | 30% | 35% | 40% |
|---|---|---|---|---|---|---|---|
| the joint gate passes | 100.0% | 99.7% | 91.3% | 55.3% | 16.3% | 2.1% | 0.1% |

A gate on 100 pairs cannot stop every pair of lenient models. Of 6,000 simulated panels in which both models say yes to
the same 40% of random pairs, with 1% of quotes wrong, 11 passed (0.18%; the binomial distribution gives 0.20%).

| Answers that change when the sides are swapped | 5% | 10% | 15% | 20% |
|---|---|---|---|---|
| one model passes | 100.0% | 99.4% | 89.4% | 57.6% |
| both pass, if independent | 100.0% | 98.9% | 79.9% | 33.2% |

**Measured before registration, on made-up pages of about 70 words**, with real calls and the frozen prompts. There were
72 pairs drawn from 67 pages (24 known links, 24 pairs with a common neighbour, 24 random ones within a domain), and 27 pairs
that the kit drew from 43 pages:

| | Opus | Sonnet |
|---|---|---|
| same answer, sides swapped | 92 of 99 | 98 of 99 |
| same answer, same order | 96 of 99 | 98 of 99 |
| yes to known links, of 24 | 18 | 21 |
| yes to random pairs, of 24 | 1 | 6 |
| difference | 0.71 | 0.63 |
| unusable answers | 0 | 0 |

Both said yes to 1 of the 24 random pairs. These figures led to the joint gate; the other limits were not moved. In two
smaller trials, with 6 repeated pairs each, the models changed 1 and 2 answers, then 1 and 1, when the sides were
swapped, and none in the same order in the one trial that asked for it. Asked anew, some of these changes came back and
some did not. Pages of the corpus are longer, up to 600 words here, so its figures may differ.

## 9. The models and how they are asked
* **Models:** `claude-opus-5-6` and `claude-sonnet-5-6`, both for every request. Effort medium. Temperature: not
  settable. Provider: Anthropic. Dates are in the private log. An answer counts only if that very model gave it.
* **Privacy.** Both models are hosted. The page texts go to the provider whose sessions already read this corpus, and
  nowhere else: no web, no search, no other service. Lists, requests, answers and results by pair stay in private
  folders on this machine. Public are counts, rates, intervals and agreement. A figure of the corpus or of the lists
  from 1 to 4 is held back in every table and in the JSON file, and so is one that would give such a figure away by a
  sum or a difference. How many pairs a model said yes to names no page and is printed, except for a group of 1 to 4
  pairs.
* **Prompts.** `src/screen/prompts/`: one with the texts, one by titles, one second wording. Their SHA-256 is in the
  freeze. They were tried on made-up pages only.
* **One request, one context.** The kit holds no client of any provider. It writes a file per call with the prompt and
  the item and nothing else. The bin `model-caller` is given the folder of these files, and not the key. It starts the
  `claude` program once for each, and writes one answer file and a private log line: request digest, model, time,
  seconds, try, answer digest.
* **Tries.** If no answer arrives, the same request is sent again, at most twice. An answer that does not count is not
  asked for again. A call that failed is unanswered. At the account's limit the run stops and the call that met it stays
  open; calls that had used up their tries before it count as failed. After five failures in a row the run stops, and
  those of them that got no answer stay open.
* **Settings.** The freeze holds every setting of the runner: the longest time of a try (300 seconds), the tries, the
  failures that end a run, the limit on input, the flags and the variables. None can be given on the command line. Only
  the number of calls that run at a time can. It cannot matter to an answer: each call is a process of its own with one
  fixed request, and knows of no other.
* **Context.** The program is started with its safe mode, no tools, no MCP servers, no skills or commands, no settings,
  no hooks, no memory and no instruction files, with documented switches only, in one folder that is always empty and
  always `/tmp/reading-room`, outside every repository. All calls share it, so that its path, which a model sees, never
  differs; that it is empty is checked before each call. The freeze records the program's version, every flag and
  variable, and a digest of what its first event says of tools, servers, skills, commands, memory, agents and plugins.
* **Every call is checked.** The program prints all its events. If a call shows a tool, a server, a skill, a command, a
  memory folder, a hook, an unknown event, another version or shape than the frozen one, or far more input than its
  request explains, that is a breach. **The run then stops for good.** The screen is void, the snapshot is spent, and
  the public log says `void` with the reason `context-not-clean`. The program refuses to go on, to collect or to score.
* **Before the first call** of each start the runner asks one made-up question and checks it in the same way. It is
  asked of Sonnet only and is not in the log of calls. So a program that was updated since the freeze is found while no
  pair has been asked about, and that voids nothing: the frozen version is put back. The program should not be allowed
  to update itself during the run.
* **What the check on input misses.** It allows one token for every 2 bytes of the request beyond the frozen context,
  and text takes about one for every 4. So some 300 to 2,500 tokens of added text could pass by this figure alone. The
  other checks would have to find them.

**The context is not empty.** Beside prompt and item every call holds five things: a line that says the model is an
agent of the provider; a billing line; a block on the environment (folder, system, model, date, and general advice on
untrusted files); a block naming the account that makes the call; and the provider's own lines, among them one on
estimates of time. They are the same in every call of a model, but for the date if a run passes midnight. Before the
freeze `model-caller probe` asks each model to list all it was given; on the trial neither named a tool, a file or a
note on any project. The account block cannot be switched off. It is accepted, because it is the same in every call and
for every arm, so it cannot favour one; it carries no result, method, score or arm; and it goes only to the provider
that already holds that account. Its limit: it tells the model whose account is asking, and so, by inference, whose
corpus this may be. A model that knows of that person could bring prior knowledge to every pair alike. That would be a
constant shift, which the random and known-true arms measure, and not a difference between arms.

**Note after the run, 31 December 2026. It changes nothing in the finished screen, its rules or its result.** For any
later run the program is stricter about `/tmp/reading-room`. The path stays, because a model sees it, but others on the
machine can guess it. The program now makes the folder with mode 0700 if it is missing, and refuses it unless it is a
real folder and no link, belongs to the user who runs the program, has mode 0700 and is empty. The folder is checked and
then entered by its path, which is safe only where nobody else can replace it: so it is also refused unless the folder
it lies in is sticky, or belongs to the user and no other may write to it. All this is checked before each call, and
nothing is asked if it fails; and again after each call, and then a good answer does not count. A breach, a limit or a
missing answer stays what it is, and the state of the folder is logged beside it. As calls that run at a time share the
folder, a check that fails is made once more after 200 milliseconds, so that a file that one of them has there for a
moment costs no other its answer. Another user of the machine who makes the folder first can keep a run from starting.
Nothing is asked and nothing is voided then; have that user, or an administrator, remove the folder and start again.
What a model is shown is the same as before.

## 10. Steps and log
`results/coanalysis-model-screen-1/model-screen-runs.jsonl` on the branch `coanalysis/blind-review` of
`github.com/DreamLab-AI/VisionClaw`; no other address is accepted. The lines `listing`, `checks-failed` and `asking` are
pushed by whoever runs the screen, and the program goes on only when it reads them back from there. The lines `scoring`,
`complete` and `void` are pushed by the program itself, never by force, and read back.

**Before the push:** finish code and records; make the table of section 11; run `screen seen`; fill in the digest line
as the **last** commit; push once, with nothing after it. Then wait 6 hours and run `freeze`.

| Step | Public first | Then |
|---|---|---|
| `freeze` | rules, code, table of section 11 | `model-screen-freeze.json` |
| `prepare` | freeze; line `listing` | list, key, checks; `checks-failed` if one fails |
| `start` | line `asking` with a digest of list, key, calls, counts and checks, and one of the path of the second folder and all requests | one file per request, in that folder, once |
| `collect` | – | answers are checked against request, model and log of calls, and kept; it says only how many |
| `score` | line `scoring` with the digest of all answers and of the log of calls | the report, once; line `complete` with its digest, pushed with it |

* Nothing is scored while a call is open. There is no flag to do so.
* After `asking` no list may be made again, the bound files may not change, no other folder is taken, and the requests
  are not written a second time. `score` first checks every answer once more against its request and the log of calls.
  After `scoring` no answer is taken.
* **Nothing is worked out before `scoring` is public**, and `complete` follows at once with the report. If that push
  fails, the same command publishes the same report later.
* **A screen that began to ask is spent, whatever becomes of it.** `void` can be given after `asking` and after
  `scoring`, with one of four reasons: calls unfinished, context not clean, data lost, owner ends it. If a report was
  made by then, it is published with the `void` line. A `scoring` line that neither `complete` nor `void` follows is to
  be read as a screen whose result was seen and not published. None of these is repeated, on this snapshot or another.
* The main branch is not merged into this one between the registering push and `prepare`: a change in the parser or a
  shared crate would be a new registering commit.
* The branch should be protected against rewriting. The program cannot see whether it is.

## 11. Tests on made-up data
`results/coanalysis-model-screen-1/model-screen-synthetic-tests.md` must be of the frozen code, with every row passed.
Simulated models answer every call through the real reader. Rows: methods that beat NL; true shares of 0.10 against 0.40
with independent errors; no gain; no gain but twice, and five times, the false yeses on similar texts; models that
follow similarity alone; models whose quotes have other marks, capitals and spaces; two lenient models that accept the
same random pairs; one lenient model beside a strict one; coin-tossing, strict, changeable and quote-inventing models;
planted leaks; and drawn outcomes for labels and coverage. The interval is tested for coverage in the crate as well.

**Power**, from the review of the draft, for observed shares with 100 pairs per list and page effects of 30% of the
variance: NL 0.05 against 0.25 clears the minimum in 36%, against 0.30 in 73%, against 0.35 in 93%; at least "points
upward" is shown for 0.05 against 0.25 in 97%. **This code gives less**, 30%, 64%, 87% and 94%, because it lets the
pairs of every method, and not only of NL, lie on few pages with 5 pairs each. The condition that each model alone shows
a gain, and the mark that takes a label away, are not in these figures and lower them further. NL 0.15 against 0.35
points upward in 78%, and NL 0.30 against 0.50 in 66%.

## 12. What this cannot show
* **Truth, novelty, use.** The models read the corpus alone. They may have met the public pages in training.
* **Independence.** Two models of one maker. Their agreement is no evidence that a link is right.
* **Circularity.** Bounded by the mark, the slope and the random arm, not removed, for SN no less than for KW and TS.
  What a text says of the other page without its name can still help known true, KW and TS; the report gives the
  supported share for pairs that lost text and those that lost none.
* **An empty context.** The reviewer's context is not empty: the identity line, the billing line, the environment block,
  the account block and the provider's own lines are in it, all constant but for the date (section 9).
* **What the provider does** behind its interface. Isolation is checked by what the program reports of each call.
* **Access.** The two folders are apart, but under one account of one machine. A call has no tools to read either.
* **The operator.** Whoever runs the screen has the machine, the private folders and the program, and could always make
  up answers, or ask the models privately and never freeze. Nothing here can prove otherwise. What a reader can check
  from the public log: that the rules, code, settings and seen pairs were fixed before the seed; that one list and one
  folder of requests were bound before any request was written; that the answers were bound before the report; that
  every step was pushed in order; and that a screen that began has an end. If the owner opens the private folders to
  somebody, that person can also check every answer against the raw output of its call, all by digest.
* **Other lists.** Longer lists, other snapshots, open chains, and the kinds (a), (b) and (d) of ADR-2275.

## 13. Deviations
None.
