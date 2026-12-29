# Hidden-link recovery by the simple methods: `coanalysis-1`

This run hides recorded links and asks whether simple methods find them again. It measures recovery, not discovery.

Rules: `PROTOCOL.md`. Counts of 1 to 4 are printed as <5. Figures that would give such a count away are held back.

| Freeze | Value |
|---|---|
| Freeze digest | `6c54f502ce1aa8be2f1a2411ecf157467cced25b0d1d338964b519901b658ea5` |
| Code and protocol | `46563b6a1203382267ad8b7b53c63d784f9f244de6322bff2363f3a7670f7607` |
| Toolchain | `rustc 1.99.1 (58cf8f9c3 2026-10-13); binary: rustc; commit-hash: 58cf8f9c35b355199727627d07ae34a4e2846d67; commit-date: 2026-10-13; host: x86_64-unknown-linux-gnu; release: 1.99.1; LLVM version: 23.1.1` |
| Snapshot | `ec968ec12e304adbfc9d1f05e62572cb6ddeb147bccb37fc8a99332e6739b315` |

Bootstrap replicates 9999, seeds per plant 20, chains per shuffle 200.

## Primary results (section 2)

Intervals at 98.33%; δ = 0.05. Ends are not rounded before they are compared.

| Method | A | Gain over NL | A − 0.5 | Label | Gain, no text lost | Marks |
|---|---|---|---|---|---|---|
| SN | 0.8107 | 0.3093 [0.2931, 0.3265] | 0.3107 [0.2962, 0.3245] | **recovers** | 0.2844 [0.2584, 0.3114] | none |
| KW | 0.7999 | 0.2985 [0.2764, 0.3203] | 0.2999 [0.2851, 0.3148] | **recovers** | 0.3036 [0.2688, 0.3380] | none |
| TS | 0.7962 | 0.2948 [0.2754, 0.3149] | 0.2962 [0.2806, 0.3118] | **recovers** | 0.2954 [0.2651, 0.3267] | none |

**Stop rule:** left after the marks: SN, KW, TS. Work may go on to blind review, under its own registration.

NM scored 0 for every item after hiding, as it must, and has no recovery result. Replicates drawn again: 0.

## Secondary results

No decision rests on these. Intervals at 95%.

| Method | A at L3 |
|---|---|
| KW | 0.7999 [0.7878, 0.8120] |
| NL | 0.5013 [0.4881, 0.5145] |
| SN | 0.8107 [0.7992, 0.8222] |
| TS | 0.7962 [0.7836, 0.8090] |

| Gain between methods | Value |
|---|---|
| SN − KW | 0.0108 [-0.0037, 0.0250] |
| SN − TS | 0.0145 [0.0011, 0.0280] |
| KW − TS | 0.0037 [-0.0099, 0.0170] |

### Subsets

No results are given for fewer than 5 matches.

