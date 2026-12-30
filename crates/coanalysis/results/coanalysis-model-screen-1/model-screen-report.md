# Directional screen by language models. No person judged anything.

**Directional screen by language models. No person judged anything.** This is not the blind review of ADR-2276 and counts for none of its points: not point 3 (passing), 5 (share of false finds) or 8 (novelty). It cannot switch on the interface of ADR-2279. "Supported" means that two models of one maker, reading the corpus alone, said yes and quoted it. It does not mean true, new or known elsewhere.

The screen can only order what is worth a review by people. No result of it is quoted as a precision, a false-find rate or a pass. Whatever the labels say, nothing is promoted by it.

**Who made this.** The rules, the code and the run are the work of language-model sessions of the same maker as the two models that judge, directed by the owner of the corpus. Those sessions had seen the results of the recovery test. The calls that judge are separate and are given none of that.

Question `coanalysis-model-screen-1`. Rules, terms and limits: `PROTOCOL-MODEL-SCREEN.md`. Freeze `136f6f9874c37d4b5bd1048b3dad9e78ed1500d05471582fcdb98d8e96b4b4c1`.

## Gates

| Model | Yes to known links | Yes to random pairs (no gate) | Difference, at least 0.25 | Same answer with the sides swapped, at least 0.80 | Same answer in the same order (no gate) | Most unusable in an arm, at most 0.05 | Passed |
|---|---|---|---|---|---|---|---|
| Opus | 0.50 | 0.04 | +0.46 | 0.97 | 1.00 | 0.00 | yes |
| Sonnet | 0.67 | 0.07 | +0.60 | 0.98 | 0.98 | 0.00 | yes |

Random pairs counted right, by a yes of both models: 0.04, at most 0.25. Passed: yes.

## Result

A gain is a difference of shares of supported pairs; in brackets its lower end (one-sided 98.33%, pairs of one page counted together). The minimum gain is 0.10. SN is the main comparison, as it reads links only. No method is free of the models' liking for similar texts: one that shows no gain by titles alone has only the mark for it, and no label.

| Method | Label or mark | Over NL | Over random | Opus alone | Sonnet alone | By titles, over NL |
|---|---|---|---|---|---|---|
| SN | clears the minimum gain (models only) | +0.43 (from +0.29) | +0.40 (from +0.25) | +0.43, +0.40 | +0.55, +0.49 | +0.44 (from +0.28) |
| KW | clears the minimum gain (models only) | +0.84 (from +0.76) | +0.81 (from +0.73) | +0.84, +0.81 | +0.90, +0.84 | +0.74 (from +0.58) |
| TS | clears the minimum gain (models only) | +0.67 (from +0.48) | +0.64 (from +0.45) | +0.68, +0.65 | +0.69, +0.63 | +0.61 (from +0.43) |

"No direction shown" is not evidence of no gain. Each share describes that list of that length on this snapshot, and nothing below it.

| Arm | Supported | Opus yes | Sonnet yes | Supported by title | Supported, text removed | Supported, none removed | Unusable: failed / malformed / quote not found |
|---|---|---|---|---|---|---|---|
| SN | 45 of 100 (0.45) | 45 of 100 (0.45) | 57 of 100 (0.57) | 53 of 100 (0.53) | 24 of 40 (0.60) | 21 of 60 (0.35) | 0 / 0 / 0 |
| KW | 87 of 100 (0.87) | 87 of 100 (0.87) | 93 of 100 (0.93) | 83 of 100 (0.83) | 50 of 55 (0.91) | 37 of 45 (0.82) | 0 / 0 / 0 |
| TS | 69 of 100 (0.69) | 70 of 100 (0.70) | 71 of 100 (0.71) | 70 of 100 (0.70) | 34 of 36 (0.94) | 35 of 64 (0.55) | 0 / 0 / 0 |
| NL | 1 of 100 (0.01) | 1 of 100 (0.01) | 1 of 100 (0.01) | 8 of 100 (0.08) | 1 of 19 (0.05) | 0 of 81 (0.00) | 0 / 0 / 0 |
| random | 4 of 100 (0.04) | 4 of 100 (0.04) | 7 of 100 (0.07) | 3 of 100 (0.03) | 2 of 67 (0.03) | 2 of 33 (0.06) | 0 / 0 / 0 |
| known true | 30 of 60 (0.50) | 30 of 60 (0.50) | 40 of 60 (0.67) | 37 of 60 (0.62) | 17 of 36 (0.47) | 13 of 24 (0.54) | 0 / 0 / 0 |

