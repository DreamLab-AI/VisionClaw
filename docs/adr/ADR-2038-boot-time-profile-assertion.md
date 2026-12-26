---
id: ADR-2038
title: "Boot-time deployment-profile assertion with illegal-combination abort"
date: 2026-08-31
decision_status: accepted
implementation_status: partial
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 530709ae76e8990342f58e0067a5c5d7692399cc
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

## Re-verification — 2026-09-21 at 997440cd0717d4c5f9341369571fc69fcf5a38d6

**Governed change since `1ad881cab`:** `src/main.rs` only, +11/-5 — the
panic-hook payload downcast. `src/config/security_profile.rs` is unchanged.

**Decision unaffected.** The assertion still runs before the listener binds:
`assert_effective_profile_or_exit(...)` is at `src/main.rs:918`, inside the
ADR-2038 block opened at `:904`, and `.bind(&bind_address)?` is at `:1219`.

**Citation note.** This record's `main.rs` citations predate several intervening
commits as well as the six-line shift from the panic-hook edit; the anchors
above are re-derived at HEAD and supersede the `873 / 876 / 879-883 / 882-886 /
896 / 1177` line numbers in the older sections. `verified_commit` moved to the
CI-repair commit.

## Re-verification — 2026-09-22 at a32abac57f3a7cfe66ab68ea1b0faca013c0d6b2

**Governed changes since `997440cd0`:** `src/main.rs` changed only at the sync-service construction (ADR-2114 `CorpusSource`).

**Decision unaffected.** The boot-time profile assertion and its illegal-combination abort are not on the changed lines. `verified_commit` moved to the CI-repair commit.

## Re-verification — 2026-10-03 at 780eb3edb788c9cb568d5756689a3c8455db79b7

