---
id: ADR-2262
title: Hold to talk moves the wearer and nothing else
date: 2026-12-24
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 2092e3cfe26512411b16bf116094eae1c5d70052
verified_paths: [src/services/speech_recogniser.rs, src/services/speech_upload.rs, src/services/speech_service.rs, src/handlers/speech_socket_handler.rs, xr-client/rust/src/voice_command.rs, xr-client/rust/src/voice_link.rs, xr-client/scripts/voice_control.gd, xr-client/scripts/voice_mic.gd, src/services/spoken_reply.rs, xr-client/scripts/voice_reply.gd]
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
3. **Audio takes one path:** headset, the VisionClaw server the graph comes from, the recogniser at `VISIONCLAW_ASR_URL`. That has no default. The headset sends it over `wss://`, to this same device, or unencrypted to a server on a home network, never unencrypted to an address outside one (ADR-2246, rule 5; amended 2026-12-25, allowed by the owner, before that no other machine was allowed unencrypted). `voice_link.rs` judges the address reached, before the sign-in or any sound goes out, on every connection; a redirect is not followed. `localhost` counts as this device only if the address reached is. While Voice is on over such a connection, the Voice line and every voice card say "Not encrypted: others on this network could listen." A server found to be outside turns Voice off and says why. The headset sends its audio in 200 ms pieces so that the socket stays inside its frame allowance. The second leg is encrypted only if the operator gives a `wss://` address: a recogniser elsewhere than the server's own private network needs one. The server's code neither logs nor stores audio or words; at `RUST_LOG=trace` the WebSocket library writes out every frame of every socket, these included.
4. **The server recognises and returns.** It holds an utterance until release, so a cancelled one never reaches the recogniser. The words go only to the socket that sent them, never to the listeners that act on `transcription`. Limits for each user, over all their sockets: 12 s, one at a time, 20 a minute.
5. **Names are looked up in the headset,** among the labels the server sent this wearer. A hidden node is therefore not found. An exact or unique match is followed; several, or a near match, are offered (five at most).
6. **The recogniser protocol is Codescape's** (24 kHz float frames in MessagePack over a WebSocket), so one service can serve both.
7. **Every failure is a sentence** on the wearer's card, with a code on the wire; a command the scene refuses is reported as refused. The rest of the client does not depend on voice.
8. **The older upload path** runs off the speech loop, in order for each user. Its failures and the server's notices are sent as `speech_notice`.

9. **Mute covers every use of the microphone** (added 2026-12-24). The panel had a Mute button that nothing listened to. While it is on, no press opens the microphone, the wearer is told so on the card, and the beat's Mic is off and cannot be turned on. Turned on during a press or a recognition, it discards it like the other interruptions in decision 2. Unmuting opens nothing by itself. It is kept between sessions, because a wearer who muted the headset expects to find it muted. If the settings file is there but cannot be read, the headset starts muted and says so. Mute switches the beat's input device off at once. Voice stays off at every start.

10. **What came of a command is also said aloud** (added 2026-12-25), to the wearer who gave it and in plain stereo. The server has the sentence spoken by the operator's own speech service (`VISIONCLAW_TTS_URL`, `VISIONCLAW_TTS_VOICE`) and sends the sound to the one socket that asked. What was heard is not repeated. The microphone and the reply never run together: a press ends the reply first. Mute, an approval case and everything that discards a press silence it. It has its own switch, on at first, and Voice itself is off at every start. Without a speech service the card alone answers. The words go to the address the operator set and nowhere else: a redirect is not followed, a proxy named in the environment is not used, and an answer that is not raw sound is not played. For a client that does not read, the server keeps some four seconds of a reply and no more.

