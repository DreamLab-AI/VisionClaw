# Protocol: directional screen by language models (screen `coanalysis-model-screen-1`)

> **Directional screen by language models. No person judged anything.** This is not the blind review of ADR-2276 and
> counts for none of its points: not point 3 (passing), 5 (share of false finds) or 8 (novelty). It cannot switch on the
> interface of ADR-2279. "Supported" means that two models of one maker, reading the corpus alone, said yes and quoted it.
> It does not mean true, new or known elsewhere.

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
SN is the **main comparison**: it reads links only, and section 5 takes lists of links out of the texts. KW and TS read
the same texts as the models, so a gain of theirs may be the models' own liking for similar texts. Section 7 has the mark
for that. The simplest method, number of links (NL), is the baseline.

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
  `PROTOCOL.md` 4.3; the recovery test scored it, or it is on the private list of pairs that somebody was shown before;
  either page already has 5 pairs in that arm; either page has fewer than 40 words left to show; either page still names
  the other. The same rules hold for every arm.
* The report gives, for each arm, the place of its last pair, the pairs passed over by each rule, and a table of pairs
  shared between arms. A pair in several arms is judged once and counts in each.
* Each share describes that list of that length on this snapshot, and nothing below it.
* The snapshot is that of the recovery test. No other is accepted, and one screen answers this question on any snapshot.
* Random pairs have the domains, tools and degree bands of recorded links. They are not a sample of all unlinked pairs,
  and a gain over them is not a gain over chance.
* Known true tests agreement with what the corpus records, not truth. Tools wrote many of its links.

## 4. Seed
Everything drawn, and the order of pairs with equal scores, follows from one master seed. It is the first 8 bytes of the
SHA-256 of `coanalysis-model-screen-1|<commit>|<code digest>|<round>|<value>`.

* **Commit**: the last commit on the public branch that changed this file, the crate, its tests, the parser or the two
  crates shared with the server. Any change of rules or code thus moves the seed.
* **Round**: a round of the public random beacon drand "quicknet", chain
  `52db9ba70e0cc0f6eaf7803dd07447a1f5477735fd3f661792ba94600c84e971`: the first at or after the time that commit carries
  **plus 6 hours**. `screen freeze` works out its number.
* **Value**: fetched from two public relays, which must agree. The signature of the round is checked with the crate
  `drand_core` against the public key written in the code. A round that is not out yet is refused.
* **Not known when pushed.** A commit can carry any time, so `screen freeze` also reads from GitHub when the commit was
  pushed. If the round was out by then, it refuses, and a new commit is needed. A push must follow its commit within 6
  hours.

Limit: whoever controls the branch could register again and again, at 6 hours a try. Every try is a public push.

## 5. What a model is shown
Of each page: its title, its domain, and its body as the recovery test edits it (`PROTOCOL.md` 4.1), up to 600 words.

* Every block that names or links the other page is removed, and what is left is joined with no mark. A random pair loses
  what its matched link makes it lose, as in the recovery test.
* Removed too: every unit with a wikilink and at most three words beside its wikilinks; every section headed as a list
  of other pages, such as "Related" or "See also"; properties (`key:: value`) and comments. Otherwise a model could count
  common neighbours, which would repeat SN.
* Never shown: front matter, ids, tools, relations, or that a link is recorded. Wikilinks appear as their labels.
* The whole text is then searched again for the other page's names, across bullets. A hit leaves out **that pair** and
  is counted by arm.

**By titles.** Every pair outside SN is also asked about by titles and domains alone, in a call of its own.

**Again.** 60 pairs, 10 from each arm, are asked about once more with the sides swapped, and once in a second wording.

At most 560 pairs and 2,280 calls: 1,120 with the texts, 920 by titles, 240 again.

## 6. Checks before the first call
The screen stops if any text shown names the other page, holds markup that section 5 removes, or is over 600 words. After
a failed check a repair needs a new freeze; after three the owner decides.

A table by arm gives words shown, words of the titles, pairs that lost text, pairs within one domain, the most pairs on
one page, and how far each of three figures alone tells an arm from all others. **It stops nothing**, and the arms are
not claimed to look alike: a model sees one pair in a fresh context and never learns what became of another.

