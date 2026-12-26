---
id: ADR-2119
title: Production ingress is declared, LAN or tunnel
date: 2026-10-02
decision_status: accepted
implementation_status: complete
activation_status: staged
supersedes: []
superseded_by: []
verified_commit: 2092e3cfe26512411b16bf116094eae1c5d70052
verified_paths: [scripts/launch.sh, docker-compose.unified.yml, crates/visionclaw-integration-tests/tests/prod_ingress.rs]
owner: jjohare
review_trigger: "Activation (staged → live): the first prod-profile start on the Trust DGX Spark (NHS residential 2026-11-03..05), LAN-only with the tunnel down. Review: a third ingress (reverse proxy, VPN, public port), any change to the prod pre-flight in scripts/launch.sh, or the cloudflared service's profiles"
repo: visionclaw
domain: BASELINE-architecture
lineage: "owner decision 2026-10-02 Q1 (Trust runs the prod profile) and R2 (the tunnel may stay down; the Trust box is LAN-only); TODO-unified CY-C-D1; ADR-2037 and ADR-2039/2108 (dev bypass stays out of prod)"
---

# ADR-2119 — Production ingress is declared, LAN or tunnel

## Context
The Trust residential runs the prod profile (owner decision 2026-10-02, Q1) and is
LAN-only; its Cloudflare tunnel may stay down (R2). `launch.sh up prod` demanded a
concrete `CLOUDFLARE_TUNNEL_TOKEN` and started the whole `prod` compose profile,
which included `cloudflared` with `restart: unless-stopped` and no token check. A
LAN host could therefore not start prod honestly: it needed a placeholder token,
and that token left `cloudflared` crash-looping (TODO-unified CY-C-D1). Treating an
empty token as "no tunnel" would be worse, because a forgotten token on a tunnelled
host must keep failing loudly.

## Decision
1. A prod host declares its ingress in `.env.prod` as `VISIONCLAW_INGRESS=lan` or
   `VISIONCLAW_INGRESS=tunnel`. Any other value refuses to start. An `.env.prod`
   that does not declare it keeps the tunnel contract (the pre-ADR behaviour).
2. `cloudflared` runs only under its own compose profile, `tunnel`. `launch.sh`
   activates `prod,tunnel` for tunnel ingress and `prod` alone for LAN ingress.
   LAN `up` removes a tunnel container left from an earlier tunnel start; prod
   `down` and `clean` always include the `tunnel` profile.
3. The prod pre-flight (`up`/`restart`) requires `MANAGEMENT_API_KEY`,
   `VISIONCLAW_AGENT_KEY` and `SOLID_PROXY_SECRET_KEY` in both modes. Tunnel
   ingress also requires `CLOUDFLARE_TUNNEL_TOKEN`. LAN ingress instead requires
   an explicit `CORS_ALLOWED_ORIGINS`, because the compose default names the
   owner's public domain.
4. Both modes refuse `SETTINGS_AUTH_BYPASS`, `ALLOW_INSECURE_DEFAULTS`,
   `VISIONCLAW_DEV_MODE` and `DEV_AUTH_LOOPBACK` in `.env.prod`, even as false:
   the launcher's list now matches the release binary's `FORBIDDEN_DEV_VARS`
   (`src/config/security_profile.rs`). LAN ingress is not a dev mode.

## Consequences
What LAN ingress changes against tunnel ingress, per tunnel assumption:

| Assumption | Tunnel | LAN |
|---|---|---|
| `CLOUDFLARE_TUNNEL_TOKEN` | required | ignored (a warning if set) |
| `cloudflared` container | started | never started; a stale one is removed |
| Public hostname | the tunnel's | none; clients use `http://<host>:3001` |
| `CORS_ALLOWED_ORIGINS` | compose default allowed | must be set to the host's own origin |
| Headset transport | `wss://` via the tunnel | `XR_BACKEND_WS=ws://<host>:3001` on the LAN; NIP-98 `u`-tags sign `host:port`, which prod nginx keeps since `e7e6b61d8` (owner decision Q3) |
| `FORUM_RELAY_URL` | owner's relay by default | unchanged: outbound, not ingress; set it if the box has no internet egress |
| OAuth callbacks | none in the server | none in the server |

