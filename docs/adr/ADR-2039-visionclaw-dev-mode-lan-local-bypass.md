---
id: ADR-2039
title: "VISIONCLAW_DEV_MODE — a peer-agnostic LAN-local full auth bypass for a 100%-local dev headset"
date: 2026-09-01
decision_status: accepted
implementation_status: partial
activation_status: staged
supersedes: [ADR-2108]
superseded_by: []
verified_commit: dacf72b3e351315b6c28a4afabc5b4e729059aeb
verified_paths: [src/utils/auth.rs, src/settings/auth_extractor.rs, src/handlers/socket_flow_handler/filter_auth.rs, src/main.rs, docker-compose.unified.yml, env.example, env.development.template]
owner: jjohare
review_trigger: any change to verify_access, the dev-auth feature gates, enforce_release_env_hygiene, the WS authenticate handler, or the dev compose environment block
repo: visionclaw
domain: SECURITY-profiles
lineage: ADR-06 §D11 (release refuses dev env/argv), ADR-2012 (Bearer dev-session-token triple-gated to loopback+opt-in), ADR-2037 (release images built without dev-auth, CI-asserted), ADR-142 (RBAC lattice), ADR-060 (pubkey visibility filter).
---

# ADR-2039 — VISIONCLAW_DEV_MODE: a peer-agnostic LAN-local full auth bypass for a 100%-local dev headset

## Context

The XR headset runs entirely on the LAN: the Godot client on the test workstation connects
over the 25 G rail to the backend in `visionclaw_container` (`ws://<backend-host>:4000`).
Every graph *write* (layout-DAG trigger, 3D-view toggle, node drag, settings) is
gated behind NIP-98 Schnorr auth via `verify_access`. The client's NIP-98 signing
has a standing u-tag URL-mismatch bug, so all server-write HUD actions return 403 —
node sizing and reads work, writes never have. On a single-operator, 100%-local dev
headset, per-request Nostr signing is pure friction with no security benefit: the
LAN itself is the trust boundary.

The existing dev shortcut (`Bearer dev-session-token`, ADR-2012) cannot serve this
case. It is triple-gated on compile + `DEV_AUTH_LOOPBACK=1` + a **loopback peer**,
and the HP client is not loopback. Worse, Docker port-publishing SNATs the source:
the backend sees the bridge-gateway address, not the real HP, so neither a loopback
check nor a LAN-CIDR allow-list can express "trust my headset". A peer-based gate is
structurally the wrong tool here.

## Decision

Introduce `VISIONCLAW_DEV_MODE` — a **peer-agnostic** full bypass. When active,
`verify_access` returns an authenticated dev-admin principal
(`DEV_MODE_PUBKEY = "dev-mode-local-admin"`) for **every** request with no NIP-98
signature, dev-token header, or peer-origin check, granting any required
`AccessLevel` (incl. WriteGraph/Admin). The same grant is mirrored at the
auth decision points that do not route through `verify_access`: the settings
`FromRequest` extractor (`try_dev_bypass`), the graph WebSocket `authenticate`
handler (which grants `is_power_user` when the client sends its `authenticate`
frame — the Godot client always does — so WS-side writes are ungated), the speech
socket's `authenticate` and the memory cloud's `require_power_user`. The owner's
private nodes do **not** render under the bypass: the visibility filter keeps a
private node only for the key that owns it, and the bypass principal is not that key. The REST 403-ing HUD buttons (layout-DAG, 3D-view,
node drag) are covered by the `verify_access` return *unconditionally*; the WS
grant is not on the critical path for them.

Safety is by **construction, not by runtime check** — the same two-layer model as
ADR-2012/ADR-2037, minus the peer gate:

1. **Compile-time.** The reading code exists only under
   `#[cfg(any(debug_assertions, feature = "dev-auth"))]`. Release builds get an
   `#[inline(always)] fn dev_full_bypass_active() -> bool { false }` stub — the
   env var is unreadable and the bypass unreachable. ADR-2037 proposes a CI assertion that production images omit `dev-auth`;
   until it is implemented and tied to the shipped artefact, that guarantee
   remains open.
2. **Boot refusal.** `VISIONCLAW_DEV_MODE` is already in `enforce_release_env_hygiene`'s
   `SUSPECT_ENVS` (ADR-06 §D11): a release binary that merely *sees* the var
   present hard-fails boot (exit 2). Promoting a dev config to prod cannot start.

