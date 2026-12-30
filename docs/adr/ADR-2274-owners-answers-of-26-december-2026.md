---
id: ADR-2274
title: Signatures by default, ports kept by the proxy, and no controls that cannot delete
date: 2026-12-26
decision_status: accepted
implementation_status: complete
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 11defe3cc85fd2a1471085c137733c4b4c083927
verified_paths: [tests/signed_pod_proxy.rs, nginx.dev.conf, nginx.production.conf, scripts/production-startup.sh, scripts/tests/test-production-startup-stop.sh, src/services/proposal_spine.rs, src/services/decision_service.rs, tests/startup_refusals.rs, client/src/features/solid/components/PodSettings.tsx, client/src/features/solid/components/PodBrowser.tsx]
owner: jjohare
review_trigger: a client that records decisions without a signature, a server that can delete a whole pod, or a GPU runner for hosted checks
repo: visionclaw
domain: SECURITY-profiles
evidence_class: source+test
acceptance_boundary: isolated signed pod traffic, HP development proxy reload, panel and settings tests, production syntax and shutdown stand-ins only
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

## After the review, 2026-12-26 at `c72761509`

The review of this record's branch found that decision 2 was not yet true of `/ws/mcp-relay` in the development file: it passed the host without its port, and the test looked only at routes that already set the header. The route passes it now and the test reads every route that leads to the server. A second test ties the decision service to the setting of decision 1. Both fail on a planted fault. The other decisions rest on files this change did not touch, and hold.

## Verification on 28 December 2026

The HP development proxy now keeps the public URI on rewritten requests. With a synthetic identity in an isolated container, signed initialisation returned 200 on all three paths and unsigned initialisation returned 401. Only the owner received the publication. Both configurations passed nginx -t. Production shutdown was tested with stand-ins only.

## Last check

**Read on 2026-12-28; not checked clause by clause.** Only what had changed in the cited files was read. What a line says of a commit holds for that commit.

- **`7e3f4b48e`, the relay route withdrawn, pod views and two start-up tests.** Both nginx files now answer `/ws/mcp-relay` with 410 and no longer pass it to the server (ADR-2238), so the section of 26 December on that route describes a route that is gone; decision 2 is about routes that reach the server. `PodBrowser.tsx` and `PodSettings.tsx` repair paths and an error message and add no deletion (decision 3). `tests/startup_refusals.rs` gains tests of the security profile and keeps the ones for decision 1. The clauses that rest on these files hold.
- **`39ae4268d`, after the final review of co-analysis (read on 2026-12-29).** `nginx.dev.conf`: the request log leaves out the candidate routes (ADR-2281, point 9). No route, host header or status changed, so decision 2 holds, as do the others.
- **`11defe3cc`, a file browser's routes removed (read on 2026-12-30).** `nginx.dev.conf` no longer has `/browser/`, the redirect from `/browser` or the test answer `/browser-test`; nothing in the repository used them. Every other route is unchanged. The clauses hold.