## Consequences
- **Whoever can listen on the network hears what is said on an unencrypted connection,** and reads the words that come back. They cannot act as the wearer with what they saw: see the next point.
- **On such a connection the upgrade is not signed.** The headset asks the open socket for a challenge and signs that (ADR-2075, amended 2026-12-25). The answer is good for this server's address, `/ws/speech`, one minute, one use and this one connection, and is refused as an ordinary sign-in, so a copy is worth nothing, also when the original never arrived. Until then a signed upgrade that the server had not taken in (too many requests, a proxy that answered in its place, a broken connection, a restart, since used events are kept in memory) was good for the rest of its minute to whoever had seen it. A server from before this sets no challenge and is given no signature: Voice goes off and says that the server is too old.
- **Somebody who can change the traffic, and not only read it,** can take over the open socket on an unencrypted connection, or pass the server's challenge on to the headset and hold a signed-in socket themselves. No sign-in prevents that, only encryption does. So such a socket is good for held speech only (ADR-2075, amended 2026-12-25):
  - *They can* hear the wearer, have speech of their own recognised in the wearer's name and use up the wearer's 20 a minute, and change the words that come back. The headset then does what those words say, within decision 1: it moves the wearer or changes what is shown on that headset. Over such a connection it carries out only the commands named in `WITHOUT_ENCRYPTION` (`voice_control.gd`), which are today's; one added later is refused there until it is put on that list, and nothing belongs on it that approves, sets a task, changes the shared graph or a shared setting, or changes the server. Nothing on it asks the server for anything either: "show memory" is refused there, because showing it fetches the memory cloud with a signed request, whose answer they could read and which they could use again; hiding it stays. "Agents", which opens their list on the panel, is refused for the same reason: while the list is open the headset asks whether a source of agents has fallen silent. It can be opened by hand. A test says every sentence that shows, hides or opens something, one added later too, and listens for any request.
  - *Spoken replies* work over such a socket where the server has them: `speak` and `speak_stop` are on its list, and the sound goes to the socket that asked and to no other. So whoever holds the socket can have sentences of their own spoken, at the operator's cost, and can hear the replies.
  - *They cannot*, with that socket, make a recording, command an agent, change a setting or the graph, answer an approval, or receive what the wearer dictates or is told on another connection. Recognised words set nothing off on the server: they are returned to the socket and that is all.
- **The graph's socket and signed HTTP requests on the same unencrypted connection are as before**: a signature the server has not taken in can be used by a listener for that one address and method, within a minute.
- What was said before Mute was pressed has already gone to the server, in 200 ms pieces. Pressed while the control is held, Mute has the server throw it away and the recogniser never gets it (decision 4). Pressed after release, while the words are being recognised, it comes too late for that: the recogniser has the audio, and only its answer is thrown away. To send nothing before release, the headset would have to hold the audio, which is a change to the protocol.
- Only Editors can speak: `/ws/speech` counts as a write. A Viewer is told so. Lowering that is the owner's decision.
- The operator must run a recogniser and set the variable; compose does not pass it yet. The recogniser takes one stream at a time, so two people speaking at once wait for each other, and one may be told it is busy.
- A program that read notices from `transcription` must read `speech_notice`. No client in this repository did.
- Only node names are searched, in the VisionClaw volumes on show. Codescape is not. Commands are in English.
- The older path still carries an Editor's spoken commands to agents, as before.

## A microphone that loses sound (added 2026-12-25)

The card names it. The microphone of a Vive Pro stated 48,000 frames a second and gave about 27,400 while its tracking ran on the same USB line, and 48,200 without: the words came back wrong and nothing said why. The frames of a press are counted against a real clock. Below 85 % over at least a second the cards of that press say so and name the USB connection, whatever the recogniser made of it. Once a card has said what came of the press, or voice has gone off, the count is over: later cards are about something else. The first piece only starts the clock, and time in which the device's buffer may have gone round is not counted, so neither a slow start nor a slow picture raises it. The sound is not mended by assuming another rate, because what is missing is gone.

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

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing what each side changed since `df7996110`, and by the full headset suite on the merge.

## Re-verified 2026-12-24 (`ed69d89ac`, Mute and text near the wearer)

Decision 9 is new and is what changed: `voice_control.gd` refuses a press while Mute is on and discards what is under way. `test_voice_control.gd` (52) covers it; nine of its ten new tests failed before the change. Decisions 1 to 8 are untouched. Not tried on a headset.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`d7320614c`, the headset's menus)

