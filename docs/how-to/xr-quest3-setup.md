---
title: Quest 3 & Desktop-VR Setup
description: Install and connect the VisionClaw Godot 4.8-beta2 OpenXR client — side-load the native APK onto a Meta Quest 3 or run on a desktop-tethered OpenXR headset, pin TLS certificates, pair a NIP-46 signer, and enter a shared room.
category: how-to
---

# Quest 3 & Desktop-VR Setup

> [VisionClaw Docs](../README.md) · [Visualisation System](../visualisation/README.md) · [How-To Guides](README.md)

The VisionClaw XR client is a **Godot 4.8-beta2 + `godot-rust` + OpenXR** project under `xr-client/` (`xr-client/project.godot`, pinned to `gl_compatibility` on both desktop and mobile per [ADR-2032](../adr/ADR-2032-godot-native-compatibility-renderer.md) and [ADR-2165](../adr/ADR-2165-the-xr-client-targets-godot-4-8-beta.md)). It ships to two surfaces from the same project:

- **Standalone Meta Quest 3** — a side-loaded native APK (`package/unique_name="uk.xrsystems.visionclaw.xr"`, `xr-client/export_presets.cfg`), supporting both controllers and bare-hand tracking ([ADR-2242](../adr/ADR-2242-bare-hands-drive-the-controller-path-on-the-quest.md)).
- **Desktop-tethered OpenXR headset** — run from Godot 4.8-beta2 or an exported binary on Linux/workstation with SteamVR or Monado (for example VIVE Pro).

The legacy browser WebXR path is retired ([ADR-2081](../adr/ADR-2081-remove-dead-browser-xr-surface.md)). Once you are connected, see [Immersive XR Controls](features/immersive-controls.md) for every controller, bare-hand, volume, and HUD binding.

---

## Endpoints & concurrent backends

The client connects to VisionClaw over WebSockets and REST, and can optionally attach a second concurrent read-only connection to **Codescape** ([ADR-2159](../adr/ADR-2159-the-xr-client-holds-one-backend-connection-per-content-source.md)):

| Purpose | Path | Environment / default |
|---|---|---|
| Graph stream (V5 binary + control) | `/wss` | `XR_BACKEND_WS` (default `ws://localhost:4000`) |
| Presence stream (`0x43` poses, NIP-98 room sign-in) | `/ws/presence` | same base as `XR_BACKEND_WS` |
| REST (fold, layout, expand, pattern query, signer decisions) | `/api/…` | derived HTTP/HTTPS base |
| Optional Codescape code-graph stream | `/codescape/wss` | `XR_CODESCAPE_WS` (read-only volume + cross-volume links) |
| Optional Gaussian splat scenes | `/api/splats/…` | `XR_SPLATS=1` or **Show › Boxes › Scanned scene** |

All WebSockets go through `rustls` (`xr-client/rust/src/secure.rs`, [ADR-2246](../adr/ADR-2246-the-headset-encrypts-every-connection-and-pins-a-self-signed-server.md)). Public-CA HTTPS/WSS certificates work automatically; for self-signed local servers, the headset prompts you once to verify and pin the SHA-256 fingerprint (stored in `user://headset.cfg`). Plain `ws://` is allowed on local LANs with a visible *"Not encrypted"* warning, and sensitive actions (voice task submission, remote signing) require encryption.

---

## Prerequisites

| Requirement | Notes |
|---|---|
| VisionClaw backend reachable from the headset | Must serve `/wss`, `/ws/presence`, and `/api/*` |
| **Quest path:** Meta Quest 3 (Horizon OS ≥ 71) with Developer Mode enabled | Supports controllers and bare-hand tracking |
| **Quest path:** `adb` on your workstation | `apt install android-tools-adb` / `brew install android-platform-tools` |
| **Desktop-VR path:** OpenXR headset + runtime | SteamVR or Monado |
| **Build from source:** Godot **4.8-beta2** + Android export templates + Rust toolchain | Only needed when building locally instead of installing a release APK |

---

## Step 1 — Verify the backend and public origins

Verify that both sockets upgrade cleanly before putting on the headset:

```bash
curl -k -i -H "Connection: Upgrade" -H "Upgrade: websocket" \
  -H "Sec-WebSocket-Version: 13" \
  -H "Sec-WebSocket-Key: $(openssl rand -base64 16)" \
  http://your-host:4000/wss

curl -k -i -H "Connection: Upgrade" -H "Upgrade: websocket" \
  -H "Sec-WebSocket-Version: 13" \
  -H "Sec-WebSocket-Key: $(openssl rand -base64 16)" \
  http://your-host:4000/ws/presence
```

### Tell the server which address headsets dial ([ADR-2264](../adr/ADR-2264-a-room-sign-in-names-its-server-and-room.md))

Headsets sign a NIP-98 event naming the exact address they dialled, the room URN, and the server's challenge nonce. Set `VISIONCLAW_PUBLIC_ORIGINS` in the server's `.env` and restart:

| Where the headset is | `VISIONCLAW_PUBLIC_ORIGINS` | Headset's `XR_BACKEND_WS` |
|---|---|---|
| Another machine on the network | `https://192.168.1.20:3001` (or `http://…`) | `wss://192.168.1.20:3001` (or `ws://…`) |
| Same machine, direct backend | *(not needed)* | `ws://localhost:4000` |
| Same machine, through nginx | `http://localhost:3001` | `ws://localhost:3001` |
| Same machine, backend in Docker | Host LAN address (container cannot verify `localhost`) | Host LAN address |

List multiple addresses separated by commas. The headset holds only a device key (`XR_NOSTR_SECRET` or an Android-generated key stored on device); your key must hold an assigned role on the server to enter a presence room ([ADR-2236](../adr/ADR-2236-presence-rooms-admit-only-keys-with-a-role.md)).

---

## Step 2 — Desktop-VR path

1. Start SteamVR or Monado and wear the headset.
2. Build the Rust extension (`xr-client/rust/`) and launch `xr-client/` in **Godot 4.8-beta2** (or use `xr-client/tools/live.sh` for the workstation workflow).
3. Configure `XR_BACKEND_WS` (and optionally `XR_CODESCAPE_WS`) or enter the server address inside **Settings › Server**.