- LAN ingress is plain HTTP and WebSocket on the LAN. The LAN is the network
  boundary; authentication is unchanged (NIP-98, RBAC, the security profile).
- `docker compose --profile prod` run by hand no longer starts the tunnel; a
  tunnelled host started outside `launch.sh` must add `--profile tunnel`. The
  standalone `docker-compose.cloudflared.yml` is unaffected.
- Existing tunnelled `.env.prod` files keep working unchanged.

## Verification
At `verified_commit`, `cargo test -p visionclaw-integration-tests --test
prod_ingress` passes 9 hermetic cases, wired into CI's integration-contract step.
They run the real `scripts/launch.sh` against a scratch root with a fake `docker`
that records every call, so nothing is launched:
`lan_prod_without_tunnel_token_plans_a_start_without_cloudflared`,
`tunnel_prod_without_token_refuses_before_touching_docker`,
`undeclared_ingress_keeps_the_tunnel_contract`,
`tunnel_prod_with_token_starts_the_tunnel_profile`,
`lan_prod_still_refuses_every_dev_flag`,
`lan_prod_still_demands_the_secrets_and_explicit_cors`,
`unknown_ingress_value_is_refused`, `prod_down_reaches_a_leftover_tunnel` and
`cloudflared_runs_only_under_the_tunnel_profile`. Seven failed before the change
(the two refusal cases already held). `docker compose config --services` lists
`visionclaw-production` alone for `--profile prod`, and adds `cloudflared` only with
`--profile tunnel`. Activation is staged: no Trust host has started yet.

## Re-verification — 2026-10-07 at ed5644d03 (live memory cloud, ADR-2133)

**Governed change:** `docker-compose.unified.yml` adds `RUVECTOR_PG_CONNINFO` (empty default) and five `MEMORY_CLOUD_*` variables to the `visionclaw` and `visionclaw-production` environment blocks, after `FORUM_RELAY_URL`; no other key, profile, port, volume or build argument changes. **Decision unaffected.** Ingress (LAN or tunnel) is untouched; the sidecar is reached over the internal `visionclaw_network`. `verified_commit` moved to `ed5644d03`. Source reading of the diff (`git diff 20499efc6..ed5644d03` on the governed paths) plus `cargo check --lib --bins` and `cargo test --lib -- auth rbac memory_cloud` (62 + 5 pass) at the landing commit.

## Re-verification — 2026-10-07 at b43a2a1e6 (memory-cloud security review)

**Governed change:** `docker-compose.unified.yml` adds `MEMORY_CLOUD_QUERY_PER_MINUTE: ${MEMORY_CLOUD_QUERY_PER_MINUTE:-30}` to the visionclaw (after line 135) and visionclaw-production (after line 253) environment blocks; nothing else changes. Ingress declaration and ports are unchanged. The decision holds.

## Re-verification — 2026-10-07 at a9d587976 (dev inputs, compose-hash label)

**Governed change (a9d587976, ADR-2008 amendment):** `docker-compose.unified.yml`: the dev `visionclaw` service's six single-file bind mounts (`Cargo.toml`, `Cargo.lock`, `build.rs`, `client/index.html`, `client/vite.config.ts`, `client/tsconfig.json`) are replaced by one read-only directory bind of the gitignored `.dev-inputs/` at `/app/.dev-inputs` (`create_host_path: false`), and both `visionclaw` and `visionclaw-production` gain the label `visionclaw.compose-hash: ${VISIONCLAW_COMPOSE_HASH:-}`. No environment key, profile, port, network or build argument changes. `scripts/launch.sh`: `start_environment` hashes the app service's resolved config and recreates a running container whose `visionclaw.compose-hash` differs (prod too); new dev-only `redeploy`; dev-only `.dev-inputs/` publishing; `detect_dind` no longer dies silently under `pipefail` when a container vanishes between `ps` and `inspect`. Ingress resolution, profiles, the tunnel/LAN split and the prod pre-flight are unchanged; `cargo test -p visionclaw-integration-tests --test prod_ingress` passes 9/9. **Still holds.**

## Re-verification — 2026-10-08 at 67086c29e

