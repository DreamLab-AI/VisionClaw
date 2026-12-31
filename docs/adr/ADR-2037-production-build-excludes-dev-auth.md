---
id: ADR-2037
title: "Production release images are built without the dev-auth cargo feature, asserted in CI"
date: 2026-08-31
decision_status: proposed
implementation_status: partial
activation_status: staged
supersedes: []
superseded_by: []
verified_commit: 64a82b3018ad204d9bd535422be72c2027fdc0d7
verified_paths: [src/config/security_profile.rs, src/main.rs, .github/workflows/ci.yml, Dockerfile.production]
owner: jjohare
review_trigger: any change to the production Dockerfile build line, the dev-auth feature gates, or enforce_release_env_hygiene
repo: visionclaw
domain: SECURITY-profiles
---

# ADR-2037 — Production release images are built without the dev-auth cargo feature, asserted in CI

## Context

`src/main.rs:169` `enforce_release_env_hygiene()` is a no-op stub under
`#[cfg(any(debug_assertions, feature="dev-auth"))]`; the real boot-abort only compiles when
neither holds. ADR-2012's `Bearer dev-session-token` fence is likewise dev-auth-gated. ADR-2008
records the DEV image building `cargo build --release --features gpu,dev-auth` — a `--release`
binary that nonetheless carries the hygiene abort stubbed out AND the bypass fence's compile-time
gate open. No record currently forbids promoting such a dev-auth-featured release binary to
production, so a mis-targeted pipeline could ship stubbed hardening silently.

## Decision

Production and release images MUST be compiled without the `dev-auth` cargo feature; the release
build line carries only production features (e.g. `--features gpu`), never `dev-auth`. A CI or
image-build assertion MUST verify the shipped binary contains neither the
`enforce_release_env_hygiene` no-op stub nor the dev-session-token bypass fence — via a build-time
symbol/feature check on the emitted binary, or a boot self-test proving the hygiene abort is the
real (non-stub) implementation. A release artefact that fails this assertion fails the build; it is
never published. The dev image is exempt and retains `dev-auth` for local work.

## Consequences

- The dev image stays as-is; local development keeps the auth shortcut and the stubbed hygiene.
- The release pipeline gains a gate: a mis-built binary (dev-auth leaked into a release image)
  fails CI rather than silently shipping with the boot-abort stubbed and the bypass gate open.
- Closes the promotion gap between ADR-2008 (dev image recompiles) and ADR-2012 / ADR-2026
  (fences and boot-abort that only bite when dev-auth is absent) — those defences now have a
  build-time guarantee that release binaries actually compile them in.
- Cost: the release pipeline must add and maintain the assertion; a feature-set change to the
  production build line now requires updating this gate in lockstep.

## Verification

None yet — this record is `proposed` / `implementation_status: none`. Implementation lands the CI
or image-build assertion (symbol/feature check or boot self-test) and, once green, updates
`verified_commit` and `verified_paths` to the build config and check that were inspected.
Cross-ref ADR-2008 (dev image recompiles), ADR-2012 (dev bypass triple-gated), ADR-2026
(fail-closed boot-abort). Governing doc: `docs/SECURITY-profiles.md`.

## Closeout extension — 2026-09-04

CP-01/04/06/08. Owner remains jjohare with release/authentication maintainers. Proposed/none/inactive remains appropriate for the shipped-image assertion. Current production build commands/default features omit dev-auth, but that is not a verified emitted-binary guarantee. The isolated matrix confirms that a non-debug build with dev-auth retains the bypass and no-op hygiene.

