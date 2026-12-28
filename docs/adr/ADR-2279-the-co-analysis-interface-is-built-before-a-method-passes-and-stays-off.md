---
id: ADR-2279
title: The co-analysis interface is built and tested before a method passes, and stays off
date: 2026-12-28
decision_status: proposed
implementation_status: none
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit:
verified_paths: []
amends: [ADR-2275]
relates: [ADR-2116, ADR-2234, ADR-2276, ADR-2277, ADR-2280, ADR-2281, ADR-2282]
owner: jjohare
review_trigger: "A discovery method passes ADR-2276, or the last planned one fails, or someone asks to switch the interface on for users."
repo: visionclaw
domain: BASELINE-architecture
evidence_class:
acceptance_boundary:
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
   is off the candidate routes do not exist (404), the store file is not created, and neither client shows anything.
4. **Off in production whatever the flag says.** `production_determination()` (`src/config/security_profile.rs`)
   decides. If it says production, the server starts with the feature off and logs that the flag was ignored.
   Only a later accepted record, naming the method that passed, may change this.
5. **An environment flag, not a stored setting.** A stored switch (as in ADR-2192) could be changed over HTTP. This one
   decides whether an unproven feature exists at all, so it belongs to whoever runs the server. Clients learn the
   state from the list route, so there is no second copy of it.
6. **Labelled.** While on, the panel and the headset page say "Experiment. No method has passed its test yet."
7. **Test data.** Automated tests and demonstrations use a synthetic corpus. A bundle says whether it is synthetic, and
   both clients show that.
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
Nothing is built. The owner's goal is quoted from the task of 28 December 2026. `production_determination()` was read on
branch `closing/candidate`. The checks to come are rows T1 to T3 of the test matrix in the plan.