| Subset | Matches | A of NL | Gain SN | Gain KW | Gain TS |
|---|---|---|---|---|---|
| no text lost | 4006 | 0.4993 [0.4782, 0.5196] | 0.2844 [0.2632, 0.3063] | 0.3036 [0.2755, 0.3317] | 0.2954 [0.2702, 0.3208] |
| not derivable by the wide rule | 5490 | 0.5011 [0.4838, 0.5181] | 0.2935 [0.2761, 0.3113] | 0.3094 [0.2861, 0.3323] | 0.3115 [0.2913, 0.3318] |
| same domain | 5674 | 0.5014 [0.4837, 0.5187] | 0.3046 [0.2869, 0.3232] | 0.2918 [0.2681, 0.3151] | 0.3031 [0.2822, 0.3243] |
| different domains | 4326 | 0.5012 [0.4809, 0.5214] | 0.3251 [0.3055, 0.3449] | 0.3112 [0.2844, 0.3378] | 0.2989 [0.2763, 0.3218] |
| relation applies-to | <5 | – | – | – | – |
| relation bridges-to | 567 | 0.5039 [0.4504, 0.5569] | 0.2916 [0.2406, 0.3431] | 0.2778 [0.2061, 0.3478] | 0.2813 [0.2235, 0.3400] |
| relation constrains | <5 | – | – | – | – |
| relation contrasts-with | 621 | 0.5060 [0.4549, 0.5581] | 0.3769 [0.3262, 0.4269] | 0.2808 [0.2136, 0.3460] | 0.3295 [0.2712, 0.3864] |
| relation depends-on | 422 | 0.5008 [0.4383, 0.5616] | 0.3395 [0.2804, 0.3996] | 0.2680 [0.1857, 0.3511] | 0.2509 [0.1813, 0.3205] |
| relation describes | <5 | – | – | – | – |
| relation enables | 1892 | 0.5007 [0.4700, 0.5300] | 0.3366 [0.3097, 0.3654] | 0.3363 [0.2988, 0.3745] | 0.3083 [0.2767, 0.3415] |
| relation evaluates | <5 | – | – | – | – |
| relation has-part | 1009 | 0.4928 [0.4534, 0.5319] | 0.3366 [0.3008, 0.3742] | 0.3654 [0.3195, 0.4117] | 0.3251 [0.2812, 0.3691] |
| relation implemented-in-layer | 142 | 0.5262 [0.3941, 0.6408] | 0.2983 [0.1908, 0.4213] | 0.2011 [0.0407, 0.4022] | 0.1223 [-0.0088, 0.2970] |
| relation implements | 475 | 0.4973 [0.4396, 0.5548] | 0.3671 [0.3154, 0.4198] | 0.3390 [0.2689, 0.4080] | 0.3202 [0.2633, 0.3790] |
| relation improves | <5 | – | – | – | – |
| relation informs | <5 | – | – | – | – |
| relation is-a | 1437 | 0.5039 [0.4688, 0.5384] | 0.2276 [0.1938, 0.2634] | 0.3178 [0.2702, 0.3659] | 0.3337 [0.2881, 0.3793] |
| relation measured-by | <5 | – | – | – | – |
| relation mitigated-by | <5 | – | – | – | – |
| relation produces | held back | – | – | – | – |
| relation reduces | 20 | 0.5000 [0.1468, 0.8025] | 0.2438 [0.0208, 0.5251] | 0.1775 [-0.1296, 0.5804] | -0.0725 [-0.3838, 0.3646] |
| relation related-to | 2465 | 0.4993 [0.4725, 0.5262] | 0.3209 [0.2965, 0.3463] | 0.3172 [0.2836, 0.3504] | 0.3161 [0.2878, 0.3457] |
| relation requires | 666 | 0.4955 [0.4469, 0.5444] | 0.3157 [0.2692, 0.3629] | 0.3234 [0.2610, 0.3837] | 0.3082 [0.2562, 0.3604] |
| relation standardized-by | 437 | 0.5024 [0.4361, 0.5669] | 0.3235 [0.2586, 0.3867] | 0.2442 [0.1569, 0.3306] | 0.2404 [0.1716, 0.3098] |
| relation supports | 874 | 0.5039 [0.4605, 0.5470] | 0.3504 [0.3082, 0.3931] | 0.2820 [0.2237, 0.3381] | 0.2663 [0.2207, 0.3131] |
| relation uses | 1280 | 0.5039 [0.4672, 0.5406] | 0.3600 [0.3253, 0.3964] | 0.2656 [0.2180, 0.3140] | 0.2797 [0.2405, 0.3197] |

### Levels of leak control (section 7.5)

Only L3 decides anything.

| Method | L0 | L1 | L2 | L3 |
|---|---|---|---|---|
| NL | 0.5013 [0.4881, 0.5144] | 0.4759 [0.4626, 0.4890] | 0.4759 [0.4626, 0.4890] | 0.5013 [0.4881, 0.5145] |
| SN | 0.8107 [0.7992, 0.8222] | 0.8107 [0.7992, 0.8222] | 0.8107 [0.7992, 0.8222] | 0.8107 [0.7992, 0.8222] |
| NM | 0.7946 [0.7844, 0.8054] | 0.7916 [0.7814, 0.8022] | 0.5000 [0.5000, 0.5000] | 0 for every item |
| KW | 0.8791 [0.8695, 0.8889] | 0.8791 [0.8695, 0.8889] | 0.7971 [0.7850, 0.8093] | 0.7999 [0.7878, 0.8120] |
| TS | 0.8246 [0.8127, 0.8368] | 0.8246 [0.8127, 0.8368] | 0.7903 [0.7776, 0.8031] | 0.7962 [0.7836, 0.8090] |

### Top of the list (section 10)

Share of linked pairs in the top K. Half the pool is linked, so 0.5 is chance and these are not discovery rates.