`780eb3edb` (W8v, VisionClaw's own K_broker) inserts eight lines at `src/main.rs:195-202`: `visionclaw-server mint-nostr-key --out <path>` is dispatched first and exits. That path loads no `.env`, reads no environment, binds no listener, and rejects every argument other than `--out`/`--help` with exit 2, so `--allow-skip-auth` cannot ride along. Every path that serves still runs `enforce_release_env_hygiene()` (now `:209`) and `assert_effective_profile_or_exit` (now `:931`) before `HttpServer::new` (`:951`) and `.bind()` (`:1232`). Every `main.rs` citation after `:195` in this record moves down by eight lines. The assertion is still unconditional on every path that binds. The mint path never reaches a bind, so it needs no profile. `security_profile.rs` is unchanged. The decision holds.

## Re-verification — 2026-10-07 at ed5644d03 (live memory cloud, ADR-2133)

**Governed change:** `src/main.rs` builds one shared `MemoryCloudService` before `HttpServer::new` (+7 lines after line 884), adds it as app data (+1 near line 1067) and registers `configure_memory_cloud_routes` under the `/api` scope (+4 after line 1191); later line citations shift by up to +12. No boot assertion, env-hygiene check, profile evaluation, feature gate or bind call changes. **Decision unaffected.** The boot-time profile assertion and its position before the listener binds are unchanged. `verified_commit` moved to `ed5644d03`. Source reading of the diff (`git diff 20499efc6..ed5644d03` on the governed paths) plus `cargo check --lib --bins` and `cargo test --lib -- auth rbac memory_cloud` (62 + 5 pass) at the landing commit.

## Re-verification — 2026-10-07 at b43a2a1e6 (memory-cloud security review)

**Governed change:** `src/main.rs` gains a shared `memory_cloud_query_limit` (+4 lines after line 890) and passes it to `configure_memory_cloud_routes(..)` (+2 lines near line 1206); later citations shift by up to +6. Current anchors: `assert_effective_profile_or_exit` call `:942` (block `:937-947`), `HttpServer::new` `:962`, `.bind()` `:1250`. The profile assertion still runs before `HttpServer::new` and `.bind()`; SECURITY-profiles invariant 6 now cites the current lines. The decision holds.

## Re-verification — 2026-10-07 (clippy sweep)

At f6a502e47, the `chore/clippy-sweep` branch (194ea20f0..f6a502e47) changes the governed paths for lint only: `src/main.rs`: `io::Error::new(Other, ..)` becomes `io::Error::other(..)`; a `let app = ..; app` binding inlined. No decision-relevant behaviour changed. `cargo test --workspace --tests`: 3239 passed, 0 failed, 83 ignored (3260 at 194ea20f0; the 21 removed tests covered deleted dead modules outside this record). **Still holds.**

## Re-verification — 2026-10-07 at 3b3ee7779 (clippy sweep, round 2)

`chore/clippy-sweep` (merged with main at c025c1694) changes this record's governed paths only as follows:

- `src/main.rs`: removes the unread `PreReadSocketSettings` construction and its `app_data` registration, and drops dead constructor arguments to `OntologyQueryService` / `OntologyMutationService` (plus earlier lint-only edits since the recorded commit).

None of these changes touches the decision this record makes. Every deletion had no caller in any build (debug, release, `--features redis`). `cargo clippy --workspace --all-targets -- -D warnings` is clean in debug and release; `cargo test --workspace --tests` on the merged tree: 3242 passed, 0 failed, 83 ignored. **Still holds.**

## Re-verification — 2026-10-07 at 6e89f6adb (fix/broadcast-timer merge)

`src/main.rs` gains one line, the `on_connect` hook (`:1234`), and it comes after the assertion. `assert_effective_profile_or_exit` still runs at `:927`, before `HttpServer::new` (`:947`) and `.bind()` (`:1235`), so an unsupported posture still aborts before any listener binds. `src/config/security_profile.rs` is unchanged. **Still holds.** Checked by reading `git diff <previous verified_commit> 6e89f6adb` over this record's governed paths; the test suites were not re-run for this stamp.

## Re-verification — 2026-10-08 at bb76e75bd (fix/startup-errors)

`src/main.rs` changes in two hunks only: the RAGFlow start-up match (`:425-446`; an unset `RAGFLOW_API_KEY` is `RAGFlowError::NotConfigured`, logged as one WARN at `:431`, and the service stays `None`) and Step 1 of the data orchestration (`:605-627`; `FileService::initialize_local_storage` takes the corpus source and skips the GitHub markdown mirror for a local corpus, `:606`). Nothing touches release-build dev-auth exclusion (`enforce_release_env_hygiene`, `:117-169`, called at `:209` before any other start-up work; dev-auth cfg gate at `:293`), the boot profile assertion (`assert_effective_profile_or_exit`, `:934-944`, still before the listener binds) or fail-closed behaviour: no line added or removed in `main.rs` reads a security flag, and an absent RAGFlow key leaves chat off, which widens nothing. The assertion still runs after all services start and before `HttpServer::new`, and its abort path is unchanged. Decision holds.

## Re-checked at b4a175412 (2026-10-19)

Governed diff `bb76e75bd..b4a175412` touches `security_profile.rs` (doc-comment renames only) and `main.rs` (telemetry log guard, `semantic_service` app data); no boot-assertion line changed. **Holds, status stays `partial`.** Fresh anchors (source reading; tests not re-run): `SECURITY_PROFILE_ENV` `security_profile.rs:54`, `FORBIDDEN_DEV_VARS` `:59`, `DeploymentProfile` `:83`, `expected_flags` `:124`, findings `MissingDeclaredProfile` `:295`, `UnnamedEffectiveProfile` `:297`, `FullDisclosureFlagPair` `:304`, `may_bind_listener` `:388`, `evaluate_effective_profile` `:485` (full-disclosure rule `:545-556`, drift `:559-579`, missing-declaration and unnamed findings `:596-600`), `assert_effective_profile_or_exit` `:624` with `process::exit(2)` `:654`. `main.rs`: block `:937-955`, call `:950`, receipt logged `:956-960`, `HttpServer::new` `:970`, `.bind()` `:1259`. The Decision's implicit `multi-user-locked` default is still not implemented and none is added: an undeclared production deployment is instead refused (`MissingDeclaredProfile`, `:596`), which is stricter than the Decision and is the divergence already awaiting owner ratification. `docs/SECURITY-profiles.md` anchors (`main.rs`, `rbac_gate.rs`, `docker-compose.unified.yml`, `security_profile.rs`) were stale and have been refreshed in the same change.

Re-verified 2026-10-30 at c75004696: `src/main.rs` only gains the Jev client (`visionclaw_jev::hub::global()`, `.with_jev`, `configure_jev_routes` under the same authenticated `/api` scope; `src/handlers/jev_handler.rs` takes `AuthenticatedUser`). The boot-time profile assertion is untouched. Anchors at HEAD: `enforce_release_env_hygiene` real body `src/main.rs:118`, dev stub `:169`, call `:209`; `assert_effective_profile_or_exit` call `:952` (import `:949`), `HttpServer::new` `:972`, `.bind` `:1264`, so the assertion still runs before the listener binds. These supersede the older `main.rs` line numbers in this record. The decision holds.

## Re-verification — 2026-11-04 (`5c94c3cbd`)

Re-verified after merging feat/splats (ADR-2170, Gaussian splat scenes). The governed-path changes since `c75004696` are additive: `src/main.rs`: the splat store opened once at boot (fails open, test-covered) plus its `app_data` and `/api/splats` routes; no auth, RBAC, profile or env-hygiene code changed. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1823 passed, 1 failed (`nip98_proxy_tests::prod_lan_headset_wss_authenticate_validates_through_nginx`, which reads only `nginx.*.conf` and `auth.rs`, neither touched; it fails identically at `d74b25143`); `xr-client/rust` 699 passed; XR GUT 595 of 598 passing (3 pending pixel tests); vitest 1593 passed. Re-run: `git diff c75004696..5c94c3cbd -- <governed path>`.

Governed-path change since the last stamp (server consolidation, 2026-11-06, `923feef34..b5200feb4`): `src/main.rs` builds the `/api/graph-export` handler once before `HttpServer::new` and sweeps expired shares at start-up. The security-profile boot checks are untouched. **Decision unaffected.** Re-run: `git diff 923feef34..b5200feb4 -- <verified_paths>`.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path change since `b5200feb4`: `src/main.rs` (`57ba04beb`, `f284c2953`, both 2026-11-07, Whelk merge `67de9bd98`): the background sync is handed `app_state.ontology_inference_engine` (`:494`), the ontology-agent services reuse that engine instead of building a fresh `WhelkInferenceEngine` (`:534`), and the query service gains `.with_view_reasoner(app_state.ontology_view_reasoner)` (`:543`, ADR-2184 Q1). Net +1 line after `:543`; nothing before it moves. The boot assertion is untouched; current anchors: `assert_effective_profile_or_exit` imported `src/main.rs:959`, called `:962`, before `HttpServer::new` (`:1005`) and `.bind()` (`:1303`); boot receipt `:968-972`. `security_profile.rs` is unchanged. **Decision and `partial` status unaffected.** Re-run: `git diff b5200feb4..7bd25427e -- src/config/security_profile.rs src/main.rs`. Checked by reading that diff and the anchors at HEAD; no test was re-run for this stamp.

## Re-verification — 2026-11-16 (periodic Oxigraph checkpoint)

Governed-path change on branch `feat/store-backup-and-restore` (ADR-2103): `src/main.rs` loses the one-shot `ONTOLOGY_BACKUP_DIR` boot checkpoint block and gains a `ontology_checkpoint::spawn` call and a shutdown await; net 14 fewer lines at the block (about `:753`), so nothing before it moves, plus four lines after `server.await`. Anchors now: `init_solid_state().await` `:906`, `spawn_boot_pull` `:913`, `assert_effective_profile_or_exit` import `:945` and call `:948`, `HttpServer::new` `:991`, `.bind()` `:1289`. The file's net change is 10 fewer lines (13 added, 23 removed: 14 fewer at the block, 4 more after `server.await`). Everything before the block (hygiene call `:209`) is unchanged; the owner-less refusal sits after it and moved up by 14 (`RBAC_ALLOW_OWNERLESS_ENV` import `:782` to `:768`). The boot assertion still runs before `HttpServer::new` and `.bind()`. The decision holds. Checked by reading the diff; `cargo test -p visionclaw-backup` and the server's `services::ontology_checkpoint` and `services::data_reconciliation` tests pass. `verified_commit` is bumped on that basis.

## Re-verification — 2026-11-21 (`745a46f12`)

Governed-path change since `5db8ccf30`: `src/main.rs` drops the unused `EventBus` it handed to `PhysicsService::new` (CD-F1); nothing in this record's boot, profile or auth path moved. Re-run: `git diff 5db8ccf30..745a46f12 -- <verified_paths>`. **Decision unaffected.**

## Re-verification — 2026-12-20 (`94038d579`)

Not re-stamped (no governed path changed). The audit's defect stands: `scripts/launch.sh` (prod pre-flight in `load_env_config`, after the required-settings loop) and the env templates never require `VISIONCLAW_SECURITY_PROFILE`, so a production `up` can start a release binary that then exits 2 at this record's assertion. A fix (refuse an empty or unknown profile; declare the variable in each template; a shell test) was written and withdrawn on 2026-12-20 under the owner's standing rule that launch scripts and build configuration are not changed in an estate sprint; it is handed to the owner as a patch. `implementation_status: partial` stands.

## Re-verification — 2026-12-20 (`6a498d9a7`)

`src/main.rs` changed only in how the briefing service's Management API client is built: with `MANAGEMENT_API_HOST` unset it is an explicit disabled client instead of one aimed at the retired `agentic-workstation` host (`6a498d9a7`). The security-profile, dev-mode and boot-assertion code this record governs is untouched. **Decision unaffected.** The production pre-flight defect recorded in the 2026-12-20 note above is still open; this stamp covers only the governed-path change.

## Re-verification — 2026-12-20 (`aafb185d2`)

Governed change in `4c772288d..aafb185d2` (branch `fix/golden-thread-2026-12-20`, ADR-2233): `src/main.rs` adds one start-up check after the effective-profile assertion (`signed_decision::startup_check_or_exit`: an unknown approver-roster label, a malformed entry, or agent-only sign-off turned on in production without its acknowledgement exits 2; otherwise one log line when agent-only sign-off is enabled) and one request-timeout override for `/api/broker/headset-signer/pairings` (110 s). The profile assertion is unchanged and still runs first; the new check is an additional refusal after it. The decision holds.

## Re-verification — 2026-12-20 (`91313d934`)

Governed change in `51982453a..91313d934` (branch `fix/golden-thread-2026-12-20`):

- `src/main.rs` changed only by a three-line comment in `91313d934` (the nostrconnect start and status routes keep the 30 s default timeout).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`4c284ab5f`)