`docker-compose.unified.yml` changed only in the memory-cloud sample default
(`MEMORY_CLOUD_SAMPLE` 6000 → 30000, ADR-2133 amendment; `docker-compose.unified.yml:136`, `:275`). Nothing
this decision governs moved, so it holds as written.

## Re-checked at b4a175412 (2026-10-19)

**Holds.** Since 67086c29e the governed files changed only by the Codescape sidecar (ADR-2143): `scripts/launch.sh` adds a dev-only `CODESCAPE=1` branch inside the dev case of `set_environment_vars` (`COMPOSE_PROFILES="dev,codescape"`), and `docker-compose.unified.yml` adds `codescape*` services, volumes and an ingest-token secret under the `codescape` profile. Neither touches prod ingress. Opened at HEAD:
- **D1:** `PROD_INGRESS` defaults to `tunnel` (`launch.sh:25`); `resolve_prod_ingress` accepts `lan`/`tunnel` and refuses anything else (`:172-179`).
- **D2:** `cloudflared` is under `profiles: [tunnel]` only (`docker-compose.unified.yml:337-338`); tunnel ingress sets `COMPOSE_PROFILES="prod,tunnel"` (`launch.sh:287-288`); LAN `up` removes a stray container (`:874-876`); `down` and `clean` include `tunnel` (`:896-898`).
- **D3:** required secrets `MANAGEMENT_API_KEY VISIONCLAW_AGENT_KEY SOLID_PROXY_SECRET_KEY`, plus the tunnel token for tunnel and `CORS_ALLOWED_ORIGINS` for LAN (`:208-222`).
- **D4:** the four refused variables (`:198`) equal `FORBIDDEN_DEV_VARS` (`src/config/security_profile.rs:59-64`).
- **Test wiring:** `prod_ingress.rs` still holds the nine named cases and CI runs it (`.github/workflows/ci.yml:120`). Not re-run here: no build was permitted.

Re-verified 2026-10-30 at c75004696: `docker-compose.unified.yml` gains the shared System One block and Codescape estate mounts; `scripts/launch.sh` gains sidecar selection (dev `up`/`restart` only). The ingress decision is untouched. Anchors at HEAD: `PROD_INGRESS` default `launch.sh:25`, `resolve_prod_ingress` `:177`, required secrets `:215`, tunnel `COMPOSE_PROFILES="prod,tunnel"` `:297`, LAN stray-cloudflared removal `:885`, `down` `:907`; `cloudflared` service `docker-compose.unified.yml:339` with its profile at `:358`. Sidecar selection is dev-only (`main`: `ENVIRONMENT == dev`), so no prod path changed. The decision holds.

Re-verified 2026-11-16 at 9450923f9: the only change to this record's governed paths since its previous stamp is the cloud-judge default (`*_JEV_ALLOW_CLOUD` 1 to 0, ADR-2148 owner ruling) in `docker-compose.unified.yml` and `env.example`. This record makes no claim about that setting, so its decision and evidence are unaffected.


## Scoped source review — 2026-11-16 (local ontology feed)

Reviewed the governed-path delta through `a45077526e9bad84163ccd0883c2fd1ff8a9378a`. `docker-compose.unified.yml` gains one environment default on the dev service, `ONTOLOGY_PULL_URL: "${ONTOLOGY_PULL_URL:-file:///vault/.ontology-release/current}"` (`:134`), with its comment (ADR-2106 amendment 2026-11-16). No service, profile, port, mount, build target or image changes. Ingress is untouched; `cloudflared` stays under `profiles: [tunnel]` (`:350`). Decision intact.

Re-verified 2026-11-17 at c143ef890: `docker-compose.unified.yml` dev service: `VISIONCLAW_DEV_MODE` default `:-0` and dev ports bound to `${VISIONCLAW_BIND:-127.0.0.1}`; the prod service, the `tunnel` profile and the launcher are untouched; this record makes no claim about it.

## Re-verification — 2026-12-20 (`94038d579`)