| Method | K = 100 | Gain over NL | K = 50 | K = 200 | K = 500 |
|---|---|---|---|---|---|
| NL | 0.4767 [0.3387, 0.6411] | – | 0.5000 | 0.5400 | 0.5020 |
| SN | 0.9900 [0.9396, 1.0000] | 0.5133 [0.3497, 0.6469] | 0.9880 | 0.9782 | 0.9484 |
| KW | 1.0000 [1.0000, 1.0000] | 0.5233 [0.3588, 0.6613] | 1.0000 | 0.9950 | 0.9760 |
| TS | 0.9400 [0.8145, 1.0000] | 0.4633 [0.2606, 0.6230] | 0.9000 | 0.9500 | 0.9600 |

### Whole tools held out (section 11)

Tools on at least 100 pages, most pages first. Under 500 matches a tool has no part in the mark.

| Tool | Pages | Matches | Gain SN | Gain KW | Gain TS |
|---|---|---|---|---|---|
| 1 | 3904 | 4111 | 0.2475 [0.2282, 0.2674] | 0.2913 [0.2629, 0.3198] | 0.2413 [0.2173, 0.2657] |
| 2 | 1696 | 7198 | 0.3024 [0.2862, 0.3184] | 0.2924 [0.2714, 0.3132] | 0.2990 [0.2806, 0.3170] |
| 3 | 1340 | 4792 | 0.2748 [0.2552, 0.2944] | 0.3022 [0.2766, 0.3274] | 0.3430 [0.3195, 0.3659] |
| 4 | 953 | 9429 | 0.3112 [0.2970, 0.3254] | 0.2958 [0.2776, 0.3147] | 0.2931 [0.2766, 0.3100] |
| 5 | 934 | 9539 | 0.3177 [0.3037, 0.3314] | 0.3005 [0.2820, 0.3188] | 0.2907 [0.2744, 0.3073] |
| 6 | 528 | 9757 | 0.3143 [0.3002, 0.3285] | 0.2958 [0.2778, 0.3137] | 0.2933 [0.2771, 0.3094] |
| 7 | 288 | 9831 | 0.3137 [0.2999, 0.3276] | 0.2980 [0.2801, 0.3163] | 0.2933 [0.2775, 0.3098] |

## Shuffles (section 8)

| Shuffle | Class | Kept exactly, besides whole records |
|---|---|---|
| S1 | One class | Each page's number of neighbours |
| S2 | Domain | Each page's number of neighbours in each domain |
| S3 | Tool | Each page's number of neighbours stamped by each tool |
| S4 | Domain and tool | Both jointly; descriptive |

Not kept: each page's count per relation.

Mixing, means over chains:

| Shuffle | Steps per edge | Original pairs | Pairs with one tool | Steps accepted |
|---|---|---|---|---|
| S1 | 10 | 0.0237 | 0.3032 | 0.9459 |
| S1 | 25 | 0.0237 | 0.3034 | 0.9457 |
| S1 | 50 | 0.0237 | 0.3031 | 0.9456 |
| S2 | 10 | 0.1130 | 0.3518 | 0.7703 |
| S2 | 25 | 0.1131 | 0.3518 | 0.7697 |
| S2 | 50 | 0.1131 | 0.3518 | 0.7695 |
| S3 | 10 | 0.0374 | 0.3769 | 0.9170 |
| S3 | 25 | 0.0374 | 0.3769 | 0.9166 |
| S3 | 50 | 0.0375 | 0.3769 | 0.9165 |
| S4 | 10 | 0.1760 | 0.3769 | 0.7188 |
| S4 | 25 | 0.1760 | 0.3769 | 0.7182 |
| S4 | 50 | 0.1759 | 0.3769 | 0.7180 |