Governed change in `11043e11f..4c284ab5f` (branch `fix/golden-thread-2026-12-20`):

- `src/main.rs` (`c1a28e949`): `signed_decision::startup_check_or_exit` (the approver-roster and agent-only sign-off check) moved from after the application state to straight after environment validation and logging, so a refused start touches no store or device; `tests/startup_refusals.rs` runs the binary to show it. Nothing else in the file changed. The ADR-2038 profile assertion itself still runs where it did, before the listener binds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`2d60c56ee`)

Governed change in `628fd90ac..2d60c56ee` (branch `fix/golden-thread-2026-12-20`, fixes after an independent review; ADR-2233 note of the same date):

- `src/config/security_profile.rs` (`df0b05275`): `determine_production` and its test are added beside the assertion; `evaluate_effective_profile`, its findings and `assert_effective_profile_or_exit` are unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `2d60c56ee..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `src/main.rs`: the briefing service, the bead publisher and their route registration are gone (ADR-2085), and one comment changed.

The security profile, the boot assertions and the flag handling are untouched. The decision holds.

## Re-verification — 2026-12-22

Governed change on branch `feat/revive-and-archive-2026-12-21`, up to `0e5a7247f`: `src/main.rs` no longer lists the `/api` routes: the same registrations, in the same order and inside the same `PublicDemoGuard` and `RbacGate`, are in `src/api_routes.rs`, less the two MCP relay routes, which are deleted. It also reads the XR room settings (`PresenceRoomSettings::from_env`) when it builds the presence state. The profile assertion runs where it did, before any of this. **The decision holds**. Checked by reading the diff; the server library tests at the same code pass except the 35 that need a GPU here and two caused by the build directory, which pass outside it.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `ed35652a5..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `src/main.rs`: the `/api` route table moved to `src/api_routes.rs` unchanged except that the retired briefing routes are gone, and presence rooms take their settings from the environment. The start-up checks, security headers and gate order are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-22 (`bf02b0977`)