**Acceptance condition:** Bind image digest, source, feature closure and effective profile to a receipt. Test production rejection before listener bind, including forbidden variables set to zero, and prevent promotion of a dev-auth artefact. Exercise full REST and WebSocket paths, report-mode interaction, network reachability and sentinel attribution separately from helper parsing. Preserve the distinction between the peer-agnostic full bypass and loopback dev-token mechanism. Reopen on build features, boot sequencing, bypass branches or profile policy. See the [review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/role-authority.md#development-bypass-and-release-identity), [reproducer](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/dev-auth-probe.py) and [receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/dev-auth-probe.json). No full image, listener, HTTP or headset execution ran.

## Acceptance progress — 2026-09-05

**Implemented.** `src/config/security_profile.rs` + the call site in
`src/main.rs`. The acceptance item "test production rejection **before listener
bind**, including forbidden variables set to zero, and prevent promotion of a
dev-auth artefact" is implemented as far as it can be without a build pipeline.

`BuildIdentity::current()` captures `cfg!(debug_assertions)` and
`cfg!(feature = "dev-auth")`; `is_production_artefact()` is true only for a
release build without dev-auth. A release build carrying dev-auth raises
`DevAuthFeatureInArtefact` — such a binary retains the loopback dev-token branch
and must never be promoted. `assert_effective_profile_or_exit` runs immediately
before `HttpServer::new`/`bind` and exits 2 on any finding in a production
artefact, so a mis-promoted image never accepts a request. The peer-agnostic
full bypass (ADR-2039) and the loopback dev-token mechanism remain distinct: the
forbidden-variable set names `VISIONCLAW_DEV_MODE` and `DEV_AUTH_LOOPBACK`
separately.

**Tests.** `cargo test --lib --no-default-features security_profile` — 29
passed, 0 failed, including: a release dev-auth artefact reported; a debug
dev-auth build *not* reported (it is not a promotion candidate); a production
artefact with findings refusing to bind; a development build with the same
findings binding; and the forbidden-variable matrix at `0`, `""` and `1`.

**Receipts.** `docs/estate-closeout/2026-09-05/adr-2012-2038-security-profile.txt`.

**Remains open.** Image digest, source and feature closure are still not bound
to a receipt — that needs a CI step this pass cannot add. Full REST and
WebSocket paths, network reachability and sentinel attribution are unexercised.
No image or listener ran. `implementation_status` is left `none`/`inactive`:
the boot check exists, but the shipped-image assertion this record is about is
not evidenced.

## Executable implementation progress — 2026-09-07

Decision remains proposed; this audit does not ratify image-promotion policy.
Implementation is now partial/staged rather than none: the non-debug pre-bind
profile guard rejects release/dev-auth findings, and the existing CI feature gate
checks production build posture. A default-feature release artefact was actually
built; its hash and two exit-2 forbidden-variable probes are recorded in the
[execution report](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/closeout/2026-09-07-execution-visionclaw.md).
Both probes were repeated with a fully matching explicit profile, so profile drift
is not their refusal reason. The tested artefact predates later storage work.
No claim is made that every produced Docker image has the tested feature closure
or that a deployed image has passed authenticated negative-route probes.

## Disposition — 2026-10-02

- **Suitability:** fits
- **Priority:** P1 — this cycle (Track C item 10, CY-C fresh-host bring-up)
- **Owner decision 2026-10-02, Q1:** the Trust residential runs the **prod profile**, not the dev profile with dev mode off. This record is therefore the only build-time guarantee that Trust hardware carries no auth bypass. There is no dev-mode fallback: the headset's writes sign NIP-98, which works behind the prod nginx since `e7e6b61d8` (owner decision 2026-10-02, Q3).
- **Why:** The source half holds at `95e98ab12`. Both `cargo build --release` lines in `Dockerfile.production` (`:101`, `:164`) use default features: `gpu, ontology, persistence-oxigraph, solid-pod-embed` (`Cargo.toml:254`), with no `dev-auth`. The blocking `dev-auth-release-gate` job is at `.github/workflows/ci.yml:143`. `scripts/launch.sh:165` refuses a `.env.prod` that defines `VISIONCLAW_DEV_MODE`, `SETTINGS_AUTH_BYPASS` or `ALLOW_INSECURE_DEFAULTS`. One clause is open, the one the 2026-09-05 progress note names: no receipt binds an image digest to its feature closure.
- **Next:** During the CY-C fresh-host bring-up, record in one receipt the production image digest, its feature closure and the two exit-2 forbidden-variable probes. The record is then ready to accept. The prod-profile requirements for that host are listed in `docs/TODO-unified.md` ("CY-C: what a fresh Trust host needs on the prod profile").

**Governed changes since `a32abac57`:** `.github/workflows/ci.yml` adds the `prod_ingress` target to the hermetic integration-contract step (host ADR-2119). The `dev-auth-release-gate` job is untouched. In the same commit `scripts/launch.sh` (`:195`) also refuses `DEV_AUTH_LOOPBACK` in `.env.prod`, so its list now matches the release binary's four `FORBIDDEN_DEV_VARS`, in LAN and tunnel ingress alike.

**Decision unaffected.** `verified_commit` moved to `920401379`.

## Scoped source review — 2026-11-14

Reviewed the governed-path delta through `a6d05ed1a8d090e290944ebb8a9c122c7f59ef8c`. The only governed delta removes the CI push-to-main trigger; pull-request and workflow_dispatch definitions remain. The dev-auth-release-gate job is unchanged at `.github/workflows/ci.yml:162`, as are production Dockerfiles and release hygiene code. Repository Actions are currently disabled, so the presence of the job is not evidence that it runs. The binary/image acceptance boundary and proposed/partial/staged status remain.

## Scoped source review — 2026-11-15

Reviewed the governed-path delta through `d1d3fa0d5a70ecf366ccbce6681944a4cce5988d`. `.github/workflows/ci.yml` (`d1d3fa0d5`) gates only the advisory `client-quality` job to `workflow_dispatch` (`:254`). `dev-auth-release-gate` (`:162`) is byte-identical, still blocking, and still fires on pull requests; it passed on VisionClaw #44. Production Dockerfiles and release hygiene code are unchanged. The binary/image acceptance boundary and proposed/partial/staged status remain.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 3 clauses hold, 2 differ, 1 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- No build step inspects the binary. The hosted check reads Dockerfiles and scripts only (ADR-2086); the tests of a release build are run by hand. (VC-CHECKS-PROMISED-NOT-RUN) **In part settled on 2026-12-28:** `scripts/gpu-physics-gate.sh` runs the start-up tests of a release build, and a test the hosted run already has reads the manifest for a default feature or release profile that would compile the shortcuts in. No build step inspects the image's binary.
- So a wrong binary could be built and published. It would refuse to serve (`security_profile.rs:627`, `:764`). (VC-CHECKS-PROMISED-NOT-RUN)

The decision is not changed by this note. The ids are rows of the open-work register.

**Not shown**

- Acceptance condition of 2026-09-04: bind image digest, source, feature closure and effective profile to a receipt; exercise REST and WebSocket paths

**Holds**

- Production and release images are compiled without the dev-auth feature; the build line carries only production features (`Cargo.toml:262`, `Dockerfile.production:126`)
- In a build without dev-auth or debug assertions the real hygiene abort is compiled in and runs first (`src/main.rs:103-146`, `src/utils/auth.rs:309`)
- The dev image is exempt and keeps dev-auth (`scripts/rust-backend-wrapper.sh:42`, `Cargo.toml:309`)

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`d40acfde3`.** `src/main.rs` adds one filter to the log and nothing else. The `dev-auth` feature and the real check in a build without it did not change. The two differences recorded on 2026-12-26 (no build step inspects the binary) stand. The other clauses hold as recorded.
- **`530709ae7`, the class of a case leaves the log.** `main.rs` gives the log's writer one more step (`log_filter::without_case_names`), which replaces the class in the id of an elevation case. No feature is added or read.
- **`7e3f4b48e`, the release check and the production image (read on 2026-12-28).** The hosted check no longer reads `scripts/prod-entrypoint.sh`, which is deleted, and now refuses the development wrapper in `production-startup.sh` as well as in `Dockerfile.production`. The image lost its separate kernel stage; both its build lines are `cargo build --release` with default features, and `Cargo.toml`'s defaults do not include `dev-auth`. The difference about inspecting the built binary stands. The other clauses hold.
- **`1e86061f1`, the production image no longer copies `schema/` (read 2026-12-28).** The directory left git in September, so an image could not be built from a clean checkout. Found by reading; no image was built here. The build lines, their features and the entry point are unchanged. The clauses hold as before.
- **`bbd899c64`, one more crate in the CPU test list (read on 2026-12-28).** `.github/workflows/ci.yml` adds `-p visionclaw-candidate` to `CPU_CRATES`. The `dev-auth-release-gate` job, the build lines and their features are untouched; it is the only change in the listed files since the last check. The clauses hold as before.
- **`9bb6e66ef`, the co-analysis routes (read on 2026-12-29).** `main.rs` hands the candidate store to the sync, builds the candidate routes' state only if `CO_ANALYSIS_EXPERIMENT` is on, and passes it to `api_routes::mount`; nothing else in it changed. The `dev-auth` feature and the release checks are untouched. The difference about inspecting the built binary stands. The other clauses hold.
- **`39ae4268d`, after the final review of co-analysis (read on 2026-12-29).** `main.rs`: the request log is made by `log_path::request_log`, which has the format of before and leaves out the candidate routes. The `dev-auth` feature and the release checks are untouched. The difference about inspecting the built binary stands. The other clauses hold.
- **`a0cebbd7d`, an open question in a shared room (read on 2026-12-29).** `main.rs`: the co-analysis state is given the list of live rooms, and the rooms are given the rule for who may be told of a question; with the experiment off, or in production, both are absent. The `dev-auth` feature and the release checks are untouched. The difference about inspecting the built binary stands. The other clauses hold.
- **`64a82b301`, one comment in the CI file (read on 2026-12-31).** `.github/workflows/ci.yml` changed only the comment above the client's
  Vitest step. The `dev-auth-release-gate` job, the build lines and their features are untouched. The clauses hold as before.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-10-19, `b4a175412`.** The open clause is unchanged: no receipt binds an image digest to its feature closure.

**Earlier wording.** This entry replaced 54 sections on 2026-12-26; 28 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2037-production-build-excludes-dev-auth.md`; a pointer elsewhere in this record to a re-verification means that text.