The grammar gains sentences: go back, fit view, show or hide a population, the names of the panel's places, and "mute". Each changes only what this wearer sees or hears, so decision 1 stands; "mute" only closes the microphone, and "unmute" and "unpin all" are refused by a test. The card stands above the panel or low in the view, out of the way of what is pointed at. The microphone's state is written "☐ Mic idle", "● Mic on" or "× Muted" everywhere, and the help of Mute says where sound goes: nowhere while it is closed or open for the beat, to the graph's server while held. After the release the panel says "▲ Sending" until the server has answered that all has come (`voice_link.rs`, tested on a line that is stuck). A touch under 0.3 s sends nothing and no longer drops the sentence before it.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; `test_voice_control.gd` and the Rust tests of the grammar pass. Not spoken to on a headset.

## Re-verified 2026-12-25 (`c149ba9b8`, both grips in a room again)

`voice_control.gd`: "fit view" says so when the view is still changing. The words that are understood, and what they may do, are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`99e4ee3e0`, voice on a local network)

Decision 3 as amended above, with its consequences. What voice may do is untouched. The server lets a socket signed in by the answer to a challenge do held speech only, and without encryption the headset carries out listed commands only, none of which asks the server for anything. `localhost` that leads to another machine is given up.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`9f5b4b73c`, spoken replies)

Decision 10 is new. The audio paths of decisions 3 and 4 are unchanged; a sentence of the headset's own goes the other way, to the speech service, and its sound to the one socket that asked.

- `cargo test --test speech_socket_auth`: 72 passed. Three are new: the sound reaches the socket that asked and no other, another reply or a stop ends the one before, and somebody who may only read has nothing spoken. The library tests of speech and voice: 63 passed, 2 ignored.
- Rust tests of the headset pass. GUT, headless: 1,195 tests, 1,192 passed, 3 pending. The shipping scene draws at most 38 calls a frame on software rendering.
- Four faults were planted in the headset (a press, Mute or an approval case that does not silence the reply; a reply said into a press). Each failed a test.
- **Real services, synthetic speech, no headset:** the Piper voice `jarvis-high` began to sound after 0.10 to 0.75 s, once after 1.0 s. The recogniser understood its short commands but not always a name: "violet gate" came back as "vile cape". "Send it." said alone was not recognised at all; "Yes, send it." with quiet around it was.
- **Not tried:** a headset. Whether its microphone still hears the last tenth of a second of a reply is unknown.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`2f195c030`, fixes to spoken replies)

Decision 10 gained its last two sentences after a review found that a redirect took the sentence to another host, that a web page was played as sound, and that a client which does not read could make the server keep megabytes.

- `cargo test --test speech_socket_auth`: 74 passed, two of them new. Library tests of speech and voice: 68 passed, 2 ignored.
- GUT, headless: 1,203 tests, 1,200 passed, 3 pending. The headset's Rust tests pass; one new test has its real socket answer the server's pings. The shipping scene draws at most 38 calls a frame on software rendering.
- Planted and caught: redirects followed (speech, voice intent), any content type played, no bound (2.7 MB were kept), a lost connection that does not silence, and voice turned off that still believes the server speaks.
- The real speech service answers `audio/pcm`.
- **Not tried:** a headset, or a slow link. Sound needs about 510 kbit/s; below that a reply has gaps with or without the bound.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`e75449faa`, speech without a proxy)

Decision 10: a proxy named in the environment is not used, and `audio/L16` is no longer taken for the samples that were asked for.

- `cargo test --test speech_socket_auth`: 75 tests. All passed but the new one of the bound, whose own mistake was corrected; it and the one of what is not sound then passed. Library tests of speech and voice: 69 passed, 2 ignored.
- Planted and caught, one test each: the speech client and the voice loop's client through a proxy, the 4 MB bound taken out (6 MB came), the older way playing a web page, `audio/L16` played.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`090caae48`, the headset's pieces together)

The card names a microphone that loses sound, as described under its own heading above. Since the list of agents asks the server for something, opening it by voice needs encryption; the test named under Consequences found that when the two changes met. When the microphone runs and what is sent are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 20 clauses hold, 1 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