## 7. Outcome, gain and labels
A pair is **supported** if both models answer yes and the program finds each quote, word for word, in the text shown for
its page. Anything else is not supported. A quote has at least 4 words. By titles, yes from both is enough. The two models
give **one** outcome per pair, never two: they are of one maker and not independent. No level D0 to D5 is given.

**Gain.** A gain is the difference of two shares, each with one success and one failure added. Its variance is
`Σ_p S_p² − Σ_i u_i²`, where `u_i` is the contribution of pair `i` to the gain and `S_p` the sum of `u_i` over the pairs
that hold page `p`; it is never taken below the variance for unrelated pairs. A pair in both lists contributes to both.
The lower end is the gain less 2.128 standard errors: one-sided 98.33%, 5% shared by three methods.

**Minimum gain: 0.10.** Below one more supported link in ten read, choosing the method over NL hardly repays anybody. A
smaller gain is also within the instrument's own bias: if a model says a false yes to 20% of similar pairs and 10% of
others, a method with no gain shows about 0.07.

| Label | When |
|---|---|
| **clears the minimum gain** (models only) | the lower ends of the gains over NL and over random are both above 0.10, and each model alone shows both gains above 0 |
| **points upward** (models only) | both lower ends are above 0 |
| **no direction shown** (models only) | anything else; this is not evidence of no gain |

**Mark.** KW or TS is marked **"may only repeat text similarity"** unless its gain over NL by titles alone has a lower
end above 0. A marked method counts for no decision. The mark is a bound and not a proof: by titles a model uses what it
knows already, and it knows little of the owner's own projects.

**Slope.** Within random pairs and within known links the report prints the supported share for the lower and the upper
half of text similarity. In known links the recorded status is the same for all, so a rise suggests that the models follow
similarity.

## 8. Gates
Each holds for each model. If one fails, no method gets a label, and all figures move to an appendix headed "not
reliable, a gate failed".

| Gate | Limit |
|---|---|
| yes to known true minus yes to random | at least 0.25 |
| yes to random | at most 0.25 |
| same answer on the 60 pairs with the sides swapped | at least 0.80; an unusable answer counts as another |
| unusable answers | at most 5% of any arm, with the texts and by titles |

Unusable: the call failed, the reply is not the JSON asked for, or a yes comes with a quote that is not in the text shown.
All count as no. The second wording is printed by arm and is no gate.

## 9. The models and how they are asked
* **Models:** `claude-opus-5-6` and `claude-sonnet-5-6`, each once per request. Effort medium. Temperature: not settable.
  Provider: Anthropic. Dates are in the private log. An answer counts only if that very model gave it.
* **Privacy.** Both models are hosted. The page texts go to the provider whose sessions already read this corpus, and
  nowhere else: no web, no search, no other service. Lists, requests, answers and results by pair stay in private folders
  on this machine. Public are counts, rates, intervals and agreement; a figure of the corpus or of the lists from 1 to 4
  is held back. How many pairs a model said yes to names no page and is printed.
* **Prompts.** `src/screen/prompts/`: one with the texts, one by titles, one second wording. Their SHA-256 is in the
  freeze. They were tried on made-up pages only.
* **One request, one context.** The kit holds no client of any provider. It writes a file per call with the prompt and
  the item and nothing else. The bin `model-caller` is given the folder of these files, and not the key. It starts the
  `claude` program once for each, and writes one answer file and a private log line: request digest, model, time, seconds,
  try, answer digest.
* **Tries.** If no answer arrives, the same request is sent again, at most twice. An answer that does not count is not
  asked for again. A call that failed is unanswered. At the account's limit the run stops, and open calls stay open.
* **Context.** The program is started with its safe mode, no tools, no MCP servers, no skills or commands, no settings, no
  hooks, no memory and no instruction files, with documented switches only, in one folder that is always empty and always
  `/tmp/reading-room`, outside every repository. All calls share it, so that its path, which a model sees, never differs;
  that it is empty is checked before each call. The freeze records the program's version, every flag and variable, and
  a digest of what its first event says of tools, servers, skills, commands, memory, agents and plugins.