`src/main.rs` gains the `SignedBody` middleware, innermost on the application (ADR-2002, 2026-12-22), and the routes outside `/api` move from it to `api_routes::configure_root` without change. The profile assertion still runs before the listener binds. The decision holds.

## Re-verification — 2026-12-22 (`e2d81189c`)

`main.rs`: a lock on the data directory is taken after the profile and decision-settings checks, and the route table is mounted with one call. The checks this record governs, and their order, are unchanged. The decision holds. Checked by reading the diff; the server library tests pass except the 35 that need a GPU or freshly compiled kernels here.

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `5b27585e1..fc5075037`:

- `src/config/security_profile.rs`: formatting only; comments only.
- `src/main.rs`: the socket branch's change, which its own note in this record describes; the merge altered nothing in it.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verification — 2026-12-22 (`24013ddff`)

The pod, socket and command changes of `fix/socket-followups-2026-12-22` are merged with the published main. Governed changes:

- `src/main.rs`: start-up claims the pod store as well as the data directory, and the binary has two commands, `fold-respelt-keys` and `root-access-rule`, which run before the server starts and only print unless given `--apply`; any other first word that is not a flag is refused with exit code 2. The assertion runs, as before, before a server starts; the commands do not serve and do not reach it.

**Not checked clause by clause** (corrected 2026-12-26). At this commit the server library's tests gave 2273 passed and 35 failed, the tests that need a GPU and fail by the same name before this work.

