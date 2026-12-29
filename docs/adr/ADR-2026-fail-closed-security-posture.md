---
id: ADR-2026
title: Fail-closed security posture — flag absence widens nothing, release aborts on promoted dev-auth
date: 2026-08-31
decision_status: accepted
implementation_status: partial
activation_status: live
supersedes: []
superseded_by: []
verified_commit: a0cebbd7d54d8ffbdb24b1f9bfc5103b4c40512c
verified_paths: [src/middleware/rbac_gate.rs, src/main.rs, src/services/role_store.rs]
owner: jjohare
review_trigger: any new security-relevant env flag, or a request to soften the release boot-abort to a warning
repo: visionclaw
domain: SECURITY-profiles
lineage: legacy ADR-011 (no log-and-allow, fail closed), ADR-142 (fail-closed flag defaults), T2-auth-gating V3 resolution
---

# ADR-2026 — Fail-closed security posture — flag absence widens nothing, release aborts on promoted dev-auth

## Context

Two failure modes leak access. First, a security-relevant env flag that defaults
open means a forgotten var silently widens the surface. Second, dev-auth bypass
knobs (`SETTINGS_AUTH_BYPASS`, `ALLOW_INSECURE_DEFAULTS`, `VISIONCLAW_DEV_MODE`,
`--allow-skip-auth`) are `#[cfg]`-stripped from release builds, so they cannot
grant bypass — but their presence at deploy time signals a dev config was
promoted to production and must not pass silently. Legacy ADR-011 forbade
log-and-allow; ADR-142 set the flag lattice; the T2-auth-gating V3 resolution
made env promotion a hard boot failure. This merges those two facets.

## Decision

The absence of any security-relevant flag grants nothing more. `RBAC_PUBLIC_READS`
and `RBAC_ALLOW_OWNERLESS` both `unwrap_or(false)`; an owner-less store aborts
boot with `PermissionDenied` unless `RBAC_ALLOW_OWNERLESS=1` is set explicitly;
every role-lookup `Err` resolves down to `Viewer`, never up. In non-debug builds without dev-auth,
`enforce_release_env_hygiene()` aborts at boot: `--allow-skip-auth` in argv exits
`1`; any of the three suspect env vars, or `NODE_ENV=development`+`DOCKER_ENV`
together, exits `2`. This forecloses defaulting any auth gate open and forecloses
booting a release binary that carries dev-config fingerprints.

## Consequences

- A misconfigured or empty environment is safe by construction; there is no
  "we forgot the flag, so it opened up" path.
- Operators who genuinely run single-operator/owner-less must opt in visibly
  (`RBAC_PUBLIC_READS=1`, `RBAC_ALLOW_OWNERLESS=1`) — friction is the point.
- A non-debug image without dev-auth that inherits both `NODE_ENV=development`
  and `DOCKER_ENV` will refuse to
  boot even though it is not actually vulnerable; the fix is to clean the env,
  not the binary. Exit codes `1`/`2` must be understood by orchestration.
- Role-lookup errors degrade to `Viewer`, which overlaps the RBAC record
  ADR-2010 (cross-ref) rather than being re-litigated here.

## Verification

Re-checked at `e0f8cd896`: `public_reads_enabled` `unwrap_or(false)` at
`src/middleware/rbac_gate.rs:121-128`; owner-less `PermissionDenied` return at
`src/main.rs:729-739` (with `RBAC_ALLOW_OWNERLESS` opt-out at 717-719); role
`Err(e) => UserRole::Viewer` at `src/services/role_store.rs:204-208`;
`enforce_release_env_hygiene` argv `exit(1)` and `SUSPECT_ENVS`/`NODE_ENV+DOCKER_ENV`
`exit(2)` at `src/main.rs:117-163`, gated `#[cfg(not(any(debug_assertions,
feature = "dev-auth")))]` with a no-op dev stub. All four constructs are live.

## Closeout extension — 2026-09-04

CP-01/04/08. Owner remains jjohare with authentication/release maintainers. The scoped default parsers, ownerless boot refusal and non-debug/no-dev-auth hygiene are present. Historical complete/live declarations are retained for those mechanisms, not universal production posture. The release hygiene function is a stub when dev-auth is compiled, role errors resolve to Viewer rather than denying all reads, and the unassigned-signer default remains Editor unless narrowed.

