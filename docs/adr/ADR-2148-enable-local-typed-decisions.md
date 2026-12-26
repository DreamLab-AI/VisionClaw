---
id: ADR-2148
title: Enable local typed decisions and expose reviewed edge suggestions
date: 2026-10-29
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 2092e3cfe26512411b16bf116094eae1c5d70052
verified_paths: [docker-compose.unified.yml, crates/visionclaw-jev/src/edge.rs, src/handlers/jev_handler.rs, crates/visionclaw-jev/src/wire.rs]
owner: operator
review_trigger: "labelled confidence calibration setting the automatic thresholds (VISIONCLAW_JEV_AUTO_MIN_CONFIDENCE); the System One route moving off the shared agentbox proxy; any graph write or proposal approval driven by /api/jev/edge"
repo: visionclaw
---

# ADR-2148 — Enable local typed decisions and expose reviewed edge suggestions

> **Current state, 2026-12-21.** **Do not point typed decisions at `agentbox:8094`.** Agentbox was retired on 19 December 2026. The successor is `systemone:8097` (the operator's deployment repository, `services/system-one`), which sends requests to a cloud vendor (TypeSafe) by default, with local Laya as the fallback. Whether VisionClaw switches to it, and whether it may use the cloud backend, waits for the owner; `env.example` and the Compose defaults still name the old address and were not changed. `live` in the header rests on calls through the retired address. This is a recommendation, applied under the owner's general instruction; the owner may reverse it.

## Context

The twelve adapters existed but the deployment supplied no flags or endpoint.
The edge meaning adapter's only host caller was an unused legacy enrichment
service, which also writes classes. Enabling that writer would widen this
rollout beyond advisory model integration.

## Decision

Both Compose application profiles enable the master switch and select the local
System One façade. The separate Codescape service opts its existing classifier
in against the same endpoint. Environment values stay overridable; no vendor key
or cloud override is introduced. Supervisord inherits the application environment.

The authenticated `POST /api/jev/edge` accepts bounded labels, classes and source
evidence, then returns a fixed-vocabulary suggestion with `authority: none`.
It uses the suggestion threshold and domain/range checks. Existing automatic
edge gap-fill retains its separate automatic threshold. Neither this route nor
the configuration creates graph writes or approves proposals. Automatic
thresholds remain unset pending labelled calibration.

## Consequences

Recreating the host services is required. Flags now reach real service processes;
model failures still fall open. The API can return human-reviewable edge advice
without enabling automatic enrichment. Confidence and accuracy must still be
measured; local health and wire conformance do not establish useful decisions.

## Verification

`cargo test -p visionclaw-jev --locked` covers all adapters plus deployment
resolution, request bounds, vocabulary/domain-range gates and independent review
versus automatic thresholds. `bash scripts/tests/test-dev-inputs.sh` checks the
host rebuild wiring. Handler tests were added for authentication and advisory responses but could
not execute here: no-default-features hits an existing physics test's GPU import;
with `gpu`, three generated `src/utils/ptx/*.ptx` inputs are absent. The server
`cargo check --lib --no-default-features --locked` passed, as did type generation.
The full ADR check still reports 26 pre-existing stale records; the index was
rendered from a temporary gitless copy without claiming that gate passed.
Runtime synthetic Choice/Score/Noul passed through the real Rust HTTP adapter
(`cargo test -p visionclaw-jev --test live_systemone -- --ignored`) in 0.16 seconds
on 2026-10-29. The reader accepts the façade’s untagged answers, while rejecting
explicit wrong types. Deployment has not been recreated.

## Amendment (2026-10-30): the shared proxy replaces the local façade as the default route

Operator decision: every System One consumer takes the TypeSafe Jev backend by default;
local routing stays an explicit opt-in for private data. Compose now merges one
`x-system-one-environment` block (the estate-wide common settings:
`AGENTBOX_SYSTEM_ONE_PROXY=1`, endpoint `http://agentbox:8094/v1/systemone`, model
`jev-latest`, `AGENTBOX_SYSTEM_ONE_BACKEND_LOCAL=0`) into the VisionClaw, loom and
codescape services, and drops their `systemone:8097` / `laya-typed-decisions` /
`*_LOCAL=1` defaults. `VISIONCLAW_JEV_ALLOW_CLOUD`, `LOOM_JEV_ALLOW_CLOUD` and
`CODESCAPE_JEV_ALLOW_CLOUD` default to 1. The proxy is agentbox's (agentbox ADR-2139
amendment of the same date): it listens on the private docker network, never a
published port, holds the vendor key and rewrites `model` to the selected backend, so
one agentbox switch moves every consumer. Thresholds are unchanged; the outcome-changing
ones remain unset. Activation still needs the agentbox rebuild (the network listener)
and then a host `scripts/launch.sh` recreate.

Re-verified at 9373a61fb: the compose hunk is this amendment (common block merged into three services, laya defaults removed), checked with yq explode. Other governed paths unchanged.

## Close-out 2026-10-30

