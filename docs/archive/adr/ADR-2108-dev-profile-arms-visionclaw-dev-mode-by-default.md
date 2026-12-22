---
id: ADR-2108
title: Dev compose profile arms VISIONCLAW_DEV_MODE by default
date: 2026-09-08
decision_status: superseded
implementation_status: complete
activation_status: staged
supersedes: []
superseded_by: [ADR-2039]
verified_commit: ed35652a5e504542ae144176a33f78690c42772e
verified_paths: [docker-compose.unified.yml, src/utils/auth.rs, src/settings/auth_extractor.rs, xr-client/scripts/graph_scene.gd, xr-client/scripts/hud.gd]
owner: jjohare
review_trigger: any change to the dev compose environment block, dev_full_bypass_active, enforce_release_env_hygiene, or the XR client's _auth_headers / _on_physics_completed
repo: visionclaw
---

# ADR-2108 — Dev compose profile arms VISIONCLAW_DEV_MODE by default

## Context
ADR-2039 added `VISIONCLAW_DEV_MODE`, the peer-agnostic full auth bypass built
for the HP headset, but left it default-off (`${VISIONCLAW_DEV_MODE:-0}` in the
dev service). On 2026-09-08 the dev backend (`visionclaw_container`) was observed
running with the flag at `0`. Every server-routed HUD write from the headset —
View 3D/Flat, Hierarchy, Shells, Spread, Planes, Radial, Layout Mode, Reset —
was therefore rejected: the client's dev-bearer fallback needs a loopback peer
(the HP never is, ADR-2012), and no power-user `XR_NOSTR_SECRET` was provisioned.
The client dropped each rejection into `push_warning`, invisible in-headset.
Client-side buttons (Edges, Node size, Fold, type toggles) kept working, which
is the fingerprint of an auth gate rather than a dead HUD.

## Decision
1. The `dev` compose service defaults `VISIONCLAW_DEV_MODE` to `1`
   (`${VISIONCLAW_DEV_MODE:-1}`). `launch.sh up dev` therefore boots an armed
   dev backend; the operator opts **out** with `VISIONCLAW_DEV_MODE=0`. The
   scoping is unchanged: the line lives in the dev service only, never in the
   `*common-environment` anchor or the production service; release binaries
   still `#[cfg]`-strip the codepath and hard-fail boot on the var's presence.
2. The XR client surfaces a rejected server write instead of swallowing it:
   `graph_scene._describe_write_failure` names the HTTP status, the credential
   path used, and the remedy (`VISIONCLAW_DEV_MODE=1` on the dev backend, or a
   power-user `XR_NOSTR_SECRET`); `hud.flash_notice` shows it on the persistent
   bottom strip on every tab, and the Graph-tab status line appends it.

## Consequences
- A dev backend is admin-for-everyone by default. This is the intended posture
  of ADR-2039 (the LAN is the trust boundary), now the default rather than an
  opt-in; the dev port must never be exposed beyond the trusted LAN. The boot
  banner remains loud.
- ADR-2039's "default OFF" clause is amended (note appended there); its
  compile-gate, boot-refusal and `.env`-sharing caveat are untouched.
- An explicit `VISIONCLAW_DEV_MODE=0` in the project `.env` still wins over the
  compose default (compose interpolation reads it), so a deliberately hardened
  dev host stays hardened.
- The next auth misconfiguration is diagnosable from inside the HMD.

## Verification
- `docker exec visionclaw_container env | grep VISIONCLAW_DEV_MODE` returned `0`
  before the change (2026-09-08); the compose default is now `:-1`.
- Server codepaths unchanged and already unit-tested
  (`dev_full_bypass_respects_env_flag`, `src/utils/auth.rs`).
- Client: `xr-client/tests/unit/test_write_denied_notice.gd` (gate reopens,
  stage discarded, remedy recorded on 401/403/transport failure, cleared on 2xx)
  and `test_hud_tabs.gd::test_flash_notice_overrides_hint_then_expires` /
  `test_key_tab_lists_swatch_rows`. GUT runs in CI / a live Godot session (no
  Godot binary in the authoring container).
- Runtime confirmation pending: after `launch.sh up dev`, the boot banner reports
  dev mode armed and an unauthenticated `PUT /api/settings/physics` from a
  non-loopback peer returns 2xx; then a View 3D/Flat press on the HP headset
  flips the button face. Populate `verified_commit` on that receipt.

## Disposition — 2026-10-02

