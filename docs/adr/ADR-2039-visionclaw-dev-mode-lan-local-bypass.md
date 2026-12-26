---
id: ADR-2039
title: "VISIONCLAW_DEV_MODE — a peer-agnostic LAN-local full auth bypass for a 100%-local dev headset"
date: 2026-09-01
decision_status: accepted
implementation_status: partial
activation_status: staged
supersedes: [ADR-2108]
superseded_by: []
verified_commit: 530709ae76e8990342f58e0067a5c5d7692399cc
verified_paths: [src/utils/auth.rs, src/settings/auth_extractor.rs, src/handlers/socket_flow_handler/filter_auth.rs, src/main.rs, docker-compose.unified.yml, env.example, env.development.template]
owner: jjohare
review_trigger: any change to verify_access, the dev-auth feature gates, enforce_release_env_hygiene, the WS authenticate handler, or the dev compose environment block
repo: visionclaw
domain: SECURITY-profiles
lineage: ADR-06 §D11 (release refuses dev env/argv), ADR-2012 (Bearer dev-session-token triple-gated to loopback+opt-in), ADR-2037 (release images built without dev-auth, CI-asserted), ADR-142 (RBAC lattice), ADR-060 (pubkey visibility filter).
---

# ADR-2039 — VISIONCLAW_DEV_MODE: a peer-agnostic LAN-local full auth bypass for a 100%-local dev headset

## Context

The XR headset runs entirely on the LAN: the Godot client on HP-Desktop connects
over the 25 G rail to the backend in `visionclaw_container` (`ws://192.168.2.132:4000`).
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
`AccessLevel` (incl. WriteGraph/Admin). The same grant is mirrored at the two
auth decision points that do not route through `verify_access`: the settings
`FromRequest` extractor (`try_dev_bypass`) and the WebSocket `authenticate`
handler (which grants `is_power_user` when the client sends its `authenticate`
frame — the Godot client always does — so the owner's private nodes render and
WS-side writes are ungated). The REST 403-ing HUD buttons (layout-DAG, 3D-view,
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

## Re-verification — 2026-11-20

Re-verified 2026-11-20 at b188b0397: `git diff c143ef890..b188b0397 -- src/utils/auth.rs`. The change is the proxy-hop check in `dev_bypass_permitted` (`0df0fce98`) and the ADR-2205 session-key scope; it does not touch the arming rule this record decides (`dev_full_bypass_active`, `VISIONCLAW_DEV_MODE` accepted only as `1`/`true`, default off) or the loopback port binding in `docker-compose.unified.yml`. The dev token bypass this record calls LAN-local is now additionally refused for a proxied request whose forwarded client is not loopback (see ADR-2012, same date). Decision holds.

## Re-verification — 2026-11-21 (`745a46f12`)

Governed-path change since `b188b0397`: `src/main.rs` drops the unused `EventBus` it handed to `PhysicsService::new` (CD-F1); nothing in this record's boot, profile or auth path moved. Re-run: `git diff b188b0397..745a46f12 -- <verified_paths>`. **Decision unaffected.**

## Re-verification — 2026-12-20 (`94038d579`)

**Re-verified 2026-12-20 at `94038d579`.** `git diff 745a46f12..a33927b16 -- docker-compose.unified.yml env.example env.development.template` (commits `fbb46da25`, `e067fac18`). Governed changes: `docker-compose.unified.yml` drops the dev service's `agentbox/schema` bind mount (ten lines, so the anchors this record gives for the dev service move up by ten), binds `loom` to `${LOOM_BIND:-127.0.0.1}` and repoints the `codescape` estate scene; `env.example` (`:163-165`) and `env.development.template` (`:364-366`) each gain a three-line comment on `STRATUM_DECISIONS=local`. Neither env file touches the dev-mode documentation. The two conditions of the 2026-11-16 owner ruling are still met in source. Anchors at `a33927b16`: `VISIONCLAW_DEV_MODE: "${VISIONCLAW_DEV_MODE:-0}"` at `docker-compose.unified.yml:126` (unchanged); the dev ports are `${VISIONCLAW_BIND:-127.0.0.1}:...:3001` and `...:4000` at `:237-238` (the record's "lines 247 and 248" are now `:237-238`); the lines that restore the LAN headset loop, `# VISIONCLAW_BIND=0.0.0.0` and `# VISIONCLAW_DEV_MODE=1`, remain at `env.example:71-72` and `env.development.template:113-114`; the `dev_full_bypass_active` arming code (`src/utils/auth.rs:116`, release stub `:129`) and the `SUSPECT_ENVS` entry (`src/main.rs:132`) are unchanged in the range, as is `scripts/launch.sh:205`'s refusal of `VISIONCLAW_DEV_MODE` in `.env.prod`. The decision holds. `activation_status: staged` is left as it is: no running container was inspected. Read from the diff and source only. Nothing in `a33927b16..94038d579` is the golden-thread branch `fix/golden-thread-2026-12-20` (2026-12-20) touches these governed paths. Also in `a33927b16..94038d579` is the golden-thread branch `fix/golden-thread-2026-12-20` (2026-12-20): the dev-mode principal (`DEV_MODE_PUBKEY`) is not a key, so a decision made under the LAN bypass is recorded unattributed and writes nothing back, on every decide route and on `/api/ingest/writeback`.