`staged → live`. Both activation conditions named in the 2026-10-30 amendment have happened: the agentbox rebuild
(the network listener) and the host recreate. `verified_commit` moves to `772039bd172027af034d64befacca1ebcf0bbc04`; the governed paths are unchanged.

Runtime provenance: `visionclaw_container` runs `/app/target/dev-runtime/visionclaw-server` (build stamp `features=gpu,ontology,dev-auth`, i.e. the dev profile with the dev-auth bypass compiled in); its wrapper log (`/app/logs/rust.log`) reads `[RUST-WRAPPER][2026-10-30 19:01:06] Building from published inputs: source_sha=772039bd172027af034d64befacca1ebcf0bbc04 source_dirty=0`, so the responses below come from this commit.

**The flags reach the process.** The container's environment holds the amendment's common block:
`AGENTBOX_SYSTEM_ONE_PROXY=1`, `AGENTBOX_SYSTEM_ONE_ENDPOINT=http://agentbox:8094/v1/systemone`,
`AGENTBOX_SYSTEM_ONE_MODEL=jev-latest`, `AGENTBOX_SYSTEM_ONE_BACKEND_LOCAL=0`, `VISIONCLAW_JEV=1`,
`VISIONCLAW_JEV_ALLOW_CLOUD=1`. `VISIONCLAW_JEV_AUTO_MIN_CONFIDENCE` is empty, so the automatic threshold stays unset
as decided.

**The proxy listens.** From inside the container, `GET http://agentbox:8094/v1/models` lists `jev-latest`
(`owned_by: typesafe`). `GET …/v1/systemone/health` is 404, so that path is not a health route.

**The route answers.** `POST /api/jev/edge` with `source_label`, `target_label`, `source_class`, `target_class` and
`evidence` returned `{"used":false,"reason":"low-confidence"}`, HTTP 200, in 0.24 s. `low-confidence` is produced only
after `client.ask(...)` has returned a model answer, either an `unsupported` choice or a domain/range rejection
(`crates/visionclaw-jev/src/edge.rs:191-204`). Transport and timeout failures carry their own tags
(`crates/visionclaw-jev/src/lib.rs:89-97`). The model was therefore reached and its advice withheld, which is the
advisory behaviour this record decides. Usefulness still awaits calibration (`review_trigger`).

## Re-verification — 2026-11-05 (`81e711267`)

Governed-path change since the last stamp: `src/handlers/jev_handler.rs` (`6b811f7a1`): `debug_assert!(MAX_PALETTE_CANDIDATES > 0)` becomes a `const { assert!(..) }` compile-time check; behaviour is identical. `docker-compose.unified.yml` and the `visionclaw-jev` wire and edge sources are unchanged. **Decision unaffected.**

Re-run: `git diff 772039bd1..81e711267 -- docker-compose.unified.yml crates/visionclaw-jev/src/edge.rs src/handlers/jev_handler.rs crates/visionclaw-jev/src/wire.rs`. Read from the diff and the repair record; the repair's own test results are in that record and were not repeated here.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path change since `81e711267`: `bd170e81a` only (`cargo fmt --all`) in `crates/visionclaw-jev/src/edge.rs`, `crates/visionclaw-jev/src/wire.rs` and `src/handlers/jev_handler.rs`. I re-ran `rustfmt --edition 2021` on each Rust file as of `bd170e81a^` and got byte-for-byte what `bd170e81a` committed, so no Rust token changed. The `low-confidence` path cited at `edge.rs:191-204` is now `:207-222`: `client.ask(Item::EdgeMeaning, …)` is at `:207-209`, and `Fallback::LowConfidence` is returned on an `unsupported` choice or a domain/range rejection at `:218-222`. **Decision unaffected.** Re-run: `git diff 81e711267..7bd25427e -- <verified_paths>`. Checked by reading that diff and re-running rustfmt; no test was re-run for this stamp.

**Owner ruling (2026-11-16).** `VISIONCLAW_JEV_ALLOW_CLOUD`, `LOOM_JEV_ALLOW_CLOUD` and `CODESCAPE_JEV_ALLOW_CLOUD` now default to 0 in `docker-compose.unified.yml`, `env.example` and `env.development.template`, reversing the default of 1 recorded above. With the default, an item marked local-only resolves no endpoint unless the backend is declared local (`AGENTBOX_SYSTEM_ONE_BACKEND_LOCAL=1` or `VISIONCLAW_JEV_LOCAL=1`) and takes its non-judge fallback (`crates/visionclaw-jev/src/config.rs`, `resolve`); items that are not local-only are unaffected. Setting a variable to 1 restores the earlier behaviour. The change takes effect at the next rebuild of the dev stack.


## Scoped source review — 2026-11-16 (local ontology feed)

Reviewed the governed-path delta through `a45077526e9bad84163ccd0883c2fd1ff8a9378a`. `docker-compose.unified.yml` gains one environment default on the dev service, `ONTOLOGY_PULL_URL: "${ONTOLOGY_PULL_URL:-file:///vault/.ontology-release/current}"` (`:134`), with its comment (ADR-2106 amendment 2026-11-16). No service, profile, port, mount, build target or image changes. The Jev variables and the owner ruling recorded above are untouched. Decision intact.