## Re-verification — 2026-12-23 (`2a820b9ce`)

Governed changes in `c108c4b97..2a820b9ce`, branch `revamp/server-truth`: `src/main.rs` no longer loads an ontology graph that it threw away, and no longer registers `SemanticService`. The profile assertion still runs before the listener binds. **The decision holds.**

## Re-verification — 2026-12-23 (`22ae8dbfa`, presence)

Governed change on branch `revamp/presence`: `src/main.rs` gives the presence rooms' admission the role store the server already opened (ADR-2236): one argument, after every check this record describes. The profile assertion still runs before the listener binds.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff against the Decision; no headset or live server was used.

## Re-verified 2026-12-23 (`753963027`, access follows the stored role)

The assertion now reads seven flags, and one may accept several values (ADR-2245). An unset or unlisted value is still refused; two new tests cover it.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-23 (`22ae8dbfa`, presence)

Governed change on branch `revamp/presence`: `src/main.rs` gives the presence rooms' admission the role store the server already opened (ADR-2236): one argument, after every check this record describes. The profile assertion still runs before the listener binds.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff against the Decision; no headset or live server was used.

## Re-verified 2026-12-23 (`6581f3852`, withdrawn features)

The features withdrawn by ADR-2247 left these paths, and `revamp/land` was merged. What this decision relies on is still there; this branch only deletes in these files.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server, GPU and client suites pass.

## Re-verified 2026-12-23 (`ac6e13bec`, presence and the access rules together)

`main.rs` passes the role store to the presence rooms' admission rule, one added argument (ADR-2236). The profile check and its place in the start are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading both sides' diffs in the merged tree; the server workspace tests gave 4,674 passed, 0 failed, 162 ignored.

## Re-verified 2026-12-24 (`ec0f1129d`, ADR-2260)

`main.rs` gives the presence rooms a way to ask who may see a node: one more field where their state is built. The profile is resolved and asserted where it was, before the listener is bound.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server's library tests gave 2,293 passed, 0 failed, 43 ignored, with `desk_presence` (11), `speech_socket_auth` (58) and `xr_room_admission` (14) all passing.

## Re-verified 2026-12-24 (`49df75006`, a node keeps its number across a reload)

A node keeps its number when the graph is loaded again (ADR-2252, point 15), and the ontology constraints are mapped with the same numbers. Nothing this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`21c4d32b0`, the mirror follows the corpus)

`src/main.rs`: the sync service is told where the markdown mirror lies (ADR-2040). No profile, authentication, check or order of start-up changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`c21bd6c74`, a stop in time)

Point 2 amended; the cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`e6e9cdf85`, the signature setting is strict)

The first start-up check refuses the same variables as the profile check. The cited code holds.

## Re-verified 2026-12-24 (`29dd105c5`, the layout is saved first at a stop)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`b4b11d808`, the second candidate)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`d991cd45b`, shares and the mirror follow the corpus)

