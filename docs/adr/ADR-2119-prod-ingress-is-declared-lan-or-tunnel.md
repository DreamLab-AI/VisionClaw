---
id: ADR-2119
title: Production ingress is declared, LAN or tunnel
date: 2026-10-02
decision_status: accepted
implementation_status: complete
activation_status: staged
supersedes: []
superseded_by: []
verified_commit: 70cf0ba0abf46cfd9ced866a3980637f7f272b8f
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

## Scoped source review — 2026-11-16 (local ontology feed)

Reviewed the governed-path delta through `a45077526e9bad84163ccd0883c2fd1ff8a9378a`. `docker-compose.unified.yml` gains one environment default on the dev service, `ONTOLOGY_PULL_URL: "${ONTOLOGY_PULL_URL:-file:///vault/.ontology-release/current}"` (`:134`), with its comment (ADR-2106 amendment 2026-11-16). No service, profile, port, mount, build target or image changes. Ingress is untouched; `cloudflared` stays under `profiles: [tunnel]` (`:350`). Decision intact.

Re-verified 2026-11-17 at c143ef890: `docker-compose.unified.yml` dev service: `VISIONCLAW_DEV_MODE` default `:-0` and dev ports bound to `${VISIONCLAW_BIND:-127.0.0.1}`; the prod service, the `tunnel` profile and the launcher are untouched; this record makes no claim about it.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **Every clause in force holds in the source.** 7 clauses hold, 0 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Holds**

- 1. .env.prod declares VISIONCLAW_INGRESS=lan or tunnel; any other value refuses to start; undeclared keeps the tunnel contract **But:** a line written `export NAME=` is not seen. (`scripts/launch.sh:177-190`, `prod_ingress.rs`)
- 2a. cloudflared runs only under its own compose profile, tunnel (`docker-compose.unified.yml:352`, `docker-compose.cloudflared.yml`)
- 2b. launch.sh activates prod,tunnel for tunnel ingress and prod alone for LAN (`scripts/launch.sh:300-304`)
- 2c. LAN up removes a tunnel container left from an earlier tunnel start (`scripts/launch.sh:966-973`, `docker-compose.unified.yml:276-277`)
- 2d. Prod down and clean always include the tunnel profile (`scripts/launch.sh:992-995`)
- 3. The up/restart pre-flight requires three secrets in both modes, plus the tunnel token (tunnel) or CORS_ALLOWED_ORIGINS (LAN) (`scripts/launch.sh:215-232`, `docker-compose.unified.yml:293`)
- 4. Both modes refuse SETTINGS_AUTH_BYPASS, ALLOW_INSECURE_DEFAULTS, VISIONCLAW_DEV_MODE and DEV_AUTH_LOOPBACK in .env.prod, even as false; the list matches FORBIDDEN_DEV_VARS **But:** a line written `export NAME=` is not seen. (`scripts/launch.sh:204-210`, `src/config/security_profile.rs:60-65`)

**Read since, on 2026-12-28.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`7e3f4b48e`, production names a profile (read on 2026-12-28).** `launch.sh` adds one refusal after the ingress checks: production `up` or `restart` needs a known `VISIONCLAW_SECURITY_PROFILE` (`bd7b63eb2`, ADR-2038), in both ingress modes. `prod_ingress.rs` gives its fixture a profile and adds a test of that refusal and one of the withdrawn relay's 410 in both proxies. The ingress declaration, the `tunnel` profile, the required secrets and the forbidden development settings are unchanged. Compose sets `APP_ENV=production` and drops unused variables. No test was run. The clauses hold.
- **`e1739aa67`, comments no longer name Agentbox (read on 2026-12-28).** In `docker-compose.unified.yml` only comments changed; a YAML parser reads the same document before and after, and `docker compose config` was not run. The `prod_ingress` test target passed (13 tests). The clauses hold.
- **`39ae4268d`, after the final review of co-analysis (read on 2026-12-29).** `prod_ingress.rs` gains a test that neither proxy logs a request to the candidate routes. The production proxy logs no request, as before, and its configuration did not change; nor did `launch.sh` and Compose. The clauses hold.
- **`3a22be55e`, one comment (read on 2026-12-30).** `docker-compose.unified.yml` alone changed among the cited files: in a comment on `DISTILL_BACKEND_URL`, a private network address became `<lan-host>`. No setting changed. The clauses hold as before.
- **`2e2e68f98`, where the Stratum extensions are (read on 2026-12-30).** `scripts/launch.sh` alone changed among the cited files: `STRATUM_EXTENSIONS_DIR` can name the checkout that decisions, speech, three sidecars and the two workspace build commands read from; without it that is `stratum/`, as before. In the launcher the ingress choice, its profiles, the pre-flight and the refused settings did not change, though their lines moved by up to 10. The clauses hold.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-12-20, `94038d579`.** Not run: `cargo test -p visionclaw-integration-tests --test prod_ingress` was not executed, so the record's 9-case evidence is not renewed here; by reading, its prod path (no `STRATUM_*` set) goes through the `external` no-op branches. The new launcher paths call `stratum/...` scripts that are not tracked at `a33927b16`; they are opt-in and not on the prod ingress path.

**Earlier wording.** This entry replaced 9 sections on 2026-12-26; 2 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2119-prod-ingress-is-declared-lan-or-tunnel.md`; a pointer elsewhere in this record to a re-verification means that text.