Re-verified 2026-11-17 at c143ef890: `docker-compose.unified.yml` dev service: `VISIONCLAW_DEV_MODE` default `:-0` and dev ports bound to `${VISIONCLAW_BIND:-127.0.0.1}`; the System One and JEV variables are untouched; this record makes no claim about it.

## Re-verification — 2026-12-20 (`94038d579`)

**Re-verified 2026-12-20 at `94038d579`.** `git diff c143ef890..a33927b16 -- docker-compose.unified.yml` (commits `fbb46da25`, `e067fac18`). The compose changes are the removal of the dev service's `agentbox/schema` bind mount, the `loom` port bind `${LOOM_BIND:-127.0.0.1}` and the `codescape` estate-scene repoint from `agentbox` to `stratum-extensions`; the System One and JEV settings are untouched. Anchors at `a33927b16`: the shared `x-system-one-environment` block (`AGENTBOX_SYSTEM_ONE_PROXY:-1`, endpoint `http://agentbox:8094/v1/systemone`, model `jev-latest`, `BACKEND_LOCAL:-0`) `docker-compose.unified.yml:7-11`, merged into the common block (`:14`), `loom` (`:400`) and `codescape` (`:488`); `VISIONCLAW_JEV:-1` `:24`, `VISIONCLAW_JEV_ALLOW_CLOUD:-0` `:25`, `VISIONCLAW_JEV_AUTO_MIN_CONFIDENCE` empty `:31`; `LOOM_JEV_ALLOW_CLOUD:-0` `:408`, `CODESCAPE_JEV:-1` `:517`, `CODESCAPE_JEV_ALLOW_CLOUD:-0` `:518`; the common block is applied to both application services (`:93`, `:279`). `crates/visionclaw-jev/src/edge.rs`, `wire.rs` and `src/handlers/jev_handler.rs` are unchanged in the range (`Fallback::LowConfidence` returns at `edge.rs:219`, `:222`). The decision (flags on, advisory `authority: none` edge route, automatic thresholds unset) holds. One related change sits outside the governed diff and is recorded because of the `review_trigger` "System One route moving off the shared agentbox proxy": `scripts/launch.sh` now lets `STRATUM_DECISIONS=local|openjev` overlay `stratum/providers/system-one/consumers.yaml` (`docker_compose`, `:412-430`) and checks the private decision network first (`check_decision_route`, `:826-855`); the default is `external`, so the compose route above is still the default and the trigger is not met. That overlay file is not tracked at `a33927b16` (no `stratum/` directory in `git ls-tree`), so the opt-in route cannot start from a clean checkout. Read from the diff and source only; no test or runtime check. Nothing in `a33927b16..94038d579` is the golden-thread branch `fix/golden-thread-2026-12-20` (2026-12-20) touches these governed paths.

## Re-verified 2026-12-23 (`753963027`, access follows the stored role)

Compose now gives a signed-in key with no stored role the Viewer role by default (ADR-2245). Nothing this record governs changed. Checked by reading the diff.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**Holds as far as the source can show.** 13 clauses hold, 0 differ, 2 cannot be shown from the source, 2 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

1 earlier section above said that the decision holds without recording a check of each clause; it says so now, and what it tells of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Not shown**

- Current-state note 2026-12-21: do not point typed decisions at agentbox:8094
- Supervisord inherits the application environment

**Holds**

- Both Compose application profiles enable the master switch (`docker-compose.unified.yml:24`)
- Amendment 2026-10-30: one x-system-one-environment block (proxy on, http://agentbox:8094/v1/systemone, jev-latest, BACKEND_LOCAL 0) merged into VisionClaw, loom and codescape (`docker-compose.unified.yml:7-11`, `crates/visionclaw-jev/tests/deployment.rs`)
- Codescape opts its existing classifier in against the same endpoint (`docker-compose.unified.yml:517`, `crates/codescape-server/src/voice/jev.rs:172`)
- Environment values stay overridable; no vendor key is introduced (`docker-compose.unified.yml`)
- Owner ruling 2026-11-16: the three ALLOW_CLOUD variables default to 0, and a local-only item then resolves no endpoint unless the backend is declared local (`docker-compose.unified.yml:25`, `crates/visionclaw-jev/src/config.rs`)
- POST /api/jev/edge is authenticated (`src/handlers/jev_handler.rs:78`, `src/api_routes.rs:145`)
- The route accepts bounded labels, classes and evidence (`crates/visionclaw-jev/src/edge.rs:85`)
- It returns a fixed-vocabulary suggestion with authority: none (`jev_handler.rs:71`, `edge.rs`)
- It uses the suggestion threshold and domain/range checks (`edge.rs:184`)
- Automatic edge gap-fill keeps its separate automatic threshold (`edge.rs:170`, `hub.rs:111`)
- Neither the route nor the configuration creates graph writes or approves proposals (`jev_handler.rs`, `src/services/github_sync_service.rs:2866`)
- Automatic thresholds remain unset pending calibration (`docker-compose.unified.yml:31`)
- Model failures fall open (`jev_handler.rs`)