9 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- Not every failure has a code or comes to the card: a role withdrawn in mid-session has no code, and a server without voice is told on the panel. (VC-RECORDS-WORDING)

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- 1. Fixed command list matched as whole sentences; none writes shared data, approves, signs, changes a role or reaches an agent; no language model; other speech is shown back and does nothing (`xr-client/rust/src/voice_command.rs`, `xr-client/scripts/voice_control.gd`)
- 2. Held only, off at every start, ten seconds at most, no wake word (`voice_control.gd`, `voice_mic.gd`)
- 2. Focus lost, headset off, lost controller, hands/controller change, connection lost, another server or Voice off discards; an approval case discards, takes no new press and shows no card (`voice_control.gd`, `graph_scene.gd:2924`)
- 3. Audio goes headset, graph's server, recogniser at VISIONCLAW_ASR_URL, which has no default (`voice_control.gd`, `src/services/integration_config.rs:98-99`)
- 3. Sent over wss, to this device, or unencrypted to a home network only; the address reached is judged before sign-in on every connection; localhost counts only if the address is loopback; no … (`xr-client/rust/src/voice_link.rs:267`, `xr-client/rust/src/secure.rs`)
- 3. 'Not encrypted' warning on the Voice line and every voice card; an outside server turns Voice off and says why; audio in 200 ms pieces (`voice_control.gd`, `voice_link.rs`)
- 3. The server's code neither logs nor stores audio or words **But:** not tested with the most detailed log level. (`speech_recogniser.rs`, `speech_socket_handler.rs`)
- 4. Held until release, so a cancelled utterance never reaches the recogniser; words go only to the sending socket; 12 s, one at a time, 20 a minute per user over all sockets (`src/handlers/speech_socket_handler.rs`, `speech_recogniser.rs`)
- 5. Names are looked up in the headset among labels sent; exact or unique is followed, several or near are offered, five at most (`voice_control.gd`, `voice_command.rs`)
- 6. Recogniser protocol is Codescape's: 24 kHz float frames in MessagePack over a WebSocket (`speech_recogniser.rs`, `crates/codescape-server/src/voice/asr.rs:33-101`)
- 7. A command the scene refuses is reported as refused; the rest of the client does not depend on voice (`voice_control.gd`, `graph_scene.gd`)
- 8. The older upload path runs off the speech loop, in order for each user; its failures and the server's notices are sent as speech_notice (`src/services/speech_service.rs`, `speech_socket_handler.rs:1331`)
- 9. Mute: no press opens the microphone and the card says so; the beat's Mic goes off and cannot be turned on; a press or recognition under way is discarded; kept between sessions; starts muted if … (`voice_control.gd`, `beat_pulse.gd`)
- 10. Outcome spoken in plain stereo to the one socket that asked; what was heard is not repeated; never together with the microphone; silenced by Mute, a case and whatever discards a press; own … (`voice_control.gd`, `voice_reply.gd`)
- 10. No redirect, no environment proxy, only raw sound played, about four seconds kept for a client that does not read (`speech_service.rs`, `spoken_reply.rs`)
- Consequence: unencrypted, the upgrade is unsigned and a challenge is answered; an older server is refused; such a socket does held speech and spoken replies only (`voice_link.rs`, `speech_socket_handler.rs`)
- Consequence: over such a connection only WITHOUT_ENCRYPTION commands run, a later one is refused until listed, 'show memory' and 'agents' are refused, and nothing on the list asks the server for … (`voice_control.gd`, `test_voice_control.gd:306-330`)
- Consequence: only Editors can speak; compose does not pass the variable (`speech_socket_handler.rs`, `docker-compose.unified.yml:514-515`)
- A microphone that loses sound is named: below 85 % over at least a second, with the USB hint (`xr-client/scripts/mic_tally.gd`, `voice_control.gd`)
- A touch under 0.3 s sends nothing and does not drop the sentence before it (`voice_control.gd`)

## Re-verified 2026-12-25 (`61caeab54`, one second press)

`voice_control.gd`: the warning of a microphone that loses sound ends with the card that says what came of its press, as its own heading now says. A server test holds that a socket signed in by a challenge is spoken to, and no other. When the microphone runs and what is sent are untouched.

**Not checked clause by clause.** Checked by reading the diff.