- **Suitability:** fits, as a dev-only default. The revision the triage asked for is supplied by the owner (below) and recorded in the amendment that follows.
- **Priority:** P1 — this cycle (§9 demonstrator path on the owner's own rig). It is no longer a Track C or CY-C item.
- **Owner decisions 2026-10-02, Q1 and Q3:** client hardware runs the **prod profile**. The Trust residential is never brought up with `launch.sh up dev`, so the "LAN is the trust boundary" premise never reaches a client's network. The headset there writes with an Owner/Admin `XR_NOSTR_SECRET` over NIP-98, which validates behind the prod nginx since `e7e6b61d8`.
- **Why:** On the owner's own rig the decision stands. `docker-compose.unified.yml:90` reads `${VISIONCLAW_DEV_MODE:-1}`, and the XR write-denied notice shipped in `a37433f5d`. Since `e7e6b61d8` the notice names an Owner/Admin key as the remedy and marks dev mode as dev-only. The prod path forbids the flag (`scripts/launch.sh:165`).
- **Next:** Take the joint runtime receipt with ADR-2039 on the dev rig. The record is then ready to accept.

## Amendment — 2026-10-02 (owner decision, Q1)

Decision 1 applies to the owner's own development rig only. A deployment on client hardware, starting with the Trust residential, uses the prod profile (`launch.sh up prod`), where `VISIONCLAW_DEV_MODE` is refused at launch and at boot. The armed-by-default dev profile must never be brought up on a client's network.

## Amendment — 2026-10-02 (owner decision, R2): the Trust box is LAN-only

The owner said: "Yes: the Cloudflare tunnel may stay down. The Trust box is LAN-only." The Q1 amendment above still holds: client hardware runs the prod profile, and `VISIONCLAW_DEV_MODE` is refused there. R2 adds that the prod profile on the Trust box has no Cloudflare tunnel and no public hostname. The headset reaches the backend at `ws://<host>:3001` on the LAN and signs every write with NIP-98 (Q3). This closes the open question in host `docs/TODO-unified.md` §CY-C.

"LAN-only" does not bring back this record's dev premise, that "the LAN is the trust boundary". The prod profile authenticates every write whatever the network, so on the Trust box the LAN is a reachability boundary, not an authentication boundary.

**Known defect, recorded and not fixed:** `launch.sh up prod` refuses an `.env.prod` without a concrete `CLOUDFLARE_TUNNEL_TOKEN` (`scripts/launch.sh:173`). It also always brings up `cloudflared` under the `prod` profile (`scripts/launch.sh:684-685`, `docker-compose.unified.yml:271-292`). The prod profile therefore cannot start tunnel-less as it stands. Tracked as CY-C-D1 in `docs/TODO-unified.md`, with its exit test.

## Superseded — 2026-11-17 (owner ruling, 2026-11-16)

On 16 November 2026 the owner accepted ADR-2039 as amended and ruled that this record is superseded by it: the dev bypass is off unless the operator sets `VISIONCLAW_DEV_MODE=1`, and the dev service's ports bind to loopback unless the operator sets `VISIONCLAW_BIND`. Decision 1 above (the `:-1` default) is reversed on `main` (`docker-compose.unified.yml:126` reads `:-0`; lines 247-248 bind `${VISIONCLAW_BIND:-127.0.0.1}`; merge `c888bf83f`). Decision 2 (the XR client's write-failure notice) is not reversed. Residue: a dev container started before that change still runs armed; it needs recreating. The original text above is unchanged.

## Re-verification — 2026-11-20

Re-verified 2026-11-20 at b188b0397 (record superseded by ADR-2039; note only): `git diff c143ef890..b188b0397 -- src/utils/auth.rs xr-client/scripts/graph_scene.gd`. `auth.rs` gains the proxy-hop check and ADR-2205 session-key scope; `graph_scene.gd` loses an unused constant. Neither touches `dev_full_bypass_respects_env_flag` or the default this record once set; the arming default is ADR-2039's.

## Re-verification — 2026-12-20 (`94038d579`)