**Acceptance condition:** Define the effective profile across feature set, all bypass/report controls, role fallbacks, peer/proxy handling and public route exceptions. Test missing versus zero-valued variables, report-mode construction/date rollover/restart, ownerless/error paths and production artefact promotion. Bind configuration and binary identity to the same pre-listener acceptance receipt. Reopen on any security-relevant setting, build feature, route exception or fallback. See the [profile review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/role-authority.md#profile-claims-and-effective-policy) and [source receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/security-profile-snapshot.json). The prior nine helper cases retain matching source hashes; no new live profile or network test ran.

## Acceptance progress — 2026-09-05

**Implemented.** The fail-closed posture gains a boot-time enforcement point.
`enforce_release_env_hygiene()` covered three suspect variables plus the argv
flag; `src/config/security_profile.rs` (see ADR-2038) extends that to the whole
effective profile and runs it **before the listener binds**.

Two gaps in the original hygiene check are closed: `DEV_AUTH_LOOPBACK` — the
ADR-2012 dev-token runtime opt-in — is now in the forbidden set, and
`RBAC_GATE_MODE=report` is now a rejection in a production artefact, which the
env-hygiene list did not cover at all. The presence-not-truthiness rule the ADR
already relied on is made explicit and tested: `SETTINGS_AUTH_BYPASS=0` is a
rejection, not a disabled feature.

**Tests.** `cargo test --lib --no-default-features security_profile` — 29
passed, 0 failed.

**Receipts.** `docs/estate-closeout/2026-09-05/adr-2012-2038-security-profile.txt`.

**Remains open.** The boot abort's exit code and message are asserted only in
the pure evaluator, not by running a binary; `assert_effective_profile_or_exit`
itself is not exercised end to end.

## Source closeout verification — 2026-09-07

The pre-bind assertion now rejects every finding for non-debug builds, including release/dev-auth. main.rs additionally logs selected storage membership and supports opt-in writer checkpointing; neither bypasses the assertion. Actual default release artefact negative probes returned exit 2 for forbidden variables set to zero. The exact artefact receipt predates later storage implementation; no rebuilt deployment image is claimed.

Verified implementation: `1ad881cab5ed786fc112f6e50db03fd587e23ec0`. Evidence: [VisionClaw execution report](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/closeout/2026-09-07-execution-visionclaw.md). The embedded-pod library suite passed 1,364 tests (six ignored); a subsequent focused three-test handshake suite also passes. Source verification does not assert deployment activation. Earlier dated observations remain historical.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 7 clauses hold, 1 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- Two flags do not follow "absence grants nothing more". Without `APP_ENV=production` the server also accepts pages from its own host name (`src/main.rs:943-968`), as the flag table in SECURITY-profiles says. The other is the setting for signed proposals, which waits for the owner (VC-PROPOSAL-SIGNATURE-DEFAULT). (VC-PROFILE-PINS-UNCHECKED) **Settled:** signed proposals at `9ec74c381`, `APP_ENV` for release builds at `c5d919dbf`.

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- RBAC_PUBLIC_READS and RBAC_ALLOW_OWNERLESS both unwrap_or(false) **But:** the development compose file sets both to 1 when nobody sets them. (`src/middleware/rbac_gate.rs:140-147`, `src/main.rs:709-711`)
- An owner-less store aborts boot with PermissionDenied unless RBAC_ALLOW_OWNERLESS=1 (`src/main.rs:712-731`)
- Every role-lookup Err resolves down to Viewer, never up (`src/services/role_store.rs:511-525`, `src/utils/auth.rs`)
- In non-debug builds without dev-auth, --allow-skip-auth in argv exits 1 (`src/main.rs:103-112`, `tests/startup_refusals.rs`)
- Any of the three suspect variables, or NODE_ENV=development with DOCKER_ENV, exits 2 (`src/main.rs:114-145`, `src/config/security_profile.rs:60-65`)
- The check applies only to non-debug builds without dev-auth; other builds have a no-op stub (`src/main.rs:103`)
- 2026-09-05 and 2026-09-07 extensions: the whole profile is asserted before the listener binds, presence not truthiness, rejecting DEV_AUTH_LOOPBACK and report mode; every finding is fatal in every … **But:** `APP_ENV` is not among what is checked. (`src/main.rs:857-868`, `security_profile.rs`)

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`d40acfde3`.** `src/main.rs` adds one filter to the log (`src/utils/log_filter.rs`), which keeps debug and trace lines of two libraries out unless `RUST_LOG` names them. The defaults of the flags, the refusal of a store without an owner and the check of the release environment did not change, and no variable left the startup checks. The difference recorded on 2026-12-26 stands. The other clauses hold.
- **`530709ae7`, the class of a case leaves the log.** `main.rs` gives the log's writer one more step (`log_filter::without_case_names`), which replaces the class in the id of an elevation case. The check of the release environment still runs before it and writes to stderr. No flag, default or exit code changed.
- **`7e3f4b48e`, the profile's pins are checked (read on 2026-12-28).** `main.rs` asserts the profile just after the data directory is claimed, before any store is opened. A release build under a declared profile now refuses to start unless `APP_ENV` is `production` (`c5d919dbf`), and one with no profile was already refused, so the `APP_ENV` half of the difference of 2026-12-26 is settled for release builds. Its other half, signed proposals, was settled at `9ec74c381`: signatures are required unless the setting says no (`proposal_spine.rs`, ADR-2274). The defaults of the flags, the refusal of a store without an owner and the release environment check did not change. The clauses hold.
- **`19027a6b4`, the retired proposal route (read on 2026-12-28).** `rbac_gate.rs` gains one exception: `POST /api/ontology-agent/propose`, that method and path alone, needs no sign-in, because it only answers 410 (`26f1ba536`). No flag, default, role fallback or start-up check changed. The clauses hold.
- **`9bb6e66ef`, the co-analysis routes (read on 2026-12-29).** `rbac_gate.rs` can now be told that `/api/candidates` is mounted. Only then, and on those paths alone, any signed caller passes the gate, reads and writes alike; the routes' own check asks for a person with a stored Editor role (`candidate_caller.rs`). `main.rs` hands the candidate store to the sync, builds the candidate routes' state only if `CO_ANALYSIS_EXPERIMENT` is on, and passes it to `api_routes::mount`; nothing else in it changed. The new flag follows this record's first rule: absent or unknown means off, and production ignores it. No existing default, role fallback or start-up check changed. The clauses hold.
- **`39ae4268d`, after the final review of co-analysis (read on 2026-12-29).** `rbac_gate.rs`: while the co-analysis routes are mounted, an answer in which they have let nobody in is replaced by the 403 that the same request gets on any other path, so a Viewer's write there is a 403 again. `main.rs`: the request log is made by `log_path::request_log`, which has the format of before and leaves out the candidate routes. No default, role fallback or start-up check changed. The clauses hold.
- **`a0cebbd7d`, an open question in a shared room (read on 2026-12-29).** `main.rs`: the co-analysis state is given the list of live rooms, and the rooms are given the rule for who may be told of a question; with the experiment off, or in production, both are absent. No default, role fallback or start-up check changed, and a rule that cannot answer names no question. The clauses hold.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-10-19, `b4a175412`.** Governed changes since `bb76e75bd`: `src/main.rs` (+14: telemetry log guard, `SemanticService` registration) and `src/middleware/rbac_gate.rs` (+116: the gate now classifies the router-decoded path `routed_path(&req)`, closing a percent-encoding bypass such as `/api/%61dmin`; `GET /api/admin/rbac/whoami` is `Authenticated`, every other method and sub-path stays `Admin`).
- **2026-12-20, `94038d579`.** Governed change in `a33927b16..94038d579` is the golden-thread branch `fix/golden-thread-2026-12-20` (2026-12-20): `src/services/role_store.rs` makes absence of `RBAC_DEFAULT_ROLE` (unset or empty) resolve to Viewer instead of Editor. This makes the record's first rule (flag absence widens nothing) true for the default role, where before absence granted write access to any signer.
- **2026-12-20, `6a498d9a7`.** One fail-closed rule moves with this branch: boot no longer refuses a missing `MANAGEMENT_API_KEY` when `MANAGEMENT_API_HOST` is unset, because the Management API integration is then off and no client holds the key (`src/app_state.rs`, `6a498d9a7`); with a host set the key is validated exactly as before, and the `JWT_SECRET` insecure-default check runs in both cases.
- **2026-12-20, `aafb185d2`.** Governed change in `4c772288d..aafb185d2` (branch `fix/golden-thread-2026-12-20`, ADR-2233): `src/main.rs` adds one start-up check after the effective-profile assertion (`signed_decision::startup_check_or_exit`: an unknown approver-roster label, a malformed entry, or agent-only sign-off turned on in production without its acknowledgement exits 2; otherwise one log line when agent-only sign-off is enabled) and one request-timeout override for `/api/broker/headset-signer/pairings` (110 s).
- **2026-12-21, `c7a362f84`.** `src/services/role_store.rs` (`cea314a60`): one start-up line now states the effective unassigned-signer default role and its source (code default, the variable's value, or failed closed); every fail-closed default is unchanged. The compose file still defaults `RBAC_DEFAULT_ROLE` to `editor` and `RBAC_ALLOW_OWNERLESS` to `1`; a patch for the owner aligns it with the code and awaits the owner. (Since 2026-12-23 Compose defaults to `viewer`, ADR-2245; `RBAC_ALLOW_OWNERLESS` is still `1`.)
- **2026-12-23, `753963027`.** ADR-2245 tightens defaults: unsigned ontology writes are refused unless an operator allows them, and `demo-open` must also declare `PUBLIC_DEMO=read-only`. Nothing is widened by a missing flag.

**Earlier wording.** This entry replaced 59 sections on 2026-12-26; 31 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2026-fail-closed-security-posture.md`; a pointer elsewhere in this record to a re-verification means that text.
