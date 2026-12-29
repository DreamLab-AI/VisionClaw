---
id: ADR-2038
title: "Boot-time deployment-profile assertion with illegal-combination abort"
date: 2026-08-31
decision_status: accepted
implementation_status: partial
activation_status: live
supersedes: []
superseded_by: []
verified_commit: a0cebbd7d54d8ffbdb24b1f9bfc5103b4c40512c
verified_paths: [src/config/security_profile.rs, src/main.rs]
owner: jjohare
review_trigger: adoption of a production deployment, or any change to the profile env vars (RBAC_PUBLIC_READS, PUBKEY_VISIBILITY_FILTER, RBAC_DEFAULT_ROLE)
repo: visionclaw
domain: SECURITY-profiles
lineage: ADR-2027 (three named profiles, documented-prose gap), ADR-2003 (visibility-filter illegal combination), ADR-2010 (editor-default first-contact write), ADR-2026 (fail-closed posture the assertion enforces)
---

# ADR-2038 — Boot-time deployment-profile assertion with illegal-combination abort

## Context

ADR-2027 ratified three profiles but admits they are "documented prose, **not**
machine-selected — nothing at boot asserts the running env matches a named
profile," so flag drift is possible. The shipped `docker-compose.unified.yml`
realises demo-open (`RBAC_PUBLIC_READS:-1`). ADR-2003 records
`RBAC_PUBLIC_READS=1` + `PUBKEY_VISIBILITY_FILTER=0` as an illegal
full-disclosure combination with no runtime rejection. ADR-2010's shipped editor
default grants first-contact write. The `RBAC_DEFAULT_ROLE=viewer` lever already
landed (commit 8e78a9d19); the missing piece is the boot assertion that binds
these flags to a named, validated posture — not another lever.

## Decision

At boot the backend MUST resolve the active security profile from env — exactly
one of **demo-open**, **single-tenant**, **multi-user-locked** — log the resolved
profile name and its effective flag set, and ABORT with a non-zero exit when the
env is not a supported posture. Abort is mandatory in two cases: (1) the recorded
illegal full-disclosure combination `RBAC_PUBLIC_READS=1` +
`PUBKEY_VISIBILITY_FILTER=0` (ADR-2003), which no profile permits; and (2) any
env whose flags do not match the named invariants of the resolved profile in
`docs/SECURITY-profiles.md`. A production selector (any deployment not explicitly
opting into demo-open or single-tenant) MUST default to the **multi-user-locked**
profile. The assertion runs before the server binds a listener, so an
unsupported or leaky configuration never serves a request. Cross-refs: ADR-2003
(illegal combination), ADR-2010 (editor default the locked profile overrides),
ADR-2026 (fail-closed defaults the assertion enforces), ADR-2027 (the profiles
this asserts).

## Consequences

- An unsupported or leaky configuration fails fast at boot instead of running and
  silently serving over-disclosed data; the illegal full-disclosure combination
  becomes unbootable rather than merely undocumented.
- Operators gain a logged, machine-asserted statement of which profile is live —
  provable in incident review, closing the ADR-2027 drift gap.
- The shipped demo-open compose must now declare its profile explicitly; a bare
  or ambiguous production env resolves to multi-user-locked and will abort if its
  flags contradict that posture, so demo deployments must opt in on purpose.
- Follow-on work: a profile resolver + validator module, a boot-sequence hook
  ahead of listener bind, and a table of per-profile invariant checks kept in
  lockstep with `docs/SECURITY-profiles.md`.

## Verification

None yet — this record is `proposed` / `implementation_status: none` /
`activation_status: inactive`. No boot-time profile assertion exists (grep for a
resolver/abort path returns nothing). On implementation, verification MUST record:
the resolver source path and line, an abort test proving
`RBAC_PUBLIC_READS=1` + `PUBKEY_VISIBILITY_FILTER=0` yields a non-zero exit before
listener bind, and a production-default test proving an unspecified env resolves
to multi-user-locked. Set `verified_commit` and `verified_paths` at that point.

## Closeout extension — 2026-09-04

CP-01/04/06/08. Owner remains jjohare with release/authentication maintainers. Proposed/none/inactive is retained for the complete profile assertion. Existing development-variable hygiene and individual role/filter parsers do not jointly assert a named deployment profile. Extend the acceptance matrix to include RBAC report mode, whose construction-time acknowledgement can enable non-enforcement.