`src/main.rs` builds the sync service through `GitHubSyncService::for_server`, which gives it the same markdown mirror as before. No flag, profile, authentication, check or order of start-up changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`ed004f546`, links to hidden pages, shares judged by identity)

`src/main.rs` removes an expired share together with the record of its pages. Nothing about start-up, profiles or access changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`bcca246df`, third candidate)

Merging #148, #150, #151 and #154 onto main changes the files this record cites only as those reviewed pull requests do.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`cde8366c5`, reading the environment)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`bafa13cc0`, unreadable settings are named by their place)

The .env reader, two argument checks and the help of the vault commands changed; no setting has another meaning.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`7b935acf5`, ADR-2267)

`src/main.rs` no longer builds `OntologyMutationService`, and step 2 of the start-up load no longer seeds the graph from the markdown mirror. No environment check, profile, authentication or bind step changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`86e89e892`, ADR-2267 merged with main)

The merge joins two sides that were each verified above. In `src/main.rs` this branch removes the graph seed from the mirror and `OntologyMutationService`; main tells the sync service where the mirror lies. The boot assertion is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`790974b74`, server-tidy with the fifth candidate)

`main.rs`: the start-up seed from the markdown mirror and the service nothing called are gone; the server still says it is degraded if its store cannot be read. The assertion at start-up is as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff to main.

## Re-verified 2026-12-24 (`09f5893dc`, Survive a missing card, and remove what nothing filled or proved)

Asking the driver for a card returned a panic where there is none; it is an error now, so the server goes on running. The layout stands still without a card: there is no CPU fallback. GET /api/pages and the metadata actor are gone: nothing ever filled it (ADR-2254). So is a test that compared two times of a few milliseconds and said nothing of our code.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`3c5c8674c`, Sixth candidate)

Five reviewed branches together: private names in titles, ontology classes during a sync, figures nobody measures, one ingest path, and the unused pages route. The combination was reviewed and tested at a358dab17.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 5 clauses hold, 5 differ, 0 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

27 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- An undeclared profile is refused, not turned into multi-user-locked. That is stricter than decided and still waits for the owner's ratification. (VC-RECORDS-PROPOSED-BUT-BUILT)
- The shipped compose file leaves the profile empty. (VC-PROFILE-PINS-UNCHECKED)
- The boot receipt carries no image digest, source revision or feature list, and no test runs the program to that point. (VC-CHECKS-PROMISED-NOT-RUN)
- A release build whose `APP_ENV` is not set starts under a declared profile, although the profile's table asks for `production`. (VC-PROFILE-PINS-UNCHECKED)
- The checks are not in step with SECURITY-profiles: its table also pins `APP_ENV` and `MEMORY_CLOUD_EXCLUDE_NAMESPACES`, and neither is checked at the start. (VC-PROFILE-PINS-UNCHECKED)

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- At boot the backend resolves the active profile from env as exactly one of demo-open, single-tenant, multi-user-locked (`src/config/security_profile.rs:595`)
- Log the resolved profile name and its effective flag set (`src/main.rs:868-872`, `security_profile.rs:734-764`)
- Abort non-zero on RBAC_PUBLIC_READS=1 with PUBKEY_VISIBILITY_FILTER=0, which no profile permits (`security_profile.rs:659`)
- The assertion runs before the server binds a listener (`src/main.rs:857-867`)
- Closeout extension 2026-09-04: RBAC report mode is part of the assertion, and forbidden variables set to zero are refused (`security_profile.rs`)

## Re-verified 2026-12-25 (`26c2dd004`, what became of a spoken task)

`main.rs` puts one more filter on the log (`log_filter.rs`), which only takes lines away. The assertion at the start is untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`src/main.rs` adds one filter to the log, before the profile is checked. The check, its place before the listener opens and the variables it reads did not change. The five differences recorded on 2026-12-26 stand. The other clauses hold.

## Re-verified, 2026-12-26 at `530709ae7`

`main.rs` gives the log's writer one more step (`log_filter::without_case_names`), which replaces the class in the id of an elevation case. The profile and its flags are logged as before, and the assertion still comes before the server listens.

**Not checked clause by clause.** Checked by reading the diff against the decision.