## Re-verification — 2026-12-20 (`6a498d9a7`)

`src/main.rs` changed only in how the briefing service's Management API client is built: with `MANAGEMENT_API_HOST` unset it is an explicit disabled client instead of one aimed at the retired `agentic-workstation` host (`6a498d9a7`). The security-profile, dev-mode and boot-assertion code this record governs is untouched. **Decision unaffected.**

## Re-verification — 2026-12-20 (`aafb185d2`)

Governed change in `4c772288d..aafb185d2` (branch `fix/golden-thread-2026-12-20`, ADR-2233): `src/main.rs` adds one start-up check after the effective-profile assertion (`signed_decision::startup_check_or_exit`: an unknown approver-roster label, a malformed entry, or agent-only sign-off turned on in production without its acknowledgement exits 2; otherwise one log line when agent-only sign-off is enabled) and one request-timeout override for `/api/broker/headset-signer/pairings` (110 s). The dev-mode bypass is unchanged. Note (ADR-2233): under the bypass every request is `dev-mode-local-admin`, which is not a key, so headset signer pairing and headset decision intents are refused while it is on. The decision holds.

## Re-verification — 2026-12-20 (`91313d934`)

Governed change in `51982453a..91313d934` (branch `fix/golden-thread-2026-12-20`):

- Socket handlers (`b4b9f7dbe`, register VCX-01): every `/wss` carrier (signed subprotocol, bearer token, dev-only `?token=`, the `authenticate` frame) now extracts a credential and calls one shared check, `ws_auth::verify`, which also resolves the caller's role from the role store as REST does. Drag frames need `WriteGraph`; pin and unpin need `WriteGraph` and the power-user flag, as `/api/physics/nodes/pin`. A Viewer can no longer drag or pin over the socket. The dev-only paths (`dev-session-token`, `VISIONCLAW_DEV_MODE`, `ALLOW_INSECURE_DEFAULTS`) are unchanged and still behind `cfg(any(debug_assertions, feature = "dev-auth"))`; the duplicate dev `?token=` read after the upgrade is removed.
- `src/main.rs` changed only by a three-line comment in `91313d934` (the nostrconnect start and status routes keep the 30 s default timeout).
- `src/utils/auth.rs` (`b4b9f7dbe`): `resolve_access_level` now delegates to a new `access_level_from(store, pubkey, is_power_user)` with the same rule (stored role, else Admin for a configured power user, else the store's default), so the `/wss` credential check in `socket_flow_handler::ws_auth` resolves roles exactly as REST does. No gate, bypass or level mapping changes.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`4c284ab5f`)

Governed change in `11043e11f..4c284ab5f` (branch `fix/golden-thread-2026-12-20`):

- `src/main.rs` (`c1a28e949`): `signed_decision::startup_check_or_exit` (the approver-roster and agent-only sign-off check) moved from after the application state to straight after environment validation and logging, so a refused start touches no store or device; `tests/startup_refusals.rs` runs the binary to show it. Nothing else in the file changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `4c284ab5f..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `src/main.rs`: the briefing service, the bead publisher and their route registration are gone (ADR-2085), and one comment changed. Socket handlers: a session now also carries what it may be sent of a restricted broadcast, computed from its server-side access level (ADR-2136). Authentication itself is unchanged.

The full bypass still signs in as the development administrator, and counts as a power user for the restricted frames. The decision holds.

## Re-verification — 2026-12-22

Governed change on branch `feat/revive-and-archive-2026-12-21`, up to `0e5a7247f`: `src/main.rs` no longer lists the `/api` routes: the same registrations, in the same order and inside the same `PublicDemoGuard` and `RbacGate`, are in `src/api_routes.rs`, less the two MCP relay routes, which are deleted. It also reads the XR room settings (`PresenceRoomSettings::from_env`) when it builds the presence state. The bypass and its boot refusal are untouched. ADR-2108, which this record supersedes, is now in `docs/archive/adr/`. **The decision holds**. Checked by reading the diff; the server library tests at the same code pass except the 35 that need a GPU here and two caused by the build directory, which pass outside it.

## Re-verification — 2026-12-22 (`a12e720ee`)

Governed change on branch `feat/adr-followups-b-2026-12-21`, from `57e2960d6`: `src/handlers/socket_flow_handler/filter_auth.rs` (`33aeaec2a`): the authenticate frame also records whether the identity came from the development token. The full development bypass still gives its fixed key Admin: drags now read the role per message through `effective_access_level`, which grants that key Admin while the bypass is active.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff and by the runs recorded in ADR-2221's amendment of 2026-12-22.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `ed35652a5..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `src/main.rs`: the `/api` route table moved to `src/api_routes.rs` unchanged except that the retired briefing routes are gone, and presence rooms take their settings from the environment. The start-up checks, security headers and gate order are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-22 (`bf02b0977`)

`src/main.rs` gains the `SignedBody` middleware, innermost on the application (ADR-2002, 2026-12-22), and the routes outside `/api` move from it to `api_routes::configure_root` without change. `src/utils/auth.rs`: `nip98_request_url` now builds the signed address from the server's configured origins (`src/utils/public_origin.rs`) instead of the request's `Host`; its proxy tests sign the address a client dials. The bypass and its compile-time fence are unchanged. The decision holds.

## Re-verification — 2026-12-22 (`e2d81189c`)

`filter_auth.rs`: a development sign-in by frame clears what the socket is watched for, so it is not closed for a real user's lost session. `main.rs`: as recorded in ADR-2002. The bypass, its gates and its default (off) are unchanged; for `/api` sockets see the note in ADR-2012. The decision holds. Checked by reading the diff; the server library tests pass except the 35 that need a GPU or freshly compiled kernels here.

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `5b27585e1..fc5075037`:

- `src/handlers/socket_flow_handler/filter_auth.rs`: the socket branch's change, which its own note in this record describes; the merge altered nothing in it; formatting only.
- `src/main.rs`: the socket branch's change, which its own note in this record describes; the merge altered nothing in it.
- `src/settings/auth_extractor.rs`: the loopback development token signs in as the fixed development user, never as one a header names, and a session is found by its token alone; the LAN-local bypass this record decides, its switch and its release stub are untouched.
- `src/utils/auth.rs`: the socket branch's change, which its own note in this record describes; the merge altered nothing in it.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verification — 2026-12-22 (`24013ddff`)

The pod, socket and command changes of `fix/socket-followups-2026-12-22` are merged with the published main. Governed changes:

- `src/main.rs`: start-up claims the pod store as well as the data directory, and the binary has two commands, `fold-respelt-keys` and `root-access-rule`, which run before the server starts and only print unless given `--apply`; any other first word that is not a flag is refused with exit code 2. The bypass, its switch and its release stub are untouched.

**Not checked clause by clause** (corrected 2026-12-26). At this commit the server library's tests gave 2273 passed and 35 failed, the tests that need a GPU and fail by the same name before this work.

## Re-verification — 2026-12-23 (`2a820b9ce`)

Governed changes in `c108c4b97..2a820b9ce`, branch `revamp/server-truth`: `src/main.rs` no longer loads an ontology graph that it threw away, and no longer registers `SemanticService`. The bypass, its switch and its release stub are untouched. **The decision holds.**

## Re-verification — 2026-12-23 (`1b3873f23`)

Branch `revamp/stream-delivery`. Governed changes since `24013ddff`:

- `src/handlers/socket_flow_handler/filter_auth.rs`: `handle_filter_update` reads an optional `topologyRevision` and leaves an unstated linked-page scope alone. `handle_authenticate`, which holds the bypass, is identical (compared with `origin/main` by diff).

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff of the governed paths. At this commit the server library's tests gave 2322 passed, 0 failed, 30 ignored.

## Re-verification — 2026-12-23 (`04e751249`)

`src/settings/auth_extractor.rs`: a signed caller's power-user standing comes from the stored role, and a refusal answers 403. `try_dev_bypass` and its compile-time and run-time conditions are unchanged. The decision holds. Checked by reading the diff.

## Re-verification — 2026-12-23 (`8c2dfb76c`)

`src/settings/auth_extractor.rs`: the caller also carries whether its key is on the power-user list, which pinning asks; the development bypass sets it, as it did before. The conditions of `try_dev_bypass` are unchanged. The decision holds. Checked by reading the diff.

## Re-verification — 2026-12-23 (`79ce9dde5`)

The merged tree of the revamp branches. `src/settings/auth_extractor.rs` and `src/handlers/socket_flow_handler/filter_auth.rs`: the merge brings in the stored-role and sign-in changes made on the branches. `try_dev_bypass` and its compile-time and run-time conditions are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no test was run for this stamp.

## Re-verification — 2026-12-23 (`22ae8dbfa`, presence)

Governed change on branch `revamp/presence`: `src/main.rs` gives the presence rooms' admission the role store the server already opened (ADR-2236): one argument, after every check this record describes. The bypass is unchanged, and it opens no presence room: admission looks only at the key and its stored role.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff against the Decision; no headset or live server was used.

## Re-verified 2026-12-23 (`753963027`, access follows the stored role)

Compose's default role is Viewer and the request extractor derives the pin right from the role (ADR-2245). The bypass itself is untouched.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-23 (`22ae8dbfa`, presence)

Governed change on branch `revamp/presence`: `src/main.rs` gives the presence rooms' admission the role store the server already opened (ADR-2236): one argument, after every check this record describes. The bypass is unchanged, and it opens no presence room: admission looks only at the key and its stored role.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff against the Decision; no headset or live server was used.

## Re-verified 2026-12-23 (`6581f3852`, withdrawn features)

The features withdrawn by ADR-2247 left these paths, and `revamp/land` was merged. What this decision relies on is still there; this branch only deletes in these files.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server, GPU and client suites pass.

## Re-verified 2026-12-23 (`ac6e13bec`, presence and the access rules together)

`main.rs` passes the role store to the presence rooms' admission rule, one added argument (ADR-2236). The LAN and local bypass and its rules are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading both sides' diffs in the merged tree; the server workspace tests gave 4,674 passed, 0 failed, 162 ignored.

## Re-verified 2026-12-24 (`ec0f1129d`, ADR-2260)

`filter_auth.rs`: a sign-in that is only asserted, the development bypass included, gives its socket no key for the presence rooms, so the bypass opens no room. What it grants otherwise is unchanged. `main.rs`: one more field in the presence state.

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

## Re-verified 2026-12-24 (`4237fed0b`, ontology totals)

Totals over the whole ontology store go to those who see all of it.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`62ac01204`, Totals over the whole graph go only to who sees it)