**Acceptance condition:** Bind image digest, source, feature closure and effective profile to a receipt. Test production rejection before listener bind, including forbidden variables set to zero, and prevent promotion of a dev-auth artefact. Exercise full REST and WebSocket paths, report-mode interaction, network reachability and sentinel attribution separately from helper parsing. Preserve the distinction between the peer-agnostic full bypass and loopback dev-token mechanism. Reopen on build features, boot sequencing, bypass branches or profile policy. See the [review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/role-authority.md#development-bypass-and-release-identity), [reproducer](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/dev-auth-probe.py) and [receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/dev-auth-probe.json). No full image, listener, HTTP or headset execution ran.

### Implementation status update — 2026-09-05 (ADR-2038)

`implementation_status` moves `none` → **complete** and `activation_status`
`inactive` → **staged**. `decision_status` deliberately stays `proposed`: the
implementation exists but has never landed in a commit, and promoting the
decision on the strength of untracked code would make this record assert
something a clean checkout cannot reproduce.

**The implementation.** `src/config/security_profile.rs` (1038 lines) is a pure
evaluator over `(EnvSnapshot, BuildIdentity, today)`:
`assert_effective_profile_or_exit` (`:528`) is called from `src/main.rs:873`,
inside the block at `:868-878`, **before** `HttpServer::new` (`:893`) and `.bind()`
(`:1146`). A production artefact with any finding prints each one and
`std::process::exit(2)`; a development build logs and continues
(`may_bind_listener`, `:358`). The boot receipt — `summary()` plus
`observed_flags` — is logged at `src/main.rs:879-883`.

`DeploymentProfile` (`:79`) implements ADR-2027's three profiles with
`expected_flags()` (`:120-136`) reproducing the table in
`docs/SECURITY-profiles.md` exactly, and `VISIONCLAW_SECURITY_PROFILE` (`:55`) is
the selector. Findings cover the forbidden dev variables (`FORBIDDEN_DEV_VARS`,
`:60-66` — a superset of ADR-2026's `SUSPECT_ENVS`, adding `DEV_AUTH_LOOPBACK`),
the `NODE_ENV=development` + `DOCKER_ENV` fingerprint, `--allow-skip-auth` in
argv, a `dev-auth` artefact (ADR-2037), report mode (ADR-2012), declared-profile
drift (ADR-2027), an unknown declared profile, and — added by **ADR-2043** — the
ADR-2003 full-disclosure flag pair.

**Why `staged` and not `live`.** Both the module and its call site are
**uncommitted**: `git status` reports `src/config/security_profile.rs` as
untracked (`??`), and `git show HEAD:src/main.rs | grep -c
assert_effective_profile_or_exit` returns `0`. A clean checkout of
`b00c28a0d766c8cf46cd00b100dab60ef2dd74a4` therefore contains neither, and
re-verifying this record from that SHA will not find the assertion. `verified_commit`
is set to that SHA per the Phase 2 convention that verification ran on the
uncommitted working tree above it; **both `verified_commit` and `verified_paths`
must be restored at the landing commit**, at which point `decision_status` can
move to `accepted` and `activation_status` to `live`.

**Not implemented.** The Decision text says a production selector defaults to
`multi-user-locked`. The code implements no implicit profile: an undeclared
deployment whose flags match no ratified profile is classified `Unnamed` and
still binds. ADR-2043 closes the highest-risk case (the full-disclosure pair)
unconditionally, but the general gap stays open and is recorded in
`docs/SECURITY-profiles.md` and the estate lead's ES-10.7.

**Provenance.** The implementation predates this remediation pass — the file's
mtime is 2026-09-05 13:10 and it has never been committed — and its author is not
established. It was found during Phase 1 diagram work (VC-09.4, VC-09.5, VC-09.6)
rather than written for it.

## Acceptance progress — 2026-09-05

**Implemented.** This record's subject now exists:
`src/config/security_profile.rs`, called from `src/main.rs` before
`HttpServer::new`/`bind`.

The gap the closeout named — "existing development-variable hygiene and
individual role/filter parsers do not jointly assert a named deployment profile"
— is closed by a single pure function,
`evaluate_effective_profile(&EnvSnapshot, BuildIdentity, today) ->
EffectiveProfile`, which joins: forbidden development variables (by presence,
including `DEV_AUTH_LOOPBACK`), the `NODE_ENV=development` + `DOCKER_ENV`
container fingerprint, `--allow-skip-auth` in argv, the dev-auth artefact
identity, **RBAC report mode** (the extension this record asked for — its
construction-time acknowledgement can otherwise enable non-enforcement), and
drift from the declared ADR-2027 profile. `EffectiveProfile` carries the
observed value of every profile flag as the boot receipt, and
`may_bind_listener()` is the decision: a production artefact must have no
findings; a development build always may.

Because the function takes an injected environment snapshot and date rather than
reading the process environment and clock, the entire matrix runs as ordinary
unit tests with no global state and no ordering hazard.

**Tests.** `cargo test --lib --no-default-features security_profile` — 29
passed, 0 failed. Missing versus zero-valued variables, report-mode construction
and date rollover, restart re-evaluation, artefact identity, argv, profile
drift, classification, and the binding decision are each covered.
The gate shares this module's acknowledgement rule (ADR-2011), so the two cannot
drift: `cargo test --lib --no-default-features rbac` — 13 passed, 0 failed.

**Receipts.** `docs/estate-closeout/2026-09-05/adr-2012-2038-security-profile.txt`.

**Remains open.** Image digest and feature closure are not bound to the receipt.
`assert_effective_profile_or_exit` is not exercised end to end (it calls
`process::exit`); only the pure evaluator it wraps is tested. Status left
`none`/`inactive`: the assertion exists but no deployment has run it.

## Verification — 2026-09-05 at b0bc275f6501aae7751b85a72ce15fe1e730e7e8

**Range note.** `bed6b617d..b0bc275f6` is `cargo fmt --all` plus the test-side
fixes that made `--all-targets` build; no production logic changed (verified by
whitespace-normalised comparison of every changed file — only rustfmt artefacts
remain). Line numbers below are re-derived positions over unchanged code.

**The reason this record was held at `proposed` no longer holds.** That posture
was chosen for one stated reason, quoted from the section above: the module and
its call site were *uncommitted*, so "a clean checkout … contains neither, and
re-verifying this record from that SHA will not find the assertion." That is
false at this commit:

- `git ls-tree HEAD src/config/security_profile.rs` returns the blob, and
  `git log --oneline -1 -- src/config/security_profile.rs` → **`ac3e12dd1`**
  (*feat(security): explicit runtime security profile + RBAC gate updates*).
- `git show HEAD:src/main.rs | grep -c assert_effective_profile_or_exit` → **2**
  (the import and the call), where the earlier check returned `0`.

`decision_status` therefore moves `proposed` → **`accepted`**, and
`verified_commit`/`verified_paths` are restored exactly as that section required.

**Citations re-derived at this commit** (the file has grown to 1263 lines since
the 1038 recorded above, and every line number in the previous section has
moved):

| Symbol | Cited above | Current |
|---|---|---|
| `assert_effective_profile_or_exit` | `:528` | **`security_profile.rs:612`** |
| call site in `main.rs` | `:873` | **`main.rs:876`** (block `:871-881`, import `:873`) |
| `HttpServer::new` | `:893` | **`main.rs:896`** |
| `.bind()` | `:1146` | **`main.rs:1177`** |
| boot receipt logged | `:879-883` | **`main.rs:882-886`** |
| `DeploymentProfile` | `:79` | **`:84`** |
| `expected_flags()` | `:120-136` | **`:125`** |
| `SECURITY_PROFILE_ENV` | `:55` | **`:55`** (unchanged) |
| `FORBIDDEN_DEV_VARS` | `:60-66` | **`:60`** |
| `may_bind_listener` | `:358` | **`:383-385`** |
| `evaluate_effective_profile` | — | **`:480`** |

The assertion runs **before the listener binds**, unconditionally, in a committed
build: `:876` precedes `HttpServer::new` (`:896`) and `.bind()` (`:1177`).
`activation_status` moves `staged` → **`live`** on that basis.

**`implementation_status` moves `complete` → `partial`, which is a downgrade, and
deliberate.** The Decision states: *"A production selector (any deployment not
explicitly opting into demo-open or single-tenant) MUST default to the
**multi-user-locked** profile."* That is **not implemented**, and the code says so
plainly at HEAD: `EffectiveProfile::classified` is an `Option<DeploymentProfile>`
rendered `<unnamed>` in the boot receipt (`:388-395`) when no ratified profile
matches, and an unnamed classification **raises no finding**. Since
`may_bind_listener()` is `!is_production_artefact() || findings.is_empty()`
(`:383-385`), a production deployment that declares nothing and lands on an
unnamed flag combination still binds. `grep -n "unwrap_or(DeploymentProfile"` →
no hit: there is no implicit profile anywhere.

The highest-risk case *is* closed, but by a different rule and a different
record: ADR-2043's unconditional full-disclosure pair check at `:544-552`, whose
comment at `:531-536` names exactly this asymmetry — "a deployment that DECLARED
one got `ProfileDrift` while a deployment that declared nothing was merely
classified `Unnamed` and bound anyway. That is backwards relative to the risk."
The general default remains open.

This also reconciles an internal contradiction: the "Acceptance progress" section
ends *"Status left `none`/`inactive`"* while the frontmatter read
`complete`/`staged`. The frontmatter is now `partial`/`live`/`accepted` and is
authoritative; the earlier prose is superseded by this section.

**Tests at this commit.** `cargo test --lib --no-default-features
security_profile` → **37 passed, 0 failed** (1230 filtered out) — the sections
above record 29; the suite has grown since. The shared acknowledgement rule with
ADR-2011's gate still holds: `cargo test --lib --no-default-features rbac` →
**14 passed, 0 failed** (recorded as 13 above).

**Still open, unchanged.** Image digest and feature closure are not bound to the
boot receipt (`BuildIdentity` is derived from `cfg!` flags, not an artefact
digest). `assert_effective_profile_or_exit` is still not exercised end to end
because it calls `process::exit`; only the pure evaluator it wraps is tested. No
deployment has run the assertion, and the shipped `docker-compose.unified.yml`
still declares no `VISIONCLAW_SECURITY_PROFILE` (ADR-2027).

## Source closeout verification — 2026-09-07

Missing intent, unnamed effective flags and release/dev-auth findings now refuse listener binding. Debug remains report-only. The default release artefact passes two pre-start exit-2 probes; its hash is in the execution evidence. Partial status remains because the original Decision requires implicit multi-user-locked selection whereas implemented migration requires explicit intent; this divergence requires owner ratification, and no deployment image/reconnect acceptance is claimed.

Verified implementation: `1ad881cab5ed786fc112f6e50db03fd587e23ec0`. Evidence: [VisionClaw execution report](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/closeout/2026-09-07-execution-visionclaw.md). The embedded-pod library suite passed 1,364 tests (six ignored); a subsequent focused three-test handshake suite also passes. Source verification does not assert deployment activation. Earlier dated observations remain historical.

## 2026-09-07 development launcher compatibility

The host restart loop confirmed that a release artefact containing `dev-auth`
is rejected before listener binding. ADR-2008 now uses an optimised
`dev-runtime` profile with debug assertions enabled for local development.
The release rejection, environment checks and production posture are unchanged.
Host runtime acceptance remains pending the operator's rebuild/restart.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 5 clauses hold, 5 differ, 0 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- An undeclared profile is refused, not turned into multi-user-locked. That is stricter than decided and still waits for the owner's ratification. (VC-RECORDS-PROPOSED-BUT-BUILT)
- The shipped compose file leaves the profile empty. (VC-PROFILE-PINS-UNCHECKED) **In part settled at `bd7b63eb2`:** Compose still passes it empty, but the production template names one and the launcher requires one.
- The boot receipt carries no image digest, source revision or feature list, and no test runs the program to that point. (VC-CHECKS-PROMISED-NOT-RUN) **In part settled on 2026-12-28:** `tests/startup_refusals.rs` runs the program to the check; the receipt is unchanged.
- A release build whose `APP_ENV` is not set starts under a declared profile, although the profile's table asks for `production`. (VC-PROFILE-PINS-UNCHECKED) **Settled on 2026-12-28:** it is refused.
- The checks are not in step with SECURITY-profiles: its table also pins `APP_ENV` and `MEMORY_CLOUD_EXCLUDE_NAMESPACES`, and neither is checked at the start. (VC-PROFILE-PINS-UNCHECKED) **Settled on 2026-12-28:** both are checked.

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- At boot the backend resolves the active profile from env as exactly one of demo-open, single-tenant, multi-user-locked (`src/config/security_profile.rs:595`)
- Log the resolved profile name and its effective flag set (`src/main.rs:868-872`, `security_profile.rs:734-764`)
- Abort non-zero on RBAC_PUBLIC_READS=1 with PUBKEY_VISIBILITY_FILTER=0, which no profile permits (`security_profile.rs:659`)
- The assertion runs before the server binds a listener (`src/main.rs:857-867`)
- Closeout extension 2026-09-04: RBAC report mode is part of the assertion, and forbidden variables set to zero are refused (`security_profile.rs`)

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`d40acfde3`.** `src/main.rs` adds one filter to the log, before the profile is checked. The check, its place before the listener opens and the variables it reads did not change. The five differences recorded on 2026-12-26 stand. The other clauses hold.
- **`530709ae7`, the class of a case leaves the log.** `main.rs` gives the log's writer one more step (`log_filter::without_case_names`), which replaces the class in the id of an elevation case. The profile and its flags are logged as before, and the assertion still comes before the server listens.
- **`7e3f4b48e`, the settings match the pins (read on 2026-12-28).** The assertion moved to just after the data directory is claimed (`main.rs`, before the listener and any store), and checks `APP_ENV` and the exclusion list as the amendment below says. `bd7b63eb2` then changed the settings that amendment describes: see the paragraph added to it. The undeclared profile being refused and the boot receipt's missing digest stand. The other clauses hold.
- **`9bb6e66ef`, the co-analysis routes (read on 2026-12-29).** `main.rs` hands the candidate store to the sync, builds the candidate routes' state only if `CO_ANALYSIS_EXPERIMENT` is on, and passes it to `api_routes::mount`; nothing else in it changed. The assertion, its place before any store is opened and the variables it reads did not change. `CO_ANALYSIS_EXPERIMENT` is not among them, because production ignores it. The differences still open stand. The other clauses hold.
- **`39ae4268d`, after the final review of co-analysis (read on 2026-12-29).** `main.rs`: the request log is made by `log_path::request_log`, which has the format of before and leaves out the candidate routes. The assertion, its place and the variables it reads did not change. The differences still open stand. The other clauses hold.
- **`a0cebbd7d`, an open question in a shared room (read on 2026-12-29).** `main.rs`: the co-analysis state is given the list of live rooms, and the rooms are given the rule for who may be told of a question; with the experiment off, or in production, both are absent. The assertion, its place and the variables it reads did not change. The differences still open stand. The other clauses hold.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-10-19, `b4a175412`.** The Decision's implicit `multi-user-locked` default is still not implemented and none is added: an undeclared production deployment is instead refused (`MissingDeclaredProfile`, `:596`), which is stricter than the Decision and is the divergence already awaiting owner ratification.
- **2026-12-20, `94038d579`.** The audit's defect stands: `scripts/launch.sh` (prod pre-flight in `load_env_config`, after the required-settings loop) and the env templates never require `VISIONCLAW_SECURITY_PROFILE`, so a production `up` can start a release binary that then exits 2 at this record's assertion. A fix (refuse an empty or unknown profile; declare the variable in each template; a shell test) was written and withdrawn on 2026-12-20 under the owner's standing rule that launch scripts and build configuration are not changed in an estate sprint; it is handed to the owner as a patch.
- **2026-12-23, `753963027`.** The assertion now reads seven flags, and one may accept several values (ADR-2245). An unset or unlisted value is still refused; two new tests cover it.

**Earlier wording.** This entry replaced 53 sections on 2026-12-26; 28 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2038-boot-time-profile-assertion.md`; a pointer elsewhere in this record to a re-verification means that text.

## Amendment — 2026-12-28: every pin of the profile table is checked, before anything is opened

A declared profile now needs `APP_ENV` to be exactly `production`, the value `main` reads, and an
exclusion list for the memory cloud that leaves out `personal-context` (a blank value keeps the
default, which does). Neither plays a part in classification, since every profile pins both alike.
The assertion moved from after the actors to just after the data directory is claimed, so a refused
start opens no store. Its input is the environment alone, so what it refuses is what it refused before,
with those two pins added.

The shipped compose file and `env.production.template` set neither a profile nor `APP_ENV`, so a
production start from them is refused, as it already was for the missing profile. A deployment that
declares a profile has to set `APP_ENV=production` as well. That also turns on the CORS lockdown of
`main.rs`. Compose and the templates are the owner's to change.

**Changed the same day (`bd7b63eb2`, approved by the owner on 2026-12-28).** The Compose production
service sets `APP_ENV=production`. `env.production.template` sets it too and names
`multi-user-locked` with that profile's flags; the owner's public key is left empty, to be filled in
before the first start. Compose still passes the profile through with no default, and
`scripts/launch.sh` refuses production `up` or `restart` unless it names a known one.
