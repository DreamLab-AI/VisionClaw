# Speech over a WebSocket

The server turns text into speech and speech into text over `/ws/speech`. Work for an agent needs a
confirmation, so a spoken command alone reaches none. VisionClaw's web page has no voice controls: they were withdrawn on 23 December 2026
([ADR-2247](../../adr/ADR-2247-withdraw-features-no-screen-offers.md)). Codescape has its own voice.
The headset uses this socket for *hold to talk* ([ADR-2262](../../adr/ADR-2262-hold-to-talk-moves-the-wearer-and-nothing-else.md)).

## Before you start

- The caller needs the Editor role. Speaking uses the transcription and speech services, which counts as a write.
- Text to speech calls `POST /v1/audio/speech` at `VISIONCLAW_TTS_URL`, in the voice `VISIONCLAW_TTS_VOICE`. Without
  them the settings `pocketTts.apiUrl` and `pocketTts.defaultVoice` count. Pocket TTS and the Piper service both take
  that request.
- Speech to text (`stt`) calls the service at the `whisper.apiUrl` setting. Nothing in this repository starts one.
- What people say goes to these addresses directly. `HTTP_PROXY`, `HTTPS_PROXY` and `ALL_PROXY` are ignored, so a server
  that reaches the internet only through a proxy cannot use a cloud service such as OpenAI for speech.
- Held speech (`utterance_*`) calls the recogniser at `VISIONCLAW_ASR_URL`. It has no default.

## Connect

Open `/ws/speech` from an allowed origin with a signed request in the WebSocket subprotocol, or send an
`authenticate` message within ten seconds of connecting. An unsigned socket is closed with code 1008. A frame
may hold up to 1 MB. A socket signed in by the answer to a `challenge` takes the `utterance_*` messages only.

## Messages to the server

| `type` | Fields | Effect |
|---|---|---|
| `tts` | `text`, and optionally `voice`, `speed`, `stream` | Speaks the text to the caller |
| `cancel_tts` | | Stops the caller's playback |
| `stt` | `action`: `start` or `stop`; optionally `language`, `model` | Starts or stops transcription; send audio as binary frames between the two |
| `utterance_status`, `utterance_start`, `utterance_end`, `utterance_cancel` | see the [protocol registry](../../PROTOCOL-registry.md) | Held speech: recognised after `utterance_end`, and only returned to the sender |
| `speak`, `speak_stop` | see the [protocol registry](../../PROTOCOL-registry.md) | Speaks a sentence to this socket alone, or stops it |
| `task_propose`, `task_confirm`, `task_cancel`, `task_again`, `task_last` | see the [protocol registry](../../PROTOCOL-registry.md) | Proposes a task for an agent, and sends it once it is confirmed |
| `set_ptt` | `active` | Push to talk pressed or let go. An `actorDid` is ignored |
| `voice_command` | `text`, `actorDid`, optionally `sessionId`, `confidence` | Nothing is sent. The answer is `voice_intent_error` with the code `needs_confirmation` |

In a `voice_command`, `actorDid` is the agent's `did:nostr` identity. A `voice_command` without one, or with one that is not valid, is
refused with an `error` that says so.

A recording that asks for the status or the list of agents is answered. One that asks to start an agent, to do a
task or to change the interface is answered that it needs a confirmation. To give an agent a task from a client
of your own, use `task_propose` and `task_confirm`.

## Messages from the server

| `type` | Meaning |
|---|---|
| `authenticate_success`, `authenticate_error` | The answer to signing in |
| `stt_started`, `stt_stopped` | Transcription state |
| `transcription` | Recognised text |
| `utterance`, `utterance_status` | The state of held speech, and its words |
| `spoken` | A piece of the sound that `speak` asked for, or its end |
| `task` | How a proposed or confirmed task stands |
| `speech_notice` | Something the server has to say, such as a failed transcription; never the user's words |
| `voice_intent_error` | A `voice_command` was not sent; `code` and `message` say why |
| `error` | The request was refused or failed |

Audio arrives as binary frames.

## See also

[Voice routing](voice-routing.md) covers how the server keeps each user's audio apart.