The pairs asked about again, by yes at first / with the sides swapped / in the same order / in the second wording. Only the swapped sides are a gate.

| Arm | Opus | Sonnet | Pairs |
|---|---|---|---|
| SN | 3 / 3 / 3 / 3 | 6 / 7 / 7 / 6 | 10 |
| KW | 11 / 11 / 11 / 11 | 12 / 12 / 12 / 12 | held back |
| TS | 8 / 8 / 8 / 8 | 8 / 8 / 8 / 8 | 10 |
| NL | 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 | 10 |
| random | 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 | 10 |
| known true | 3 / 3 / 3 / 3 | 5 / 5 / 5 / 5 | 10 |

Supported by text similarity, lower half and upper half: random: 1 of 50 (0.02), 3 of 50 (0.06). known true: 13 of 30 (0.43), 17 of 30 (0.57). Within known links the recorded status is the same for all, so a rise there suggests that the models follow similarity.

## Lists

9900 public pages, 3968711 candidate pairs.

| Arm | Place of its last pair | Excluded | Seen before | Page at its limit | Too few words | Markup in a text | Names the other page | Shared with SN | Shared with KW | Shared with TS | Shared with NL | Shared with random | Shared with known true |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| SN | 1736 | 1631 | <5 | <5 | 0 | 0 | 0 | – | 0 | <5 | <5 | 0 | 0 |
| KW | 171 | 71 | 0 | 0 | 0 | 0 | 0 | 0 | – | 6 | 0 | 0 | 0 |
| TS | 437 | 290 | <5 | 27 | held back | <5 | 0 | <5 | 6 | – | 0 | 0 | 0 |
| NL | 35324 | 33862 | held back | 1342 | <5 | 0 | 0 | <5 | 0 | 0 | – | 0 | 0 |
| random | held back | 0 | held back | 0 | held back | held back | 0 | 0 | 0 | 0 | 0 | – | 0 |
| known true | held back | 0 | 0 | 0 | held back | held back | 0 | 0 | 0 | 0 | 0 | 0 | – |

## What was shown

The last three columns say how far one figure alone tells the pairs of an arm from all others: 0.50 is not at all. The arms are not claimed to look alike.

| Arm | Words of a page | Words of a title | Text similarity | Pairs that lost text | Pairs within one domain | Most pairs on a page | By words | By lines | By titles |
|---|---|---|---|---|---|---|---|---|---|
| SN | 588 | 2.3 | 0.337 | 40 | 87 | 5 | 0.86 | 0.49 | 0.53 |
| KW | 289 | 2.2 | 0.370 | 55 | 80 | <5 | 0.25 | 0.48 | 0.48 |
| TS | 218 | 2.4 | 0.691 | 36 | 89 | 5 | 0.14 | 0.36 | 0.56 |
| NL | 547 | 2.2 | 0.136 | 19 | 8 | 5 | 0.76 | 0.65 | 0.48 |
| random | 422 | 2.2 | 0.111 | 67 | 58 | <5 | 0.50 | 0.52 | 0.48 |
| known true | 409 | 2.2 | 0.194 | 36 | 35 | <5 | 0.48 | 0.47 | 0.49 |

## Freeze

* Seed: commit `a3291d6750918f1d3bec737119b485e3c6b3673b`, pushed 2026-12-30T16:04:50Z, one of 1 registering commits pushed to the branch by the freeze; drand quicknet round 35288309, value `fcfc3ba137b6d9f9d8e8ad6a34fc71c52dfca9ceb6c166f77cc651fffd0b2c0e`, signature checked
* Rules `741a5f1376451f0327a4fa1b30b255b279563aefbbe7be485060e395f32394b0`
* Code `393c1522f723e01f87677073831677337062c146c24bb205d2679a6395451cc1`
* Snapshot `ec968ec12e304adbfc9d1f05e62572cb6ddeb147bccb37fc8a99332e6739b315`
* Pairs seen before, salted digest: `5ab2113dfc46c0d95977e1cf670cfaab7c044172edff035a2437e6db0ee90c2d`
* Models: `claude-opus-5-6`, `claude-sonnet-5-6`, each request in a context of its own; provider Anthropic; temperature not settable; program version 2.1.358
* Flags: `--safe-mode --restricted --strict-mcp-config --disable-slash-commands --no-session-persistence --no-chrome --effort medium --output-format stream-json --verbose --include-hook-events --tools  --setting-sources  --system-prompt`