Deliberately **peer-agnostic**: since SNAT hides the real origin, the safety comes
from the compile-gate + boot-refusal, not from a peer allow-list. Default OFF —
the dev compose block sets `VISIONCLAW_DEV_MODE: "${VISIONCLAW_DEV_MODE:-0}"`;
the operator opts in with `=1`. When armed in a dev build, a loud multi-line boot
banner is logged — an unauthenticated write door must never be silent.

## Consequences

- **The HP headset's write buttons work** with zero client change: the backend
  ignores the client's broken NIP-98 header entirely in dev mode. The u-tag
  signing bug is now orthogonal to using the headset (it still wants fixing for
  any non-dev-mode / remote deployment — tracked separately).
- Writes in dev mode are attributed to the sentinel `dev-mode-local-admin` pubkey,
  so provenance/audit rows are unambiguous about which writes came in
  unauthenticated. It is not a real Nostr key.
- **New dev attack surface, bounded to dev builds:** with the flag on, anyone who
  can reach the port is admin. This is the *intended* LAN-local posture, but it
  means the dev port must never be exposed beyond the trusted LAN. The boot banner
  says so; the compile-gate + boot-refusal keep it out of production.
- One env var now has two independent defences (compile-strip AND boot-refuse);
  changing either the feature gate or the `SUSPECT_ENVS` list must keep both in
  lockstep — hence the review trigger.
- Cost: a third dev-bypass concept alongside `SETTINGS_AUTH_BYPASS` and the
  dev-session-token. Mitigated by routing all three through one helper
  (`dev_full_bypass_active`) and one sentinel principal.

## Verification

Implementation is complete and compiles under `--features dev-auth`
(`cargo check` green). Unit test `dev_full_bypass_respects_env_flag`
(`src/utils/auth.rs`) asserts only `1`/`true` (case/space-insensitive) arm the
flag; unset/`0`/other are off. The release stub returns `false` unconditionally
and `enforce_release_env_hygiene` already lists `VISIONCLAW_DEV_MODE`
(`src/main.rs`). Decision is `proposed` — the owner ratifies; `verified_commit`
is intentionally empty until then (an armed staleness gate would flag its own
arming commit). On acceptance, land the runtime confirmation (headset write
buttons succeed end-to-end with `VISIONCLAW_DEV_MODE=1`) and populate
`verified_commit` at the SHA whose governed paths are unchanged since.
Governing doc: `docs/SECURITY-profiles.md`. Cross-ref ADR-2012, ADR-2037, ADR-06 §D11.

**Adversarial review (codex, GPT, 2026-09-01).** Two findings, both adjudicated:
- *[High] "Compose makes release deployments unbootable"* — **false positive**,
  verified against surrounding code the reviewer's sandbox could not read: the
  `VISIONCLAW_DEV_MODE` line is in the **dev service only**, not the
  `*common-environment` anchor (which carries no auth vars) and not the prod
  service, so the always-present `:-0` default reaches only the dev build (which
  does not boot-refuse). No release deployment is newly unbootable. The one real
  interaction — a `.env` shared with a prod deploy triggering the §D11 boot-refuse
  — is the intended fail-safe and is now documented in the compose comment.
- *[Medium] "WS bypass fires on the `authenticate` frame, not on connect"* —
  **valid**, wording corrected here and in `filter_auth.rs`. Functionally
  immaterial (the client always authenticates; REST writes are covered
  unconditionally) but the spec now matches the code.
Confirmed-correct by the same review: default-off env parsing, the release stub's
inability to activate, and `verify_access` granting every level before role
resolution.

## Closeout extension — 2026-09-04

CP-01/04/06/08. Owner remains jjohare with release/authentication maintainers. The scoped implemented bypass and existing decision/activation declarations are retained. Nine extracted-helper runs verify conditional compilation and dev-mode behaviour, not shipped-image stripping or headset operation. ADR-2037 is proposed; its release-image assertion cannot yet be claimed as a guaranteed dependency.