| Shuffle | Steps compared | Statistic | Earlier mean | Later mean | Deviation | Agree |
|---|---|---|---|---|---|---|
| S1 | 25 and 50 | OriginalShare | 0.023692 | 0.023668 | 0.000452 | yes |
| S1 | 25 and 50 | Assortativity | -0.041163 | -0.041113 | 0.001973 | yes |
| S1 | 25 and 50 | Triangles | 59957.850000 | 59999.345000 | 701.195810 | yes |
| S2 | 25 and 50 | OriginalShare | 0.113143 | 0.113073 | 0.000775 | yes |
| S2 | 25 and 50 | Assortativity | -0.066560 | -0.066533 | 0.001362 | yes |
| S2 | 25 and 50 | Triangles | 127194.160000 | 127120.240000 | 818.371187 | yes |
| S3 | 25 and 50 | OriginalShare | 0.037434 | 0.037482 | 0.000526 | yes |
| S3 | 25 and 50 | Assortativity | -0.046570 | -0.046523 | 0.001510 | yes |
| S3 | 25 and 50 | Triangles | 63027.265000 | 63060.100000 | 585.511708 | yes |
| S4 | 25 and 50 | OriginalShare | 0.175998 | 0.175944 | 0.000859 | yes |
| S4 | 25 and 50 | Assortativity | -0.075284 | -0.075234 | 0.001190 | yes |
| S4 | 25 and 50 | Triangles | 125043.785000 | 125148.855000 | 672.488765 | yes |

