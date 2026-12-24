# Android permissions: VisionClaw XR

What the Quest app asks for, and which code uses it. The list is held to
`export_presets.cfg` by `tests/unit/test_xr_config.gd`. Add a permission only together with
the code that needs it (ADR-2242).

## Asked for

| Permission | Granted | Used by |
|---|---|---|
| `android.permission.INTERNET` | at install | The graph and presence sockets and the server's HTTP API |
| `com.oculus.permission.HAND_TRACKING` | at install | The joints of bare hands (`scripts/hand_input.gd`). Without it only controllers work |
| `android.permission.RECORD_AUDIO` | by the wearer, when they turn Mic or Voice on | Beat sync (`scripts/beat_pulse.gd`, ADR-2134) and hold to talk (`scripts/voice_mic.gd`, ADR-2262), both opt-in. Never requested at start |
| `org.khronos.openxr.permission.OPENXR`, `OPENXR_SYSTEM` | at install | Added by Godot's OpenXR export so that the app can find the headset's OpenXR runtime |

The manifest also declares the feature `oculus.software.handtracking` as **not required**
(`addons/visionclaw_quest/`), so a wearer who has hand tracking off can still run the app
with controllers.

## No longer asked for (ADR-2242)

| Permission | Why it went |
|---|---|
| `com.oculus.permission.USE_SCENE` | There is no room-mesh occlusion in the app |
| `com.oculus.permission.USE_ANCHOR_API` | There are no stored spatial anchors in the app |
| `MODIFY_AUDIO_SETTINGS` | There is no voice call; the LiveKit transport is not built |
| `ACCESS_NETWORK_STATE`, `ACCESS_WIFI_STATE` | Reconnection is by timer and asks Android nothing |
| `WAKE_LOCK` | The running OpenXR session keeps the headset awake |
| `VIBRATE` | It is for a phone's motor. Controller haptics go through OpenXR |

Not asked for either: camera (passthrough, ADR-2246, is drawn by the system and gives the app no picture), location, storage.

## Microphone for beat sync (ADR-2134)

- It is off by default. It needs a deliberate press of the Session-tab Mic toggle, and the runtime permission is requested only then. A denial leaves it off and says so on the HUD.
- While the mic is listening, a red `● MIC` badge shows in the HUD header on every tab.
- Captured audio goes to a muted capture bus, so it is never played back. It is held only as a rolling 8 s analysis window in memory, reduced to an onset envelope and a tempo estimate, and discarded. It is never recorded, written to storage or transmitted. Only the derived tempo (bpm, phase, confidence) drives the local pulse, and the mic clock is not relayed to other sessions.
- A tempo may drive the pulse only after two consecutive estimates agree at high confidence (≥ 0.6), so the wearer's speech does not lock a false beat.
- Turning the toggle off drops the buffered samples at once.

## Microphone for hold to talk (ADR-2262)

- Voice is off at every start. Turning it on (System › Headset) asks for the permission. A denial leaves it off and says so.
- The microphone runs only while the wearer holds the control, for ten seconds at most, with the `● MIC` badge and a card showing. It stops at release, when the app loses focus, when the headset is taken off, when a controller is lost or hands and controllers change over, and when the connection is lost.
- Mute (System › Connection) keeps the microphone closed for both uses until the wearer turns it off, the next start included. If the settings file is damaged, the app starts muted and says so. Turned on during a press, it stops the recording and nothing said is used.
- The audio goes to the VisionClaw server the graph comes from, over an encrypted connection (or to the same device), and from there to the recogniser its operator set up. Neither the app nor the server stores or logs the audio or the words.
- Beat sync pauses while the control is held.