Reports are refused while no page is loaded; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`cde8366c5`, reading the environment)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`bafa13cc0`, unreadable settings are named by their place)

The .env reader, two argument checks and the help of the vault commands changed; no setting has another meaning.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`f8e2f39f7`, The fourth candidate)

Its parts together; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`fcd363ca7`, The fourth candidate)

Its parts together; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`e79776fe9`, A read that a sync overtakes)

ADR-2040 gains the rule; elsewhere no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`d9ac27fcc`, Pin the order in which an ontology read notes the last addition)

The mark is noted before the record is read, and a test holds it there. The refusal over HTTP and the socket says that the classes changed and to ask again.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`7b935acf5`, ADR-2267)

`src/main.rs` no longer builds `OntologyMutationService`, and step 2 of the start-up load no longer seeds the graph from the markdown mirror. No environment check, profile, authentication or bind step changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`86e89e892`, ADR-2267 merged with main)

The merge joins two sides that were each verified above. In `src/main.rs` this branch removes the graph seed from the mirror and `OntologyMutationService`; main tells the sync service where the mirror lies. The bypass is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`790974b74`, server-tidy with the fifth candidate)

`main.rs`: the start-up seed from the markdown mirror and the service nothing called are gone; the server still says it is degraded if its store cannot be read. The bypass and its conditions are as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff to main.