Jump to [Step 5 — First session](#step-5--first-session).

---

## Step 3 — Build the Quest APK (skip if using a pre-built APK)

```bash
# Install Godot 4.8-beta2 and matching Android export templates
mkdir -p xr-client/export
godot --headless --path xr-client \
  --export-release "Quest 3 arm64" export/visionclaw-xr.apk

ls -lh xr-client/export/visionclaw-xr.apk
```

*(See `xr-client/tools/export.sh` and [XR Client Spec](../XR-client.md) for cross-compiling the `arm64-v8a` `godot-rust` shared library.)*

---

## Step 4 — Side-load onto Meta Quest 3

1. Enable **Developer Mode** in the Meta Horizon mobile app, connect via USB-C, and accept **Allow USB debugging?** inside the headset.
2. Install the APK:

```bash
adb devices
adb install -r xr-client/export/visionclaw-xr.apk
```

Launch **VisionClaw XR** from the Quest app library under **Unknown Sources**.

---

## Step 5 — First session

On boot (`xr_boot.gd`), the client probes OpenXR capabilities defensively ([ADR-2036](../adr/ADR-2036-defensive-openxr-boot.md)), opens `/wss` and `/ws/presence`, pins any self-signed local certificate you approve, and places the `Knowledge` and `Ontology` spatial volumes on a ring in front of you.

- **Six Places HUD ([ADR-2270](../adr/ADR-2270-the-headset-shows-six-places-mapped-to-the-shared-sections.md)):** Hold the **Menu** button for `0.6 s` (or hold an open bare palm facing your face for `0.6 s` on Quest) to summon the world-anchored HUD with six places: **Show · Find · Agents · Room · Layout · Settings**. Open **Settings › Help** for the live control cheat-sheet.
- **Try the basics:**
  - Click a node with **Trigger** to select; hold and move **Trigger** (past `0.3 s` / `5 cm`) to drag a node in live physics — releasing **returns it to the simulation** (it does not pin). Use both triggers to hold two distinct nodes simultaneously.
  - Open the **node wheel menu** to **Pin / Unpin for everyone**.
  - Squeeze **both Grips** (with no node held) to move, rotate, and scale the boxes or entered room.

### Multi-user presence (desktop + headsets)

Colleagues joining the same room from either another headset or a desktop browser (`RoomStrip`, [ADR-2260](../adr/ADR-2260-people-at-a-desk-and-in-headsets-share-a-room.md)) appear in the **Room** place (`in a headset` or `at a desk`). Headset peers appear as deterministic visor-and-hand avatars on the shared metric floor (`PeersRoot`), starting at least `0.9 m` apart (`StartSpot`). Both desk and headset selections/holds appear as glowing shells (`RoomMarks`) on the nodes you are also authorised to see.

### Pairing a NIP-46 remote signer ([ADR-2233](../adr/ADR-2233-custodial-approvers-and-headset-signing-through-nip-46.md))

The headset never holds your personal governance signing key. To approve or deny governance cases or submit voice-proposed agent tasks from XR:

1. In the desktop Control Centre, open the bottom-left **Headset Signer** chip (`HeadsetSignerPairing`).
2. Pair your Nostr `bunker://` remote signer with the headset's one-time 8-character device code.
3. On the headset, press **Approve** or **Deny** twice (two-press guard) under **Agents**; your remote signer prompts you to sign the kind-31403 event.

### Hold-to-Talk voice ([ADR-2262](../adr/ADR-2262-hold-to-talk-moves-the-wearer-and-nothing-else.md))

1. Ensure the server has `VISIONCLAW_ASR_URL` (and optionally `VISIONCLAW_TTS_URL` / `VISIONCLAW_TTS_VOICE`) configured and the headset connects over HTTPS/WSS.
2. Open **Settings › Voice & beat** and turn **Voice** on (it resets to off at every app start). Grant microphone permission when prompted.
3. Hold the right stick click (or **Hold to talk** button) for `>= 0.3 s`, speak a command such as `"help"` or `"fit view"`, and release.

*(Multi-user LiveKit voice calls between people are deferred under [ADR-2160](../adr/ADR-2160-a-space-call-is-a-livekit-room-admitted-by-the-presence-handshake.md).)*

---

## Troubleshooting

| Symptom | Likely cause | Fix |
|---|---|---|
| `adb install` → `INSTALL_FAILED_VERIFICATION_FAILURE` | Verify-apps-over-USB blocking a dev-signed APK | `adb shell settings put global verifier_verify_adb_installs 0`, then retry |
| `INSTALL_FAILED_UPDATE_INCOMPATIBLE` | Existing install signed with a different key | `adb uninstall uk.xrsystems.visionclaw.xr`, then reinstall |
| "Sign-in to the room refused" (`localhost` or host mismatch) | Address dialled by headset is missing from `VISIONCLAW_PUBLIC_ORIGINS` | Add the exact `scheme://host:port` to `VISIONCLAW_PUBLIC_ORIGINS` and restart the server |
| "Sign-in to the room refused" (clocks) | Headset and server clocks differ by > 60 s | Sync both clocks via NTP |
| "Server too old" | Server lacks ADR-2264 NIP-98 room sign-in | Update and redeploy the backend |
| Close code `4403` on `/ws/presence` | Device key has no role assigned on the server | Assign a role in desktop **People and roles** or server role store |
| Close code `4410` on `/ws/presence` | Another session with the same key replaced this one | Expected; client does not auto-reconnect |
| Desktop-VR: black view | OpenXR runtime not started before Godot | Start SteamVR or Monado first, then launch the client |

```bash
adb logcat -s visionclaw-xr                       # all Quest XR logs
adb logcat -s visionclaw-xr | grep -E 'ws|auth'   # network & auth logs
```

---

## See also

- [Immersive XR Controls](features/immersive-controls.md) · [Interaction, Pinning, Views & Collaboration](features/interaction-pinning-and-collaboration.md)
- [XR Architecture](../explanation/xr-architecture.md) · [XR Client Spec](../XR-client.md)
- [VisionClaw Visualisation System](../visualisation/README.md)
- **VisionFlow diagrams:** [VC-36 Godot XR Client](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/36-godot-xr-client.md) · [VC-49 Room Admission](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/49-room-admission.md) · [VC-72 Bare Hands, Six Places & Shared Rooms](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/72-xr-bare-hands-six-places-collaboration-and-splats.md)