* **Every call is checked.** The program prints all its events. If a call shows a tool, a server, a skill, a command, a
  memory folder, a hook, an unknown event, another version or shape than the frozen one, or far more input than its
  request explains, it counts as unanswered and **the run stops**.

**The context is not empty.** Beside prompt and item every call holds five things: a line that says the model is an agent
of the provider; a billing line; a block on the environment (folder, system, model, date, and general advice on untrusted
files); a block naming the account that makes the call; and the provider's own lines, among them one on estimates of time.
They are the same in every call of a model, but for the date if a run passes midnight. Before the freeze `model-caller
probe` asks each model to list all it was given; on the trial neither named a tool, a file or a note on any project. The
account block cannot be switched off. It is accepted,
because it is the same in every call and for every arm, so it cannot favour one; it carries no result, method, score or
arm; and it goes only to the provider that already holds that account. Its limit: it tells the model whose account is
asking, and so, by inference, whose corpus this may be. A model that knows of that person could bring prior knowledge to
every pair alike. That would be a constant shift, which the random and known-true arms measure, and not a difference
between arms.

## 10. Steps and log
`results/coanalysis-model-screen-1/model-screen-runs.jsonl` on the branch `coanalysis/blind-review` of
`github.com/DreamLab-AI/VisionClaw`; no other address is accepted. A person pushes each line, and the program goes on
only when it reads the line back from there.

| Step | Public first | Then |
|---|---|---|
| `freeze` | rules, code, table of section 11 | `model-screen-freeze.json` |
| `prepare` | freeze; line `listing` | list, key, checks; `checks-failed` if one fails |
| `start` | line `asking` with a digest of list, key, calls, counts and checks | one file per request, in a second folder |
| `collect` | – | answers are checked against request, model and log of calls, and kept; it says only how many |
| `score` | line `scoring` with the digest of all answers | the report, once; line `complete` |

* Nothing is scored while a call is open. There is no flag to do so.
* After `asking` no list may be made again, and the bound files may not change. After `scoring` no answer is taken.
* **A `scoring` line that is not followed by `complete` is published as a screen without a result.** So is `void`, with
  one of four reasons: calls unfinished, context not clean, data lost, owner ends it. Neither is repeated.
* The branch should be protected against rewriting. The program cannot see whether it is.

## 11. Tests on made-up data
`results/coanalysis-model-screen-1/model-screen-synthetic-tests.md` must be of the frozen code, with every row passed.
Simulated models answer every call through the real reader. Rows: methods that beat NL; true shares of 0.10 against 0.40
with independent errors; no gain; no gain but twice the false yeses on similar texts; models that follow similarity
alone; lenient, coin-tossing, strict, changeable and quote-inventing models; planted leaks; and drawn outcomes for labels
and coverage. The interval is tested for coverage in the crate as well.

**Power**, from the review of the draft, for observed shares with 100 pairs per list and page effects of 30% of the
variance: NL 0.05 against 0.25 clears the minimum in 36%, against 0.30 in 73%, against 0.35 in 93%; at least "points
upward" is shown for 0.05 against 0.25 in 97%. **This code gives less**, 30%, 64%, 87% and 94%, because it lets
the pairs of every method, and not only of NL, lie on few pages with 5 pairs each. The condition that each model alone shows
a gain is not in these figures and lowers them further. NL 0.15 against 0.35 points upward in
78%, and NL 0.30 against 0.50 in 66%.

## 12. What this cannot show
* **Truth, novelty, use.** The models read the corpus alone. They may have met the public pages in training.
* **Independence.** Two models of one maker. Their agreement is no evidence that a link is right.
* **Circularity.** Bounded by the mark, the slope and SN, not removed. What a text says of the other page without its
  name can still help known true, KW and TS; the report gives the supported share for pairs that lost text and those that
  lost none.
* **An empty context.** The reviewer's context is not empty: the identity line, the billing line, the environment block,
  the account block and the provider's own lines are in it, all constant but for the date (section 9).
* **What the provider does** behind its interface. Isolation is checked by what the program reports of each call.
* **Access.** The two folders are apart, but under one account of one machine. A call has no tools to read either.
* **Other lists.** Longer lists, other snapshots, open chains, and the kinds (a), (b) and (d) of ADR-2275.

## 13. Deviations
None.
