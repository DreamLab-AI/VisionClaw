---
id: ADR-2262
title: Hold to talk moves the wearer and nothing else
date: 2026-12-24
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: e75449faad1e566f5ebe5fc86c9f21491bb409a3
verified_paths: [src/services/speech_recogniser.rs, src/services/speech_upload.rs, src/services/speech_service.rs, src/services/spoken_reply.rs, src/handlers/speech_socket_handler.rs, xr-client/rust/src/voice_command.rs, xr-client/rust/src/voice_link.rs, xr-client/scripts/voice_control.gd, xr-client/scripts/voice_mic.gd, xr-client/scripts/voice_reply.gd]
owner: jjohare
review_trigger: the owner accepts or rejects this record; the first session on a headset; a spoken command that would write anything; a second recogniser protocol
repo: visionclaw
relates: [ADR-2075, ADR-2134, ADR-2160, ADR-2189, ADR-2246, ADR-2247]
---

# ADR-2262 — Hold to talk moves the wearer and nothing else

## Context
- A name is hard to enter in a headset: there is no keyboard at hand, and pointing finds only what is in sight.
- `/ws/speech` signs its callers in (ADR-2075), but its recogniser was a file upload to a service nobody runs, one upload held up everybody's speech, and the server's own notices arrived as if the user had said them.
- What `/ws/speech` hears can command an agent. A headset must not do that by accident.
- Codescape already has push to talk, with a streaming recogniser on the operator's own machine.
- Browser voice was withdrawn (ADR-2247) and calls between people are deferred (ADR-2160). Neither returns here.

## Decision
1. **Voice navigates and views.** The commands are a fixed list (`voice_command.rs`), matched as whole sentences. None writes shared data, approves, signs, changes a role or reaches an agent. No language model is asked. Other speech is shown back and does nothing.
2. **Held, and off by default.** The wearer turns Voice on in each session. The microphone runs only while the control is held (right stick or trackpad click, or a HUD button that a bare hand pinches), for ten seconds at most. Release has it recognised. The time limit, focus lost, headset off, a lost controller, a change between hands and controllers, connection lost, another server or Voice off discard it. An open approval case discards it too, takes no new press and shows no card, so that nothing lies over the decision. There is no wake word and no free-air gesture.
3. **Audio takes one path:** headset, the VisionClaw server the graph comes from, the recogniser at `VISIONCLAW_ASR_URL`. That has no default. The headset refuses an unencrypted connection to another machine, and sends its audio in 200 ms pieces so that the socket stays inside its frame allowance. The second leg is encrypted only if the operator gives a `wss://` address: a recogniser elsewhere than the server's own private network needs one. The server's code neither logs nor stores audio or words; at `RUST_LOG=trace` the WebSocket library writes out every frame of every socket, these included.
4. **The server recognises and returns.** It holds an utterance until release, so a cancelled one never reaches the recogniser. The words go only to the socket that sent them, never to the listeners that act on `transcription`. Limits for each user, over all their sockets: 12 s, one at a time, 20 a minute.
5. **Names are looked up in the headset,** among the labels the server sent this wearer. A hidden node is therefore not found. An exact or unique match is followed; several, or a near match, are offered (five at most).
6. **The recogniser protocol is Codescape's** (24 kHz float frames in MessagePack over a WebSocket), so one service can serve both.
7. **Every failure is a sentence** on the wearer's card, with a code on the wire; a command the scene refuses is reported as refused. The rest of the client does not depend on voice.
8. **The older upload path** runs off the speech loop, in order for each user. Its failures and the server's notices are sent as `speech_notice`.

9. **Mute covers every use of the microphone** (added 2026-12-24). The panel had a Mute button that nothing listened to. While it is on, no press opens the microphone, the wearer is told so on the card, and the beat's Mic is off and cannot be turned on. Turned on during a press or a recognition, it discards it like the other interruptions in decision 2. Unmuting opens nothing by itself. It is kept between sessions, because a wearer who muted the headset expects to find it muted. If the settings file is there but cannot be read, the headset starts muted and says so. Mute switches the beat's input device off at once. Voice stays off at every start.

