---
id: ADR-2027
title: Three named deployment profiles, with the shipped compose booting demo-open
date: 2026-08-31
decision_status: accepted
implementation_status: partial
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 3a22be55e970c59f8874e5173e350c26f5bfaec0
verified_paths: [src/config/security_profile.rs, src/middleware/rbac_gate.rs, src/main.rs, src/services/role_store.rs, src/handlers/socket_flow_handler/position_updates.rs, docker-compose.unified.yml]
owner: jjohare
review_trigger: adding a fourth profile, machine-selecting a profile at boot, or changing a compose security default
repo: visionclaw
domain: SECURITY-profiles
lineage: legacy ADR-142 (RBAC lattice + flag surface), ADR-011 (auth-enforcement exceptions the profiles honour)
---

# ADR-2027 — Three named deployment profiles, with the shipped compose booting demo-open

Deployment review, 2026-11-16: the merged checkpoint task changes only backup
lifecycle in `main.rs`; checkpoint and legacy Solid persistence mounts do not
change the six security-profile flags or their defaults. Existing partial/live
status is retained; no new authority branch is included in this rollout.

## Context

The fail-closed flag surface (ADR-2026) is composable, so the space of legal
security postures is large. Left unnamed, each deployment invents its own flag
soup and no one can say whether a given combination is supported. The estate
needs a small, ratified set of postures. The shipped `docker-compose.unified.yml`
must also preserve the legacy single-operator experience (anonymous graph reads,
owner-less boot) without reintroducing an open code default. ADR-142 defined the
RBAC lattice and flags; ADR-011 defined the auth exceptions each profile honours.

## Decision

Security posture is exactly three ratified profiles — **demo-open**,
**single-tenant**, **multi-user-locked** — each an exact flag set, with any flag
left unlisted taking its fail-closed code default (ADR-2026). The six composable
flags are `RBAC_PUBLIC_READS` (`rbac_gate.rs`), `RBAC_ALLOW_OWNERLESS`
(`main.rs`), `RBAC_OWNER_PUBKEY` (`main.rs`), `RBAC_DEFAULT_ROLE`
(`role_store.rs`, added 2026-08-31 — the multi-user-locked profile sets `viewer`
so unknown signers cannot write), `PUBKEY_VISIBILITY_FILTER`
(`position_updates.rs`) and `RBAC_GATE_MODE` (`rbac_gate.rs`). *(Corrected
2026-09-05 from "four": the profile table always carried six rows, and
`PROFILE_FLAGS` at `src/config/security_profile.rs:73` is `[&str; 6]`.)*
`docker-compose.unified.yml` realises demo-open by inverting two fail-closed code
defaults (`RBAC_PUBLIC_READS:-1`, `RBAC_ALLOW_OWNERLESS:-1`). Any combination
outside the three profiles is unsupported. This forecloses ad-hoc flag mixes
being treated as legitimate deployments.

## Consequences

- A reviewer can classify any deployment by matching its env to one of three
  named rows in `docs/SECURITY-profiles.md`; a mismatch is a defect, not a
  variant.
- The shipped compose is deliberately the *least* locked profile (demo-open);
  operators moving to production must switch profiles, not merely tweak a flag.
- ~~Profiles are documented prose, **not** machine-selected — nothing at boot
  asserts the running env matches a named profile, so drift is possible until a
  selector lands (hence `implementation_status: partial`, `activation: staged`).~~
  **Superseded 2026-09-05:** the selector landed and is committed
  (`src/config/security_profile.rs`, `ac3e12dd1`), asserted at
  `src/main.rs:873` before the listener binds. `activation_status` is now `live`;
  `implementation_status` stays `partial` because the shipped compose still
  declares no profile — see the re-verification below.
- The editor-default facet is owned by ADR-2010 and the report-mode dated-ack by
  ADR-2012 (both cross-ref), not re-decided here.

## Verification

