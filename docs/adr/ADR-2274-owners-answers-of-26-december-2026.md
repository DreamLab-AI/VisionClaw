---
id: ADR-2274
title: Signatures by default, ports kept by the proxy, and no controls that cannot delete
date: 2026-12-26
decision_status: accepted
implementation_status: complete
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 9ec74c381296b904e025b776f948628e1e893a1e
verified_paths: [nginx.dev.conf, nginx.production.conf, scripts/production-startup.sh, scripts/tests/test-production-startup-stop.sh, src/services/proposal_spine.rs, src/services/decision_service.rs, tests/startup_refusals.rs, client/src/features/solid/components/PodSettings.tsx, client/src/features/solid/components/PodBrowser.tsx]
owner: jjohare
review_trigger: a client that records decisions without a signature, a server that can delete a whole pod, or a GPU runner for hosted checks
repo: visionclaw
domain: SECURITY-profiles
evidence_class: source+test
acceptance_boundary: tests of the setting, the proxy files' text, the start script with stand-ins, and the pod panels; no nginx, no container and no production server was run
---

# ADR-2274 — Signatures by default, ports kept by the proxy, and no controls that cannot delete

## Context

Five governing documents listed questions for the owner on 2026-12-26, most with a recommendation.
The owner answered the same day: the recommendations are to be carried out. Questions without a
recommendation stay open, and direct ontology queries stay on hold.

## Decision

1. **A decision must be signed unless the setting says no.** `ONTOLOGY_REQUIRE_SIGNED_ENVELOPE`
   missing, empty or misspelt means that signatures are required; only `0`, `false`, `no` or
   `off` makes them optional. A signature that is there is always checked.
2. **The proxy never drops the port.** Every route of both nginx files passes the host as it was
   dialled, the pod routes included, because a request is signed for the address with its port.
3. **No control offers a deletion that cannot happen.** "Delete pod" and the pod browser's "Delete"
   are gone. ADR-2238 says where to find them.
4. **A stop of the production container reaches the server**, which saves the layout before it ends
   (ADR-2252). A server that ends early does not end nginx, as before.
5. **`FORCE_FULL_SYNC` is 0 in `env.example`.** 1 is for a single start.
6. **Left as they are:** `GET /api/ontology/class-count` counts all classes for everybody, and saved
   views stay in the folder that names the member twice. Nobody's files move.
7. **The tests of the server and the GPU crate are to be required for a merge** once a runner with a
   GPU exists. There is none, so nothing enforces this yet (VC-MERGE-GATE-SERVER-TESTS).

## Consequences

- `POST /api/decisions/record` is the one route that reads the setting, and it is off by default
  (`VISIONCLAW_ALLOW_UNSIGNED_DECISION_WRITES`). An installation that switched it on refuses unsigned
  decisions from its next start until its callers sign or the setting says no.
- An `.env` line that cannot be read now leaves signatures required, not optional.
- A new route to the server that does not pass the dialled host fails a test, unless it is a health
  check or the certificate challenge, which nobody signs.

## Verification

Read and tested on the branch of this record: `proposal_spine` and `decision_service` unit tests,
`tests/startup_refusals.rs` (what the real program says for eight settings), `nginx_never_drops_the_dialled_port`,
the pod panel tests, and `scripts/tests/test-production-startup-stop.sh`, of whose eight checks five
fail on the script as it was. The stop test needs no Docker and is run by hand: no workflow calls it.