10. **What came of a command is also said aloud** (added 2026-12-25), to the wearer who gave it and in plain stereo. The server has the sentence spoken by the operator's own speech service (`VISIONCLAW_TTS_URL`, `VISIONCLAW_TTS_VOICE`) and sends the sound to the one socket that asked. What was heard is not repeated. The microphone and the reply never run together: a press ends the reply first. Mute, an approval case and everything that discards a press silence it. It has its own switch, on at first, and Voice itself is off at every start. Without a speech service the card alone answers. The words go to the address the operator set and nowhere else: a redirect is not followed, a proxy named in the environment is not used, and an answer that is not raw sound is not played. For a client that does not read, the server keeps some four seconds of a reply and no more.

## Consequences
- What was said before Mute was pressed has already gone to the server, in 200 ms pieces. Pressed while the control is held, Mute has the server throw it away and the recogniser never gets it (decision 4). Pressed after release, while the words are being recognised, it comes too late for that: the recogniser has the audio, and only its answer is thrown away. To send nothing before release, the headset would have to hold the audio, which is a change to the protocol.
- Only Editors can speak: `/ws/speech` counts as a write. A Viewer is told so. Lowering that is the owner's decision.
- The operator must run a recogniser and set the variable; compose does not pass it yet. The recogniser takes one stream at a time, so two people speaking at once wait for each other, and one may be told it is busy.
- A program that read notices from `transcription` must read `speech_notice`. No client in this repository did.
- Only node names are searched, in the VisionClaw volumes on show. Codescape is not. Commands are in English.
- The older path still carries an Editor's spoken commands to agents, as before.

## Verification
At `1cec30460`, on 2026-12-24:

- `cargo test -p visionclaw-server`: 2,740 passed, 0 failed, 90 ignored. `speech_socket_auth` (70) covers two users at once, a flood over several sockets, a cancelled utterance, one never released, one too long, malformed frames, and a slow upload that holds nobody else up. The recogniser's own tests cover one that is slow, busy, absent, redirects, or answers rubbish.
- `cargo test` in `xr-client/rust`: 820 passed, 3 ignored (grammar, near misses, name search, the socket).
- GUT, headless, 921 tests, 3 pending. `test_voice_control.gd` (42) covers release during the permission question, every way recording stops, an approval case, refused commands, and a private node that only its owner finds. On a heavily loaded machine full runs failed one or two timing-sensitive tests, different ones each time; each passed when its file ran alone.
- The library builds for `aarch64-linux-android`.
- At `1de00147b`, before the review and not repeated since: a real recogniser, once, with synthetic speech: three commands and one sentence of 8.6 s were recognised, in 0.4 to 2.0 s; noise and silence gave "nothing heard".
- **Not tried:** a headset. Its microphone, the Android permission question, the stick click and a real voice are unproven, so this stays partial.

## Re-verified 2026-12-24 (`b1228a888`, merge of ADR-2262 with ADR-2263)

Each side was verified on its own above. In the scripts both changed, the one function touched by both is `_apply_hands_focus`: losing focus now lets go of a held node and stops a recording. The merge adds one rule: no decision counts while the voice card shows.

**The decision holds.** Checked by comparing what each side changed since `df7996110`, and by the full headset suite on the merge.

## Re-verified 2026-12-24 (`ed69d89ac`, Mute and text near the wearer)

Decision 9 is new and is what changed: `voice_control.gd` refuses a press while Mute is on and discards what is under way. `test_voice_control.gd` (52) covers it; nine of its ten new tests failed before the change. Decisions 1 to 8 are untouched. Not tried on a headset.

**The decision holds.** Checked by reading the diff.

## Re-verified 2026-12-24 (`d7320614c`, the headset's menus)