Re-checked at `e0f8cd896`: the three composable flags read fail-closed at
`src/middleware/rbac_gate.rs:121-128`, `src/main.rs:717-739`, and
`src/handlers/socket_flow_handler/position_updates.rs:34-42`
(`parse_visibility_flag` defaults ON). `docker-compose.unified.yml` inverts two of
them for demo-open: `RBAC_PUBLIC_READS: "${RBAC_PUBLIC_READS:-1}"` and
`RBAC_ALLOW_OWNERLESS: "${RBAC_ALLOW_OWNERLESS:-1}"` (against code defaults of
`false`), with `PUBKEY_VISIBILITY_FILTER:-1` matching the code default. No
boot-time profile selector exists (grep) — profiles are documentation, confirming
the partial/staged statuses.

### Superseded within the same day — the selector landed

The statement immediately above is **no longer true of the working tree** and is
retained to date the transition honestly. `src/config/security_profile.rs`
(1038 lines) implements the selector, and `src/main.rs:868-878` calls
`assert_effective_profile_or_exit` at `:873` — before `HttpServer::new` (`:893`)
and `.bind()` (`:1146`), logging a boot receipt at `:879-883`. Drawn in
VC-09.4 / VC-09.5 / VC-09.6.

**Provenance and commit state matter here, so state them plainly.** The file is
**untracked** (`git status` → `??`, mtime 2026-09-05 13:10) and the call site is
**not in HEAD** (`git show HEAD:src/main.rs | grep -c assert_effective_profile_or_exit`
→ `0`). It is an uncommitted working-tree addition whose author is not
established — it is *not* the product of this remediation pass, and my earlier
grep returning nothing was correct at the time it ran.

Consequently **ADR-2038 should stay `proposed` until the implementation is
committed.** Recording a `verified_commit` now would point at
`b00c28a0d766c8cf46cd00b100dab60ef2dd74a4`, which contains neither the file nor
the call site, so anyone re-verifying from a clean checkout would reproduce the
original "no selector exists" result and conclude the record was wrong. That is
the staleness failure the gate exists to catch, inverted. Either commit the
implementation and move the record with the landing SHA, or hold it `proposed`
with a note that an uncommitted implementation exists at those paths.

**Two corrections to this ADR's own Decision text follow from the
implementation:**

1. **"The four composable flags" is wrong — there are six.**
   `PROFILE_FLAGS` (`src/config/security_profile.rs:68`) is `[&str; 6]`:
   `RBAC_PUBLIC_READS`, `RBAC_ALLOW_OWNERLESS`, `RBAC_OWNER_PUBKEY`,
   `RBAC_DEFAULT_ROLE`, `PUBKEY_VISIBILITY_FILTER`, `RBAC_GATE_MODE`. This ADR's
   original four omitted `RBAC_OWNER_PUBKEY` and `RBAC_GATE_MODE`, both of which
   the profile table has always carried as rows. The doc comment at `:67` still
   reads "The four composable security flags ADR-2027 names" — it is faithfully
   echoing this ADR's stale count, so the root correction belongs here, not
   there.
2. **`implementation_status` and `activation_status` are no longer accurate at
   `partial`/`staged`** for the machine-selection facet. The queen should move
   this record and ADR-2038 together once the landing commit exists.

**What remains genuinely open** (reported by vc-core, not re-verified by me):
the ADR-2003 illegal pair `RBAC_PUBLIC_READS=1` + `PUBKEY_VISIBILITY_FILTER=0`
is caught only *indirectly* — it matches no named profile, so it raises
`ProfileDrift` when a profile is **declared** but merely classifies as `Unnamed`
when none is. There is no rule keyed on that pair, and an `Unnamed` classification
is not by itself fatal, so a production deployment declaring no profile and
landing on an unnamed combination still binds. ADR-2038's "a production selector
defaults to multi-user-locked" is therefore **not** implemented as a default —
there is no implicit profile.

## Closeout extension — 2026-09-04

CP-01/04/08. Owner remains jjohare with authentication/release maintainers. Partial/staged remains appropriate. Current compose explicitly defaults public reads and ownerless boot on, the unassigned role to Editor and visibility filtering on. These are source defaults, not an observed running profile. Four named settings do not capture every authority-changing mechanism: report mode, build features, full bypass, public prefixes and legacy power-user fallback need explicit profile treatment.