**Re-verified 2026-12-20 at `94038d579`** (record superseded by ADR-2039; note only): `git diff b188b0397..a33927b16 -- docker-compose.unified.yml` (commits `fbb46da25`, `e067fac18`). The compose change is the removal of the dev service's `agentbox/schema` bind mount (ten lines), the `loom` port bind `${LOOM_BIND:-127.0.0.1}` and the `codescape` scene repoint; the dev service's `VISIONCLAW_DEV_MODE` line is not touched. Decision 1 (the `:-1` default) remains reversed on this tree, as the 2026-11-17 supersession note records: `docker-compose.unified.yml:126` reads `"${VISIONCLAW_DEV_MODE:-0}"` and the dev ports are published on `${VISIONCLAW_BIND:-127.0.0.1}` at `:237-238` (the 2026-11-17 note's `:247-248` are now `:237-238`). Decision 2 (the XR client's write-failure notice) is unchanged: `xr-client/scripts/graph_scene.gd` (`_describe_write_failure` `:2912`) and `hud.gd` (`flash_notice` `:2122`) are untouched in the range, as are `src/utils/auth.rs` and `src/settings/auth_extractor.rs`. The supersession stands and the arming default is ADR-2039's. Read from the diff and source only. Nothing in `a33927b16..94038d579` is the golden-thread branch `fix/golden-thread-2026-12-20` (estate audit 2026-12-20) touches these governed paths.

## Re-verification — 2026-12-20 (`6a498d9a7`)

`xr-client/scripts/hud.gd` (and `scenes/HUD.tscn`) changed only in the intervention panel (`c908096d5`): an attribution notice label, a decide body carrying the outcome alone, and an outcome notice. Nothing this record governs is touched. **Decision unaffected.**

## Re-verification — 2026-12-20 (`aafb185d2`)

Governed change in `4c772288d..aafb185d2` (branch `fix/golden-thread-2026-12-20`, ADR-2233): `xr-client/scripts/hud.gd` changed only in the intervention panel: the notice now says decisions are signed by the human's own signer, the intent goes to `/api/broker/cases/{id}/signer-decisions` with the action and the human's own reasoning, and the HUD polls and shows the signer states. Note (ADR-2233): while this profile arms `VISIONCLAW_DEV_MODE`, headset signing through NIP-46 is unavailable (the bypass identity is not a key). The decision holds.

## Re-verification — 2026-12-20 (`91313d934`)

Governed change in `51982453a..91313d934` (branch `fix/golden-thread-2026-12-20`, estate audit wave 2):

- `src/utils/auth.rs` (`b4b9f7dbe`): `resolve_access_level` now delegates to a new `access_level_from(store, pubkey, is_power_user)` with the same rule (stored role, else Admin for a configured power user, else the store's default), so the `/wss` credential check in `socket_flow_handler::ws_auth` resolves roles exactly as REST does. No gate, bypass or level mapping changes.
- `xr-client/scripts/hud.gd` (`3d0ca99fc`) gains a reasoning line and an on-screen keyboard (a second `OnscreenKeyboard` instance) in the intervention panel, so the human can type the reasoning sent with a headset decision; nothing else in the file changes. Not run (no Godot here).

The decision holds.

## Re-verification — 2026-12-21 (`c7a362f84`)

Governed change in `83aed36f9..c7a362f84` (branch `fix/golden-thread-2026-12-20`, fixes after an independent review, w11):

- `xr-client/scripts/hud.gd` (`f8c55fa0f`): a pairing-code request and notice for an unpaired headset (ADR-2233 note of 2026-12-21); development-mode arming is untouched. Not run (no Godot here).

The decision holds.

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `c7a362f84..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `xr-client`: buttons take their press mode from `XRTheme.press_fire`, five scene buttons carry `action_mode = 0`, and the hand that clicked the radial menu stays claimed until its trigger is released (ADR-2033).

The dev-mode default is untouched. The decision holds.

## Archived — 2026-12-21

Superseded by ADR-2039: the development bypass is off unless the operator sets it (owner ruling, 2026-11-16). The truth now lives in: [ADR-2039](../../adr/ADR-2039-visionclaw-dev-mode-lan-local-bypass.md). The text above is unchanged. This is the coordinator's recommendation, applied under the owner's general instruction; the owner may reverse it.

## Re-verification — 2026-12-22 (`a12e720ee`)

Governed change on branch `feat/adr-followups-b-2026-12-21` (w42), from `57e2960d6`: `xr-client/scripts/graph_scene.gd` (`a12e720ee`): `_on_graph_text` gains one arm, which shows the message of a `layoutWriteRefused` frame in the HUD's notice strip. What the development profile arms is untouched. Read only: no Godot binary was available to run the headset tests.

**The decision holds.** Checked by reading the diff and by the runs recorded in ADR-2221's amendment of 2026-12-22.