The grammar gains sentences: go back, fit view, show or hide a population, the names of the panel's places, and "mute". Each changes only what this wearer sees or hears, so decision 1 stands; "mute" only closes the microphone, and "unmute" and "unpin all" are refused by a test. The card stands above the panel or low in the view, out of the way of what is pointed at. The microphone's state is written "☐ Mic idle", "● Mic on" or "× Muted" everywhere, and the help of Mute says where sound goes: nowhere while it is closed or open for the beat, to the graph's server while held. After the release the panel says "▲ Sending" until the server has answered that all has come (`voice_link.rs`, tested on a line that is stuck). A touch under 0.3 s sends nothing and no longer drops the sentence before it.

**The decision holds.** Checked by reading the diff; `test_voice_control.gd` and the Rust tests of the grammar pass. Not spoken to on a headset.

## Re-verified 2026-12-25 (`c149ba9b8`, both grips in a room again)

`voice_control.gd`: "fit view" says so when the view is still changing. The words that are understood, and what they may do, are unchanged.

**The decision holds.** Checked by reading the diff.

## Re-verified 2026-12-25 (`9f5b4b73c`, spoken replies)

Decision 10 is new. The audio paths of decisions 3 and 4 are unchanged; a sentence of the headset's own goes the other way, to the speech service, and its sound to the one socket that asked.

- `cargo test --test speech_socket_auth`: 72 passed. Three are new: the sound reaches the socket that asked and no other, another reply or a stop ends the one before, and somebody who may only read has nothing spoken. The library tests of speech and voice: 63 passed, 2 ignored.
- Rust tests of the headset pass. GUT, headless: 1,195 tests, 1,192 passed, 3 pending. The shipping scene draws at most 38 calls a frame on software rendering.
- Four faults were planted in the headset (a press, Mute or an approval case that does not silence the reply; a reply said into a press). Each failed a test.
- **Real services, synthetic speech, no headset:** the Piper voice `jarvis-high` began to sound after 0.10 to 0.75 s, once after 1.0 s. The recogniser understood its short commands but not always a name: "violet gate" came back as "vile cape". "Send it." said alone was not recognised at all; "Yes, send it." with quiet around it was.
- **Not tried:** a headset. Whether its microphone still hears the last tenth of a second of a reply is unknown.

**The decision holds.**

## Re-verified 2026-12-25 (`2f195c030`, fixes to spoken replies)

Decision 10 gained its last two sentences after a review found that a redirect took the sentence to another host, that a web page was played as sound, and that a client which does not read could make the server keep megabytes.

- `cargo test --test speech_socket_auth`: 74 passed, two of them new. Library tests of speech and voice: 68 passed, 2 ignored.
- GUT, headless: 1,203 tests, 1,200 passed, 3 pending. The headset's Rust tests pass; one new test has its real socket answer the server's pings. The shipping scene draws at most 38 calls a frame on software rendering.
- Planted and caught: redirects followed (speech, voice intent), any content type played, no bound (2.7 MB were kept), a lost connection that does not silence, and voice turned off that still believes the server speaks.
- The real speech service answers `audio/pcm`.
- **Not tried:** a headset, or a slow link. Sound needs about 510 kbit/s; below that a reply has gaps with or without the bound.

**The decision holds.**

## Re-verified 2026-12-25 (`e75449faa`, speech without a proxy)

Decision 10: a proxy named in the environment is not used, and `audio/L16` is no longer taken for the samples that were asked for.

- `cargo test --test speech_socket_auth`: 75 tests. All passed but the new one of the bound, whose own mistake was corrected; it and the one of what is not sound then passed. Library tests of speech and voice: 69 passed, 2 ignored.
- Planted and caught, one test each: the speech client and the voice loop's client through a proxy, the 4 MB bound taken out (6 MB came), the older way playing a web page, `audio/L16` played.

**The decision holds.**
