---
id: ADR-2279
title: The co-analysis interface is built and tested before a method passes, and stays off
date: 2026-12-28
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 9074067124402d460f8476c895272f9f729a87e4
verified_paths: [src/config/co_analysis.rs, src/api_routes.rs]
amends: [ADR-2275]
relates: [ADR-2116, ADR-2234, ADR-2276, ADR-2277, ADR-2280, ADR-2281, ADR-2282]
owner: jjohare
review_trigger: "A discovery method passes ADR-2276, or the last planned one fails, or someone asks to switch the interface on for users."
repo: visionclaw
domain: BASELINE-architecture
evidence_class: source
acceptance_boundary: "At verified_commit the changed code was read, and tests/co_analysis_flag.rs and the acceptance run (ADR-2275, \"Owner's trial on the real corpus\") were run, over made-up data. The acceptance run starts a test server with APP_ENV=production; no real production server was started."
---

# ADR-2279 — The co-analysis interface is built and tested before a method passes, and stays off

## Context
ADR-2275 says: "No product interface is built before a method passes ADR-2276; a provisional pass is not enough. If
none does, this record is rejected." It also leaves the store, the identifier and the interface to records "not drafted
before that gate".

On 28 December 2026 the owner set a goal: finish co-analysis, wire it in, test it across the clients, and write up any
useful experiments. The first scored run (`coanalysis-1`) covers simple methods only, so nothing can pass in it. Under
the old wording there would be nothing to wire in or test.

## Decision
1. **Owner decision of 28 December 2026.** The gate of ADR-2275 is lifted for **building and testing** the interface,
   and for drafting the records that needs (ADR-2280 to ADR-2282). It stays for **using** it.
2. **What is not lifted:**
   - A candidate never enters the graph, and no reasoner, search or agent answer reads it as a fact.
   - Nothing in the product, its documents or its release notes says that the feature improves discovery (ADR-2277).
   - Only signed-in people with a stored role of `Editor` or above give verdicts, and each is blind at first.
   - Public pages only.
   - Nothing in production, and no write to a live graph. `vault propose` and a signed decision stay the only way in.
3. **Off by default.** The server reads one flag, `CO_ANALYSIS_EXPERIMENT`. Only `1` or `true` switches it on. While it
   is off the candidate routes do not exist (404), the store file is not created, and neither client shows anything. A
   store left from when it was on is still opened, only so that each sync goes on erasing from it (ADR-2280).
4. **Off in production whatever the flag says.** `production_determination()` (`src/config/security_profile.rs`)
   decides. If it says production, the server starts with the feature off and logs that the flag was ignored.
   Only a later accepted record, naming the method that passed, may change this.
5. **An environment flag, not a stored setting.** A stored switch (as in ADR-2192) could be changed over HTTP. This one
   decides whether an unproven feature exists at all, so it belongs to whoever runs the server. Clients learn the
   state from the list route, so there is no second copy of it.
6. **Labelled.** While on, the panel and the headset page say "Experiment. No method has passed its test yet."
7. **Test data.** Automated tests and demonstrations use a synthetic corpus. A bundle says whether it is synthetic, and
   both clients show that. The server loads synthetic bundles only and answers any other with 422
   (`bundle-not-synthetic`). That is the plan's default until the owner says whether questions from the real public pages
   may be shown on a development server (`crates/coanalysis/WIRING-PLAN.md`, question 3).
   **Since 1 January 2027** the owner may switch on a trial over their own pages with a second flag, `CO_ANALYSIS_OWNER_TRIAL`,
   read and ignored in production like the first (ADR-2275, "Owner's trial on the real corpus"). Without it this point holds as written.
8. **Built, tested and in use are reported apart.** Finished code moves `implementation_status` only.
   `activation_status` stays `inactive`.
9. **If no method passes**, ADR-2275 is rejected as it says, and the interface is deleted: routes, store, both clients'
   parts and the flag. The writeup and the offline crate may stay.

## Consequences
- The wiring can be tested end to end, and its faults found, before it matters.
- Work may be thrown away. To keep that cheap, the feature lives in its own files and touches shared ones in few lines.
- An interface that exists invites use. Points 3, 4 and 6 are there for that; a test holds each.
- Verdicts given through the interface are never the blind review of ADR-2276, which is done alone on a plain sheet.
- Changing the flag needs a restart.
- ADR-2275, ADR-2276 and `BASELINE-architecture.md` need the wording in `crates/coanalysis/WIRING-PLAN.md`.

## Verification
The owner's goal is quoted from the task of 28 December 2026. Read at `2cd120590` on 29 December 2026: the switch
(`src/config/co_analysis.rs`), the mount (`src/api_routes.rs`, `mount`) and the store (`src/app_state.rs`,
`candidate_store`). Their tests are `tests/co_analysis_flag.rs` and `tests/candidate_routes.rs`
(`with_the_experiment_off_every_path_is_an_unknown_route`); `scripts/co-analysis-acceptance.sh` checks a real server with
the flag off, on, and set in production. They were read for this note, not run. The label of point 6 stays true after run
`coanalysis-1` (ADR-2276): no method has passed.

Read again at `b8a8bb866` on 29 December 2026, the merge of main `a62c5a5bd`: in `src/api_routes.rs` main changed one comment, on the
broker inbox. The mount and the flag are as they were.

**Owner decision of 31 December 2026.** This record stays proposed until people have reviewed candidates. The only review of
candidates so far is a screen by language models: "Directional screen by language models. No person judged anything."

Read again at `907406712` on 1 January 2027: `src/config/co_analysis.rs` reads the second flag of point 7 beside the first, at the same moment and by
the same rules. Neither does anything in production, and each that is set there is logged once. `tests/co_analysis_flag.rs` was run. What the
first flag does alone did not change.