**Acceptance condition:** Bind image digest, source, feature closure and effective profile to a receipt. Test production rejection before listener bind, including forbidden variables set to zero, and prevent promotion of a dev-auth artefact. Exercise full REST and WebSocket paths, report-mode interaction, network reachability and sentinel attribution separately from helper parsing. Preserve the distinction between the peer-agnostic full bypass and loopback dev-token mechanism. Reopen on build features, boot sequencing, bypass branches or profile policy. See the [review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/role-authority.md#development-bypass-and-release-identity), [reproducer](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/dev-auth-probe.py) and [receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/dev-auth-probe.json). No full image, listener, HTTP or headset execution ran.

## Amendment — 2026-09-08 (ADR-2108)

The "default OFF" clause of the Decision is amended by ADR-2108: the dev compose
service now defaults `VISIONCLAW_DEV_MODE` to `1` (`${VISIONCLAW_DEV_MODE:-1}`),
because the observed state on 2026-09-08 was a dev backend running with the flag
at `0` and every server-routed HUD write from the HP headset rejected. The
compile-gate, the release boot-refusal, the dev-service-only scoping and the
`.env` opt-out are unchanged.

## Disposition — 2026-10-02

- **Suitability:** fits, as a dev-only mechanism
- **Priority:** P1 — this cycle. The rationale changed after the owner's answers below: this record now serves the owner's own dev rig on the §9 demonstrator path (the VisionClaw immersive graph on the HP headset). It is not the Trust write path.
- **Owner decisions 2026-10-02, Q1 and Q3:** the Trust residential runs the prod profile with no dev bypass. The release boot-refusal and `scripts/launch.sh:165` already make `VISIONCLAW_DEV_MODE` impossible there. The headset on Trust hardware signs its writes with NIP-98 instead.
- **Why:** The code is present at `95e98ab12`: `dev_full_bypass_active` (`src/utils/auth.rs:99`, release stub at `:112`), the `SUSPECT_ENVS` entry (`src/main.rs:132`) and the boot banner (`src/main.rs:288`). The "default OFF" clause is already amended by ADR-2108. `verified_commit` is empty because the runtime confirmation never ran. **Correction to the Context:** the headset's NIP-98 signing was never broken. Its event verifies under the server's own `nostr` 0.43 decoder (`xr-client/rust/src/signer.rs`, `http_authorization_verifies_under_the_servers_nostr_crate`). A direct dev connection to `:4000` keeps the port in `Host`, so its `u` tag matches. The mismatch that does exist was in the prod nginx: `Host $host` dropped the port, so a LAN-signed `http://<host>:3001/...` failed `urls_match`. It is fixed in `e7e6b61d8`, and `nip98_proxy_tests` in `src/utils/auth.rs` cover it. Inferred from source and not re-observed: the 403s this record cites fit the dev-bearer fallback with no `XR_NOSTR_SECRET`, which answers 403 from the legacy header path. A `u`-tag mismatch answers 401.
- **Next:** Take one runtime receipt for this record and ADR-2108 together on the dev rig: run `launch.sh up dev`, send an unauthenticated non-loopback `PUT /api/settings/physics` and expect 2xx, then press View 3D/Flat on the HP headset. The record is then ready to accept, scoped to dev builds.

**Owner ruling (2026-11-16).** The owner accepts this record as amended, on two conditions: it is off unless the operator sets `VISIONCLAW_DEV_MODE=1`, and the dev service's ports bind to loopback unless the operator sets a bind address. `main` does not meet either condition at the time of the ruling: `docker-compose.unified.yml` defaults the variable to 1 (the default ADR-2108 records) and publishes the dev ports on every interface, and on 15 November 2026 a power-user route on the running dev container answered an unauthenticated request. So `activation_status: inactive` in this header describes the accepted design, not the running system. The conditions are implemented on the unmerged branch `fix/estate-review-2026-11-15` (commit c1a407a42). `decision_status` stays `proposed` and `verified_commit` stays empty until that change is on `main`: the index refuses an accepted record with no verified commit, and there is no commit on `main` at which the accepted design is true. The change that lands the conditions sets both, and supersedes ADR-2108.

**Conditions on `main` (2026-11-17).** Both conditions of the owner's ruling are now on local `main` (merge `c888bf83f`, from `c1a407a42`; verified at `c143ef890`), in the `visionclaw` service of `docker-compose.unified.yml` (the dev service). Off unless the operator opts in: `VISIONCLAW_DEV_MODE: "${VISIONCLAW_DEV_MODE:-0}"` at line 126. Loopback unless the operator sets a bind address: ports 3001 and 4000 are published as `${VISIONCLAW_BIND:-127.0.0.1}:...` at lines 247 and 248. `env.example` and `env.development.template` document the two lines that restore the LAN headset loop (`VISIONCLAW_BIND=0.0.0.0`, `VISIONCLAW_DEV_MODE=1`). `decision_status` is therefore `accepted` and ADR-2108 is superseded by this record. `activation_status` is `staged`: the change is in source, but the running dev container was last started before it and, as observed on 17 November 2026, still has the bypass armed (`VISIONCLAW_DEV_MODE=1` and `ALLOW_INSECURE_DEFAULTS=1` in its environment; the second comes from the host's `.env`, which no tracked file sets). The header's earlier `inactive` described the accepted design, not the running system; it becomes `live` only once the dev container is recreated from this compose file and its environment is observed with the bypass off. The runtime receipt named under "Next" in the 2026-10-02 disposition has not been taken; this acceptance rests on the owner's ruling and the source conditions, not on that receipt.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 10 clauses hold, 2 differ, 0 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- Under the bypass the owner's private nodes do not render: the visibility filter goes by the owner's key alone (`visibility_filter.rs:131`) and the bypass has a key of its own. (VC-RECORDS-WORDING) **Wording corrected on 2026-12-28.**
- There are more than two places that grant the bypass by themselves; the speech socket and the memory cloud do too. (VC-RECORDS-WORDING) **Wording corrected on 2026-12-28.**

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- When active, verify_access returns DEV_MODE_PUBKEY ('dev-mode-local-admin') for every request with no signature, token or peer check, granting any level (`src/utils/auth.rs:290-298`, `src/middleware/rbac_gate.rs:312`)
- The same grant is mirrored in the settings extractor (try_dev_bypass) (`src/settings/auth_extractor.rs:28-34`)
- Compile-time gate: the reading code exists only under debug_assertions or dev-auth; release has a stub returning false (`src/utils/auth.rs:146-155`, `auth_extractor.rs`)
- Boot refusal: a release binary that merely sees VISIONCLAW_DEV_MODE exits 2 (`src/config/security_profile.rs:60-65`, `src/main.rs`)
- Peer-agnostic by design (`src/utils/auth.rs:147-155`)
- Default off; only 1 or true arms it (ADR-2108's default of 1 is superseded by the 2026-11-16/17 ruling) (`docker-compose.unified.yml:126`, `auth.rs:148-153`)
- Owner condition: dev service ports bind to loopback unless the operator sets a bind address (`docker-compose.unified.yml:237-238`, `scripts/launch.sh`)
- The variable is set in the dev service only, not in the common anchor or the production service (`scripts/launch.sh:205`)
- A loud multi-line boot banner when armed (`src/main.rs:322-334`)
- Env files document the two opt-in lines for the LAN headset loop (by search)

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`9ec74c381`, the owner's answers.** `env.example` changed in one variable: `FORCE_FULL_SYNC` is 0 and has a comment. The clause that rests on this file, that it documents the two opt-in lines for the headset on the local network, was read again: those lines are unchanged. It holds.
- **`d40acfde3`.** `src/main.rs` adds one filter to the log, and `env.example` drops the voice item from comments on Jev. The bypass, its compile-time gate and the refusal at the start did not change; the speech socket keeps its own grant behind the same gate. The two differences recorded on 2026-12-26 stand. The other clauses hold.
- **`530709ae7`, the class of a case leaves the log.** `main.rs` gives the log's writer one more step (`log_filter::without_case_names`), which replaces the class in the id of an elevation case. The bypass and its banner did not change.
- **`24ceabf03`, the vault's owner in the example (read on 2026-12-27).** `env.example` gives `DreamLab-AI` as `GITHUB_OWNER` and names the new address in the comment on the token. Nothing on `VISIONCLAW_DEV_MODE` changed, there or in the other governed files.
- **`7e3f4b48e`, one name for the development token (read on 2026-12-28).** `filter_auth.rs` now signs the development token in as `dev-user`; the full bypass's own branches did not change. Compose still defaults `VISIONCLAW_DEV_MODE` to 0 and binds the development ports to loopback, the two env files keep the two opt-in lines, and the boot banner and both release refusals are unchanged. `auth.rs` changes one string in a test. The clauses hold.
- **`e1739aa67`, comments no longer name Agentbox (read on 2026-12-28).** `docker-compose.unified.yml`, `env.example` and `env.development.template` changed in comments only: the System One notes, the sidecar's owner, the backup mount and who builds the local ontology release. The lines of both templates that are not comments are identical, and a YAML parser reads the same Compose document. Nothing on `VISIONCLAW_DEV_MODE` changed. The clauses hold; the points under **Differs** stand.
- **`9bb6e66ef`, the co-analysis routes (read on 2026-12-29).** `main.rs` hands the candidate store to the sync, builds the candidate routes' state only if `CO_ANALYSIS_EXPERIMENT` is on, and passes it to `api_routes::mount`; nothing else in it changed. The bypass, its banner and both release refusals did not change. The candidate routes do not count its principal as a person, so the bypass does not open them. The clauses hold as recorded.
- **`b8a8bb866`, merge of main `a62c5a5bd` (read on 2026-12-29).** Both sets of changes read together. They touch different listed files: main comments in the Compose file and both templates, ours `main.rs`. Nothing new for the clauses.
- **`39ae4268d`, after the final review of co-analysis (read on 2026-12-29).** `main.rs`: the request log is made by `log_path::request_log`, which has the format of before and leaves out the candidate routes. `auth.rs`: the 403 is made in one function, and log lines cut the address of a candidate route down (`src/utils/log_path.rs`). The bypass, its banner and both release refusals did not change, and its principal still opens no candidate route. The clauses hold as recorded.
- **`a0cebbd7d`, an open question in a shared room (read on 2026-12-29).** `main.rs`: the co-analysis state is given the list of live rooms, and the rooms are given the rule for who may be told of a question; with the experiment off, or in production, both are absent. The bypass, its banner and both release refusals did not change; its principal has no seat in a room and still opens no candidate route. The clauses hold as recorded.
- **`3a22be55e`, one comment (read on 2026-12-30).** `docker-compose.unified.yml` alone changed among the cited files: in a comment on `DISTILL_BACKEND_URL`, a private network address became `<lan-host>`. In this record's Context the backend's private address became `<backend-host>`. No setting changed. The clauses hold as before.
- **`2e2e68f98`, one comment (read on 2026-12-30).** The comment on `STRATUM_DECISIONS` in `env.example` and `env.development.template` now says that the provider can also be in the checkout that `STRATUM_EXTENSIONS_DIR` names. No setting changed. The clauses hold as before.
- **`5dfbc4a6f`, one commented line in the example (read on 2026-12-31).** `env.example` gains a commented-out `CO_ANALYSIS_EXPERIMENT`
  (ADR-2279). The two opt-in lines for the headset on the local network are unchanged, and no setting changed. The clauses hold as before.
- **`dacf72b3e`, the record that the example cites (read on 2026-12-31).** In `env.example` the comment on
  `CO_ANALYSIS_EXPERIMENT` cites ADR-2279, which defines the flag, where it cited ADR-2275; the line above is corrected
  to match. No setting changed. The clauses hold as before.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-11-20.** The dev token bypass this record calls LAN-local is now additionally refused for a proxied request whose forwarded client is not loopback (see ADR-2012, same date).
- **2026-12-20, `94038d579`.** `activation_status: staged` is left as it is: no running container was inspected. Also in `a33927b16..94038d579` is the golden-thread branch `fix/golden-thread-2026-12-20` (2026-12-20): the dev-mode principal (`DEV_MODE_PUBKEY`) is not a key, so a decision made under the LAN bypass is recorded unattributed and writes nothing back, on every decide route and on `/api/ingest/writeback`.
- **2026-12-20, `aafb185d2`.** Note (ADR-2233): under the bypass every request is `dev-mode-local-admin`, which is not a key, so headset signer pairing and headset decision intents are refused while it is on.
- **2026-12-23, `753963027`.** Compose's default role is Viewer and the request extractor derives the pin right from the role (ADR-2245). The bypass itself is untouched.
- **2026-12-24, `ec0f1129d`.** `filter_auth.rs`: a sign-in that is only asserted, the development bypass included, gives its socket no key for the presence rooms, so the bypass opens no room. What it grants otherwise is unchanged. `main.rs`: one more field in the presence state.

**Earlier wording.** This entry replaced 53 sections on 2026-12-26; 36 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2039-visionclaw-dev-mode-lan-local-bypass.md`; a pointer elsewhere in this record to a re-verification means that text.