Γ, all links: 10000 linked pairs (3583 eligible ones replaced by this run's, 0 dropped), 0 without an unlinked pair. Γ, eligible links: 10000 linked pairs, 0 without an unlinked pair.

Δ is A on Γ less its mean over 200 chains. Intervals at 98.33% for S1 to S3 and 95% for S4. NL is never labelled.

| Shuffle | Version | Method | A on Γ | Shuffled mean (deviation) | Range | Δ | Rank | Label |
|---|---|---|---|---|---|---|---|---|
| S1 | all links | SN | 0.8186 | 0.5003 (0.0036) | 0.4895 to 0.5103 | 0.3183 [0.3034, 0.3326] | 0.0050 | exceeds what the shuffle keeps |
| S1 | all links | NL | 0.5172 | 0.5100 (0.0037) | 0.4992 to 0.5196 | 0.0072 [-0.0125, 0.0262] | 0.0249 | – |
| S1 | eligible links | SN | 0.7583 | 0.5003 (0.0036) | 0.4895 to 0.5103 | 0.2580 [0.2366, 0.2790] | 0.0050 | exceeds what the shuffle keeps |
| S1 | eligible links | NL | 0.3808 | 0.5100 (0.0037) | 0.4992 to 0.5196 | -0.1292 [-0.1536, -0.1041] | 1.0000 | – |
| S2 | all links | SN | 0.8186 | 0.5612 (0.0034) | 0.5525 to 0.5684 | 0.2574 [0.2425, 0.2717] | 0.0050 | exceeds what the shuffle keeps |
| S2 | all links | NL | 0.5172 | 0.5253 (0.0038) | 0.5147 to 0.5348 | -0.0081 [-0.0278, 0.0109] | 0.9851 | – |
| S2 | eligible links | SN | 0.7583 | 0.5612 (0.0034) | 0.5525 to 0.5684 | 0.1971 [0.1757, 0.2181] | 0.0050 | exceeds what the shuffle keeps |
| S2 | eligible links | NL | 0.3808 | 0.5253 (0.0038) | 0.5147 to 0.5348 | -0.1444 [-0.1688, -0.1194] | 1.0000 | – |
| S3 | all links | SN | 0.8186 | 0.5062 (0.0036) | 0.4972 to 0.5181 | 0.3124 [0.2975, 0.3267] | 0.0050 | exceeds what the shuffle keeps |
| S3 | all links | NL | 0.5172 | 0.5112 (0.0035) | 0.5020 to 0.5209 | 0.0060 [-0.0137, 0.0250] | 0.0547 | – |
| S3 | eligible links | SN | 0.7583 | 0.5062 (0.0036) | 0.4972 to 0.5181 | 0.2521 [0.2307, 0.2731] | 0.0050 | exceeds what the shuffle keeps |
| S3 | eligible links | NL | 0.3808 | 0.5112 (0.0035) | 0.5020 to 0.5209 | -0.1303 [-0.1547, -0.1052] | 1.0000 | – |
| S4 | all links | SN | 0.8186 | 0.5698 (0.0037) | 0.5575 to 0.5801 | 0.2488 [0.2365, 0.2607] | 0.0050 | – |
| S4 | all links | NL | 0.5172 | 0.5243 (0.0039) | 0.5137 to 0.5365 | -0.0071 [-0.0232, 0.0083] | 0.9701 | – |
| S4 | eligible links | SN | 0.7583 | 0.5698 (0.0037) | 0.5575 to 0.5801 | 0.1885 [0.1715, 0.2055] | 0.0050 | – |
| S4 | eligible links | NL | 0.3808 | 0.5243 (0.0039) | 0.5137 to 0.5365 | -0.1435 [-0.1641, -0.1230] | 1.0000 | – |

The mark "a trace of how the corpus was made" is decided by all links under S3: not marked. Version *eligible links*: not used for the mark: biased downwards by the derivability rule (see Deviation D2).

### Unbalanced links (section 8.4)

10000 linked pairs against 10000 unlinked pairs drawn from all page pairs, 95%: A of NL 0.8710 [0.8600, 0.8813], A of SN 0.9518 [0.9456, 0.9576], difference 0.0808 [0.0722, 0.0898].

## Leak checks (section 7)

| Check | Result | Passed |
|---|---|---|
| 7.1 exact balance | 0 mismatches in 10000 matched pairs | yes |
| 7.2 gap classifier | AUC 0.4960 [0.4822, 0.5097], 95%; the upper end must be below 0.55 | yes |
| 7.3 remaining names | hits: wikilink 0, with_case 0, without_case 0; items that NM still finds: 0 | yes |

Lower-case and mixed-case forms of names matched with case: 331 (counted, no failure). Pages whose title has a plural that section 3 does not count as the name: 258.

Plants by item (7.4), over all seeds:

| Plant | Items asked for | Planted | Caught | Must be caught |
|---|---|---|---|---|
| balance: one more unit | 1 | 20 | 20 | every one |
| balance: one more unit | 10 | 200 | 200 | every one |
| balance: one more unit | 100 | 2000 | 2000 | every one |
| name: title | 1 | 20 | 20 | every one |
| name: title | 10 | 200 | 200 | every one |
| name: title | 100 | 2000 | 2000 | every one |
| name: alias | 1 | 20 | 20 | every one |
| name: alias | 10 | 200 | 200 | every one |
| name: alias | 100 | 2000 | 2000 | every one |
| name: slug | 1 | 20 | 20 | every one |
| name: slug | 10 | 200 | 200 | every one |
| name: slug | 100 | 2000 | 2000 | every one |
| name: wikilink with another label | 1 | 20 | 20 | every one |
| name: wikilink with another label | 10 | 200 | 200 | every one |
| name: wikilink with another label | 100 | 2000 | 2000 | every one |
| name: abbreviation | 1 | 20 | 20 | every one |
| name: abbreviation | 10 | 200 | 200 | every one |
| name: abbreviation | 100 | 2000 | 2000 | every one |
| name: hyphenated | 1 | 20 | 20 | every one |
| name: hyphenated | 10 | 200 | 200 | every one |
| name: hyphenated | 100 | 2000 | 2000 | every one |
| name: plural | 1 | 20 | 20 | every one |
| name: plural | 10 | 200 | 200 | every one |
| name: plural | 100 | 2000 | 2000 | every one |
| name: UK/US spelling | 1 | 20 | 20 | every one |
| name: UK/US spelling | 10 | 200 | 200 | every one |
| name: UK/US spelling | 100 | 2000 | 2000 | every one |
| name: broken across a line | 1 | 20 | 20 | every one |
| name: broken across a line | 10 | 200 | 200 | every one |
| name: broken across a line | 100 | 2000 | 2000 | every one |
| blind: one-letter misspelling | 100 | 2000 | 38 | reported: a known blind spot |
| blind: paraphrase | 100 | 2000 | 14 | reported: a known blind spot |

Plants in the gaps (7.4):

| Plant | Strength | Planted | AUC over seeds | Upper end over seeds | Caught | Must be caught |
|---|---|---|---|---|---|---|
| place | 5% | 500 (5.0%) | 0.5192 to 0.5252 | 0.5327 to 0.5389 | 0 of 20 | reported |
| place | 10% | 1000 (10.0%) | 0.5481 to 0.5561 | 0.5614 to 0.5700 | 20 of 20 | reported |
| place | 20% | 2000 (20.0%) | 0.6138 to 0.6218 | 0.6269 to 0.6351 | 20 of 20 | in 19 of 20 seeds |
| place | 40% | 4000 (40.0%) | 0.7623 to 0.7666 | 0.7738 to 0.7781 | 20 of 20 | in 19 of 20 seeds |
| words | 5% | 500 (5.0%) | 0.5051 to 0.5090 | 0.5188 to 0.5226 | 0 of 20 | reported |
| words | 10% | 1000 (10.0%) | 0.5274 to 0.5314 | 0.5408 to 0.5450 | 0 of 20 | reported |
| words | 20% | 2000 (20.0%) | 0.5827 to 0.5879 | 0.5961 to 0.6014 | 20 of 20 | in 19 of 20 seeds |
| words | 40% | 4000 (40.0%) | 0.7278 to 0.7348 | 0.7399 to 0.7466 | 20 of 20 | in 19 of 20 seeds |
| number | 5% | 500 (5.0%) | 0.5011 to 0.5030 | 0.5146 to 0.5167 | 0 of 20 | reported: 7.1 decides |
| number | 10% | 1000 (10.0%) | 0.5112 to 0.5145 | 0.5246 to 0.5279 | 0 of 20 | reported: 7.1 decides |
| number | 20% | 2000 (20.0%) | 0.5444 to 0.5479 | 0.5574 to 0.5613 | 20 of 20 | reported: 7.1 decides |
| number | 40% | 4000 (40.0%) | 0.6270 to 0.6322 | 0.6400 to 0.6450 | 20 of 20 | reported: 7.1 decides |

## Balance of linked and unlinked pairs

Means per item over its two ends.

| Figure | Linked | Unlinked | Standardised difference |
|---|---|---|---|
| log(1 + degree) | 3.2804 | 3.2771 | 0.0035 |
| neighbours removed | 1.0000 | 1.0000 | – |
| frontmatter keys removed | 0.7928 | 0.7928 | 0.0000 |
| blocks removed | 0.6945 | 0.6945 | 0.0000 |
| units removed | 1.0575 | 1.0575 | 0.0000 |
| tokens removed | 31.5151 | 31.6247 | -0.0018 |
| units in the body | 56.1031 | 56.1238 | -0.0006 |
| units naming the other page, before hiding | 0.6945 | 0.0060 | 0.8453 |
| share that loses text | 0.5994 | 0.5994 | 0.0000 |
| share within one domain | 0.5674 | 0.5674 | 0.0000 |
| share with one tool | 0.4334 | 0.4334 | 0.0000 |
| share derivable by the wide rule | 0.3240 | 0.2828 | 0.0897 |

## Sample (sections 4 and 5)

| Figure | Count |
|---|---|
| Pages | 9900 |
| Linked pairs | 101046 |
| Eligible linked pairs | 32201 |
| Matched | 10000 |
| Tried and unmatched | 623 |
| Reserved, never tried | 21578 |
| Items on the page with most | 80 |
| Matched linked pairs derivable by the wide rule | 3240 |
| Unlinked pairs derivable by the wide rule | 2828 |
| Domain roots that are no public page | 0 |

| Linked pairs excluded, by first reason | Count |
|---|---|
| derivable | 54910 |
| domain_root | 2277 |
| equivalent | 7937 |
| nested_name | 2391 |
| over_half | 1330 |

| Rejected draws, by reason | Count |
|---|---|
| already_used | 1993 |
| derivable | 19468 |
| excluded_nested_name | 63 |
| no_partner | 46654 |
| not_unlinked | 68694 |
| same_page | 2352 |
| same_pair | 480974 |
| too_many_blocks | 6513 |
| units_differ | 403 |

Most draws a matched pair took: 57.

A pair counts once under each of its relations.

| Relation | All linked | Eligible | Matched | Unmatched |
|---|---|---|---|---|
| affects | 8 | held back | 0 | 0 |
| applies-to | 57 | 18 | <5 | <5 |
| bridges-to | 7917 | 2032 | 567 | 86 |
| constrains | <5 | <5 | <5 | 0 |
| contrasts-with | 4686 | 1946 | 621 | 36 |
| controls | <5 | 0 | 0 | 0 |
| defines | 7 | 0 | 0 | 0 |
| depends-on | 6861 | 1362 | 422 | 37 |
| describes | 12 | <5 | <5 | 0 |
| detected-by | 5 | held back | 0 | 0 |
| disjoint-with | <5 | <5 | 0 | 0 |
| enables | 16512 | 6153 | 1892 | 125 |
| enforced-by | <5 | 0 | 0 | 0 |
| evaluates | <5 | <5 | <5 | 0 |
| exploits | <5 | 0 | 0 | 0 |
| feeds-into | <5 | 0 | 0 | 0 |
| governs | 11 | <5 | 0 | 0 |
| has-part | 12168 | 3381 | 1009 | 133 |
| implemented-in-layer | 1612 | 510 | 142 | 16 |
| implements | 4649 | 1648 | 475 | 49 |
| improves | 9 | <5 | <5 | 0 |
| influences | <5 | 0 | 0 | 0 |
| informs | 27 | <5 | <5 | 0 |
| is-a | 13759 | 4724 | 1437 | 138 |
| manages | <5 | 0 | 0 | 0 |
| measured-by | 18 | <5 | <5 | 0 |
| mitigated-by | 14 | 9 | <5 | <5 |
| precedes | <5 | <5 | 0 | 0 |
| produces | 18 | 5 | held back | <5 |
| provides | <5 | 0 | 0 | 0 |
| reduces | 87 | 41 | 20 | 0 |
| regulated-by | 17 | 8 | 0 | <5 |
| related-to | 22387 | 8031 | 2465 | 155 |
| requires | 12046 | 2170 | 666 | 66 |
| same-as | 12 | 0 | 0 | 0 |
| settled-on | <5 | 0 | 0 | 0 |
| standardized-by | 3170 | 1598 | 437 | 75 |
| supports | 8628 | 2792 | 874 | 62 |
| underpins | <5 | <5 | 0 | 0 |
| uses | 13728 | 3978 | 1280 | 70 |
| verifies | <5 | 0 | 0 | 0 |

| Ends of unmatched pairs, by domain (1 has the most pages) | Count |
|---|---|
| 1 | 196 |
| 2 | 189 |
| 3 | 97 |
| 4 | 103 |
| 5 | 82 |
| 6 | 102 |
| 7 | <5 |
| 8 | 94 |
| 9 | 70 |
| 10 | <5 |
| 11 | 37 |
| 12 | 80 |
| 13 | 40 |
| 14 | 62 |
| 15 | 36 |
| 16 | 11 |
| 17 | <5 |
| 18 | 13 |
| 19 | 25 |
| 20 | <5 |

| Ends of unmatched pairs, by removal blocks | Count |
|---|---|
| 0 | 420 |
| 1 | 254 |
| 2 | 181 |
| 3 | 110 |
| 4 | 60 |
| 5 | 59 |
| 6 | 29 |
| 7 | 24 |
| 8 or more | 109 |

| Ends of unmatched pairs, by floor(log2 degree) | Count |
|---|---|
| 0 | <5 |
| 1 | held back |
| 2 | 84 |
| 3 | 154 |
| 4 | 244 |
| 5 | 328 |
| 6 | 189 |
| 7 | 138 |
| 8 | 66 |
| 9 | <5 |

## Limits (section 17)

- "Recovers" means finding links of the kind already recorded, not true links nobody recorded.
- About two thirds of linked pairs are left out, most as derivable; both mixes of relations are printed.
- Pages may be told apart by subject, which is what KW and TS measure and is no leak.
- Neither the gap classifier nor the name search can detect leftover wording that describes the other page without naming it. Removing the following unit
  makes it rarer, and the mark of section 2 limits what may be claimed.
- Hiding takes from KW the units richest in the other page's title words. A **fails** for KW means no recovery from the
  remaining text, not that keyword search is useless. `g_KW` on the pairs that lost no text is reported beside it.
- TS and KW read links indirectly. Bodies repeat 45.5% of typed links, and some have sections that list related pages, so
  text similarity is partly shared neighbours.
- The gap classifier gives only a lower bound on what gaps reveal.

## Private files

| File | SHA-256 |
|---|---|
| `chains.jsonl` | `388797175c6545087c6cb70d77b95454514cbd8db1a4ae914faeaf51f5622b68` |
| `excluded.jsonl` | `263529e77f69701ec6b30961e1421379391a5189c06f67d8a9c5b4c6a8712644` |
| `items.jsonl` | `62987fa5e32d485b363d3bf6a21cb35938bf3f77e40b7227b55d14d5ccb1fc27` |
| `manifest.txt` | `82317e0641a78dedbe058e7b3f898c73a1e850bc7932de7d02a026497f5d0992` |
| `reserved.jsonl` | `640a2d69fb30b2dbb9f9ae445026bc436492ed01cf020d2673a2abfbf96e23e2` |
| `scores.csv` | `d8dbcbb0545fb92581be8caa114b9706a2c88a3117ece55f1f6cbcd4b20c3f9b` |
| `unmatched.jsonl` | `b5116c2fdb4ca3759263084cc8e8f363430fa0697befc3078ba63cac365d0c80` |