**Re-verified 2026-12-20 at `94038d579`.** `git diff c143ef890..a33927b16 -- docker-compose.unified.yml scripts/launch.sh` (commits `fbb46da25`, `e067fac18` and the workspace/speech launcher work). Governed changes: `launch.sh` retires the agent-container commands (`--with-agent` now exits 64), adds `--with-workspace`, `start_speech_engines`, `check_decision_route` and `start_optional_sessions` (all no-ops under their `external` defaults; `start_optional_sessions` now also runs after a prod `up`, `:983`), and wraps compose in `docker_compose`, which adds an overlay file only for `STRATUM_DECISIONS=local|openjev`. `docker-compose.unified.yml` drops the dev service's `agentbox/schema` mount, binds `loom` to `${LOOM_BIND:-127.0.0.1}` and repoints the `codescape` scene; the prod service, `cloudflared` and its profile are untouched. The ingress decision holds. Anchors at `a33927b16`: D1 `PROD_INGRESS="tunnel"` default `scripts/launch.sh:22`; `resolve_prod_ingress` `:177-190` accepts `lan`/`tunnel` and exits 1 otherwise. D2 `cloudflared` under `profiles: [tunnel]` (`docker-compose.unified.yml:352`, `:371-372`); tunnel ingress sets `COMPOSE_PROFILES="prod,tunnel"` (`launch.sh:300-301`); LAN `up` removes a stray container (`:972`); prod `down` and `clean` include `tunnel` (`:995`, `:1095`). D3 `required_settings` `MANAGEMENT_API_KEY VISIONCLAW_AGENT_KEY SOLID_PROXY_SECRET_KEY` plus `CLOUDFLARE_TUNNEL_TOKEN` (tunnel) or `CORS_ALLOWED_ORIGINS` (LAN) at `:213-231`. D4 the four refused variables at `:205` still equal `FORBIDDEN_DEV_VARS`. `crates/visionclaw-integration-tests/tests/prod_ingress.rs` is unchanged in the range. Not run: `cargo test -p visionclaw-integration-tests --test prod_ingress` was not executed, so the record's 9-case evidence is not renewed here; by reading, its prod path (no `STRATUM_*` set) goes through the `external` no-op branches. The new launcher paths call `stratum/...` scripts that are not tracked at `a33927b16`; they are opt-in and not on the prod ingress path. Nothing in `a33927b16..94038d579` is the golden-thread branch `fix/golden-thread-2026-12-20` (2026-12-20) touches these governed paths.

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `94038d579..fc5075037`:

- `crates/visionclaw-integration-tests/tests/prod_ingress.rs`: test harness only: a stand-in that cannot run ends the test.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verified 2026-12-23 (`753963027`, access follows the stored role)

Compose now gives a signed-in key with no stored role the Viewer role by default (ADR-2245). Nothing this record governs changed. Checked by reading the diff.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**Every clause in force holds in the source.** 7 clauses hold, 0 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

2 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Holds**

- 1. .env.prod declares VISIONCLAW_INGRESS=lan or tunnel; any other value refuses to start; undeclared keeps the tunnel contract **But:** a line written `export NAME=` is not seen. (`scripts/launch.sh:177-190`, `prod_ingress.rs`)
- 2a. cloudflared runs only under its own compose profile, tunnel (`docker-compose.unified.yml:352`, `docker-compose.cloudflared.yml`)
- 2b. launch.sh activates prod,tunnel for tunnel ingress and prod alone for LAN (`scripts/launch.sh:300-304`)
- 2c. LAN up removes a tunnel container left from an earlier tunnel start (`scripts/launch.sh:966-973`, `docker-compose.unified.yml:276-277`)
- 2d. Prod down and clean always include the tunnel profile (`scripts/launch.sh:992-995`)
- 3. The up/restart pre-flight requires three secrets in both modes, plus the tunnel token (tunnel) or CORS_ALLOWED_ORIGINS (LAN) (`scripts/launch.sh:215-232`, `docker-compose.unified.yml:293`)
- 4. Both modes refuse SETTINGS_AUTH_BYPASS, ALLOW_INSECURE_DEFAULTS, VISIONCLAW_DEV_MODE and DEV_AUTH_LOOPBACK in .env.prod, even as false; the list matches FORBIDDEN_DEV_VARS **But:** a line written `export NAME=` is not seen. (`scripts/launch.sh:204-210`, `src/config/security_profile.rs:60-65`)