## Re-verified 2026-12-24 (`09f5893dc`, Survive a missing card, and remove what nothing filled or proved)

Asking the driver for a card returned a panic where there is none; it is an error now, so the server goes on running. The layout stands still without a card: there is no CPU fallback. GET /api/pages and the metadata actor are gone: nothing ever filled it (ADR-2254). So is a test that compared two times of a few milliseconds and said nothing of our code.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`3c5c8674c`, Sixth candidate)

Five reviewed branches together: private names in titles, ontology classes during a sync, figures nobody measures, one ingest path, and the unused pages route. The combination was reviewed and tested at a358dab17.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 10 clauses hold, 2 differ, 0 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

34 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- Under the bypass the owner's private nodes do not render: the visibility filter goes by the owner's key alone (`visibility_filter.rs:131`) and the bypass has a key of its own. (VC-RECORDS-WORDING)
- There are more than two places that grant the bypass by themselves; the speech socket and the memory cloud do too. (VC-RECORDS-WORDING)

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

## The owner's answers, 2026-12-26 at `9ec74c381`

`env.example` changed in one variable: `FORCE_FULL_SYNC` is 0 and has a comment. The clause that rests on this file, that it documents the two opt-in lines for the headset on the local network, was read again: those lines are unchanged. It holds.

## Re-verified 2026-12-25 (`26c2dd004`, what became of a spoken task)

`main.rs` puts one more filter on the log (`log_filter.rs`), which only takes lines away. The bypass is untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`e735fb4ac`, unused voice modules deleted)

Three unused voice modules are deleted (ADR-2238). `env.example` no longer names their Jev item in two comments; no variable changed.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`src/main.rs` adds one filter to the log, and `env.example` drops the voice item from comments on Jev. The bypass, its compile-time gate and the refusal at the start did not change; the speech socket keeps its own grant behind the same gate. The two differences recorded on 2026-12-26 stand. The other clauses hold.

## Re-verified, 2026-12-26 at `530709ae7`

`main.rs` gives the log's writer one more step (`log_filter::without_case_names`), which replaces the class in the id of an elevation case. The bypass and its banner did not change.

**Not checked clause by clause.** Checked by reading the diff against the decision.