**Acceptance condition:** Define the effective profile across feature set, all bypass/report controls, role fallbacks, peer/proxy handling and public route exceptions. Test missing versus zero-valued variables, report-mode construction/date rollover/restart, ownerless/error paths and production artefact promotion. Bind configuration and binary identity to the same pre-listener acceptance receipt. Reopen on any security-relevant setting, build feature, route exception or fallback. See the [profile review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/role-authority.md#profile-claims-and-effective-policy) and [source receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/security-profile-snapshot.json). The prior nine helper cases retain matching source hashes; no new live profile or network test ran.

## Acceptance progress — 2026-09-05

**Implemented.** The consequence this record recorded — "profiles are documented
prose, **not** machine-selected; nothing at boot asserts the running env matches
a named profile, so drift is possible until a selector lands" — now has its
selector. `src/config/security_profile.rs` encodes the three ratified profiles
and their exact flag sets from `docs/SECURITY-profiles.md`:

* `VISIONCLAW_SECURITY_PROFILE` declares the intended profile. Every flag that
  does not match is reported as `ProfileDrift`, and drift is fatal in a
  production artefact.
* When undeclared, the observed flags are **classified** against the three
  profiles and the result appears in the boot receipt; an unrecognised
  combination is reported as `<unnamed>`, which this record calls unsupported.
* `RBAC_GATE_MODE` unset satisfies `enforce` (the code default), and a
  whitespace-only flag value is treated as unset, matching compose's
  `${VAR:-default}` interpolation.

**Tests.** `cargo test --lib --no-default-features security_profile` — 29
passed, 0 failed, including a test that constructs each ratified profile from
its own declaration and asserts it classifies as itself with no findings, and
one asserting that **all five** drifted flags in a mis-declared
`multi-user-locked` environment are reported, not just the first.

**Receipts.** `docs/estate-closeout/2026-09-05/adr-2012-2038-security-profile.txt`.

**Remains open.** The shipped `docker-compose.unified.yml` does not yet set
`VISIONCLAW_SECURITY_PROFILE`, so the deployed stack is classified rather than
asserted. Declaring it is a compose change with a deployment consequence and was
left for the owner.

## Source closeout verification — 2026-09-07

Missing declared profile and unnamed effective flag sets now produce findings and prevent non-debug listener binding. Compose forwards intent without inventing a default; security documentation records migration. Named flag tables remain unchanged. Explicit intent is stricter than the original implicit production-selector proposal; no operator profile is selected by this audit.

Verified implementation: `1ad881cab5ed786fc112f6e50db03fd587e23ec0`. Evidence: [VisionClaw execution report](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/closeout/2026-09-07-execution-visionclaw.md). The embedded-pod library suite passed 1,364 tests (six ignored); a subsequent focused three-test handshake suite also passes. Source verification does not assert deployment activation. Earlier dated observations remain historical.

## Amendment — 2026-10-19: `PUBKEY_VISIBILITY_FILTER` is read in the domain crate, not `position_updates.rs`

**What changed.** The decision (three profiles, six flags, compose booting demo-open) holds. One flag's home moved: `parse_visibility_flag`, `PUBKEY_VISIBILITY_FILTER_ENV` and the memoised reader `filter_enabled()` now live in `crates/visionclaw-domain/src/utils/visibility_filter.rs:23-43` (default ON; only `0`/`false`/`off`/`no` disable; unset or unrecognised stays ON). The per-client position streaming rewrite (ADR-2141) removed the old broadcast machinery from `src/handlers/socket_flow_handler/position_updates.rs`, and every position path (connect sync, snapshot request and the live stream) now consults the one function (`src/actors/client_coordinator_actor.rs:407,433`). Read the flag-to-file mapping above as `PUBKEY_VISIBILITY_FILTER` (`visibility_filter.rs`). `src/config/security_profile.rs:445,547` was updated to name the new location in its mirror comments; its behaviour is unchanged.

**Evidence at b4a175412.** `PROFILE_FLAGS: [&str; 6]` `src/config/security_profile.rs:72`; `public_reads_enabled` `src/middleware/rbac_gate.rs:135-141`; owner-less refusal `src/main.rs:795-818`; `RBAC_DEFAULT_ROLE_ENV` `src/services/role_store.rs:41`, `parse_default_role` `:195`; `assert_effective_profile_or_exit` call `src/main.rs:950` before `HttpServer::new` `:970` and `.bind()` `:1259`. `docker-compose.unified.yml` still realises demo-open: `RBAC_PUBLIC_READS:-1` `:111`, `RBAC_ALLOW_OWNERLESS:-1` `:112`, `RBAC_OWNER_PUBKEY` `:113`, `RBAC_DEFAULT_ROLE:-editor` `:119`, `PUBKEY_VISIBILITY_FILTER:-1` `:125`; no `VISIONCLAW_SECURITY_PROFILE` is declared (so `implementation_status: partial` stands). The other governed change in range (the `rbac_gate.rs` routed-path hardening) only tightens classification.

**Governing doc:** `docs/SECURITY-profiles.md`, flag-matrix and divergences anchors refreshed (`rbac_gate.rs:135-141`, `main.rs:795-818`, compose `:111-125`, profile assertion `:950/:970/:1259`), the `PUBKEY_VISIBILITY_FILTER` source repointed to `visibility_filter.rs`, and the stale `position_updates.rs` entry removed from its `sources`.

Re-verified 2026-10-30 at c75004696: `src/main.rs` only gains the Jev client wiring (`jev_client`, `configure_jev_routes` inside the existing authenticated `/api` scope) and `docker-compose.unified.yml` gains the System One block; neither alters a profile flag. Anchors at HEAD: the demo-open inversions are `RBAC_PUBLIC_READS` `docker-compose.unified.yml:132`, `RBAC_ALLOW_OWNERLESS` `:133`, `RBAC_OWNER_PUBKEY` `:134`, `RBAC_DEFAULT_ROLE:-editor` `:140`, `PUBKEY_VISIBILITY_FILTER:-1` `:146`; `src/main.rs` reads `RBAC_ALLOW_OWNERLESS_ENV` at `:797` with the FATAL refusals at `:811`, `:821`, and calls `assert_effective_profile_or_exit` at `:952` before `HttpServer::new` (`:972`). The decision holds.

## Scoped source review — 2026-11-16 (local ontology feed)

Reviewed the governed-path delta through `a45077526e9bad84163ccd0883c2fd1ff8a9378a`. `docker-compose.unified.yml` gains one environment default on the dev service, `ONTOLOGY_PULL_URL: "${ONTOLOGY_PULL_URL:-file:///vault/.ontology-release/current}"` (`:134`), with its comment (ADR-2106 amendment 2026-11-16). No service, profile, port, mount, build target or image changes. `PROFILE_FLAGS` and the profile mapping are untouched. Decision intact.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **Every clause in force holds in the source.** 7 clauses hold, 0 differ, 0 cannot be shown from the source, 2 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Holds**

- There are exactly three ratified profiles: demo-open, single-tenant, multi-user-locked, each a defined flag set. (`src/config/security_profile.rs:97`)
- The flags are read at the named places, and unset or unlisted flags have fail-closed code defaults. **But:** a flag outside the profile's list is not noticed. (`src/middleware/rbac_gate.rs`, `src/main.rs:709-731`)
- Each named profile pins MEMORY_CLOUD_EXCLUDE_NAMESPACES to include personal-context (governance note, record line 328). **But:** in the document's table only; the start does not enforce it. (`docs/SECURITY-profiles.md:207`, `src/config/security_profile.rs:73-81`)
- Any combination outside the three profiles is unsupported, and is refused at boot. (`src/config/security_profile.rs:706-709`)
- A missing declared profile is a finding, and compose forwards the declaration without a default. (`src/config/security_profile.rs:706`, `docker-compose.unified.yml:15`)
- The effective profile is asserted before the listener binds. (`src/main.rs:862`)
- The full-disclosure flag pair (ADR-2043) is a finding whether or not a profile is declared. (`src/config/security_profile.rs:660`)

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`f10325026`, after the review.** In `position_updates.rs` only what is sent when a socket closes changed. No profile, flag or gate is read there. The clauses hold.
- **`d40acfde3`.** `src/main.rs` adds one filter to the log and nothing else. The three profiles, their flags and the check before the listener opens are in files that did not change. The clauses hold.
- **`530709ae7`, the class of a case leaves the log.** `main.rs` gives the log's writer one more step (`log_filter::without_case_names`), which replaces the class in the id of an elevation case. No profile changed.
- **`7e3f4b48e`, settings name a profile (read on 2026-12-28).** `security_profile.rs` checks the two rows of the profile table that are not flags, `APP_ENV` and the memory cloud's exclusion list (`c5d919dbf`), so the pin on `personal-context` is now enforced at the start and no longer only in the document's table. At `bd7b63eb2` the production service sets `APP_ENV=production`, `env.production.template` names `multi-user-locked` with its flags and an empty owner key, and `launch.sh` refuses production `up` or `restart` without a known profile: the earlier point that no template or launcher declares one is settled. Compose still forwards the profile with no default, and the three profiles and their flags are unchanged. In `position_updates.rs` only holds and drags changed. The clauses hold.
- **`19027a6b4`, the retired proposal route (read on 2026-12-28).** `rbac_gate.rs` gains one exception: `POST /api/ontology-agent/propose`, that method and path alone, needs no sign-in, because it only answers 410 (`26f1ba536`). One route exception for the profile inventory: it is the same in all three profiles and reaches no service. No profile or flag changed. The decision holds.
- **`e1739aa67`, comments no longer name Agentbox (read on 2026-12-28).** In `docker-compose.unified.yml` only comments changed; a YAML parser reads the same document before and after, and `docker compose config` was not run. The profile is still forwarded without a default (`:15`). The clauses hold.
- **`9bb6e66ef`, the co-analysis routes (read on 2026-12-29).** `rbac_gate.rs` can now be told that `/api/candidates` is mounted. Only then, and on those paths alone, any signed caller passes the gate, reads and writes alike; the routes' own check asks for a person with a stored Editor role (`candidate_caller.rs`). `main.rs` hands the candidate store to the sync, builds the candidate routes' state only if `CO_ANALYSIS_EXPERIMENT` is on, and passes it to `api_routes::mount`; nothing else in it changed. One conditional route exception for the profile inventory. The new flag is not one of the profile's flags and no profile pins it: it is off by default, and a declared profile counts as production, where it is ignored. The three profiles and their flags are unchanged. The decision holds.
- **`b8a8bb866`, merge of main `a62c5a5bd` (read on 2026-12-29).** Both sets of changes read together. They touch different listed files: main comments in `docker-compose.unified.yml`, ours `main.rs` and `rbac_gate.rs`. The Compose file does not name `CO_ANALYSIS_EXPERIMENT`. Nothing new for the clauses.
- **`39ae4268d`, after the final review of co-analysis (read on 2026-12-29).** `rbac_gate.rs`: while the co-analysis routes are mounted, an answer in which they have let nobody in is replaced by the 403 that the same request gets on any other path, so a Viewer's write there is a 403 again. `main.rs`: the request log is made by `log_path::request_log`, which has the format of before and leaves out the candidate routes. The conditional exception for the profile inventory is narrower by that. The three profiles and their flags are unchanged. The decision holds.
- **`a0cebbd7d`, an open question in a shared room (read on 2026-12-29).** `main.rs`: the co-analysis state is given the list of live rooms, and the rooms are given the rule for who may be told of a question; with the experiment off, or in production, both are absent. The three profiles and their flags are unchanged. The decision holds.
- **`3a22be55e`, one comment (read on 2026-12-30).** `docker-compose.unified.yml` alone changed among the cited files: in a comment on `DISTILL_BACKEND_URL`, a private network address became `<lan-host>`. No setting changed. The clauses hold as before.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-09-05, `b0bc275f6`.** `grep -n VISIONCLAW_SECURITY_PROFILE docker-compose.unified.yml` returns **nothing** — the shipped stack is *classified*, not *asserted*, so `ProfileDrift` (which only fires against a declared profile) cannot protect it. There is still no rule keyed on the ADR-2003 illegal pair; an undeclared deployment landing on an unnamed combination classifies as `<unnamed>`, which is not by itself fatal. Its `activation_status` is `live` (the assertion runs before the listener binds) and its `implementation_status` was **downgraded** `complete` → `partial`, because the "production selector defaults to multi-user-locked" clause in its Decision is still unimplemented — the same gap this record's "What remains genuinely open" paragraph describes.
- **2026-11-01, `15acb9219`.** One route-exception change sits outside this record's governed paths and is recorded here for the profile inventory: `POST /api/bots/mock-agents` (`bots_visualization_handler.rs`) now takes `AuthenticatedUser`, as its sibling `POST /api/bots/data` already did. It was anonymous before. Dev builds still pass via the compile-gated dev bypass (`auth_extractor.rs:21`). No script or client calls it.
- **2026-12-20, `94038d579`.** In `a33927b16..94038d579` is the golden-thread branch `fix/golden-thread-2026-12-20` (2026-12-20), `src/services/role_store.rs` changes the code default for an unset or empty `RBAC_DEFAULT_ROLE` from `editor` to `viewer` (`UserRole::default_authenticated()`, `src/models/rbac.rs`). What changes is a deployment that declares no default, such as the production service: unknown signers now read only. `implementation_status: partial` stands for the reason the audit gives (no template or launcher declares `VISIONCLAW_SECURITY_PROFILE`); that fix was not made here, because the owner's standing rule keeps launch scripts and build configuration out of this sprint, and is handed to the owner as a patch. The multi-person default profile remains the owner's choice.
- **2026-12-20, `aafb185d2`.** Governed change in `4c772288d..aafb185d2` (branch `fix/golden-thread-2026-12-20`, ADR-2233): `src/main.rs` adds one start-up check after the effective-profile assertion (`signed_decision::startup_check_or_exit`: an unknown approver-roster label, a malformed entry, or agent-only sign-off turned on in production without its acknowledgement exits 2; otherwise one log line when agent-only sign-off is enabled) and one request-timeout override for `/api/broker/headset-signer/pairings` (110 s). The agent-only sign-off default follows this record's profile split (allowed in development, refused in production, using the forum gate's `is_production_profile`), with `VISIONCLAW_ALLOW_AGENT_ONLY_SIGNOFF` overriding it and `VISIONCLAW_ACKNOWLEDGE_AGENT_ONLY_SIGNOFF_IN_PRODUCTION` required to turn it on in production (ADR-2233 D4).
- **2026-12-21, `2d60c56ee`.** `src/config/security_profile.rs` (`df0b05275`): `determine_production` adds a separate reading of `VISIONCLAW_SECURITY_PROFILE`: a declared ratified profile makes governance decisions run under production rules (agent-only sign-off off by default, the forum gate, the elevation actors opt-in). The three profiles, their flag table and the boot assertion are unchanged.
- **2026-12-22, `e2d81189c`.** `main.rs` and `rbac_gate.rs` as recorded in ADR-2002 and ADR-2011. The development and production services share the volume `visionclaw-data`: on one machine the second of the two to start now exits, saying that another server uses the directory. The three profiles are unchanged. The decision holds.
- **2026-12-23, `753963027`.** `demo-open` and `single-tenant` accept `viewer` or `editor` as the default role; `demo-open` also requires `PUBLIC_DEMO=read-only` (ADR-2245). There are still three profiles. Compose no longer matches `demo-open` by itself.

**Earlier wording.** This entry replaced 73 sections on 2026-12-26; 38 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2027-three-deployment-profiles.md`; a pointer elsewhere in this record to a re-verification means that text.
