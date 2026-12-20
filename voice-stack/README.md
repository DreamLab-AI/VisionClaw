# VisionClaw speech

The project can consume externally managed speech or start the Stratum engines (`providers/speech` in the checkout named by `STRATUM_EXTENSIONS_DIR`) on a trusted VisionClaw network. The default `STRATUM_SPEECH=external` leaves existing engines alone. It makes no availability check. On a fresh host choose the engines you need explicitly.

| STRATUM_SPEECH | Local startup |
|---|---|
| external | No engine startup or rebuild |
| tts | Pocket on the CPU |
| asr | Nemotron on one NVIDIA GPU |
| both | Pocket and Nemotron |

Set the value in the host's environment file or pass it to the launcher when that file leaves the variable unset. For example, on a host prepared for a local CPU provider run `STRATUM_SPEECH=tts ./scripts/launch.sh up dev --no-prompt`. The external Docker network must already exist. Its default name is visionclaw_network. Select another trusted network with EXTERNAL_NETWORK.

The launcher checks for conflicting container owners before starting the selected engines. An explicit local selection fails on a conflict. It never stops unselected engines or recreates a running provider to apply an upgrade. Schedule upgrades separately. Switching to external mode leaves any running engines in place.

Codescape uses ws://nemotron-asr:8000/api/asr-streaming and http://pocket-tts:8000 on that network. VisionClaw uses the HTTP synthesis endpoint. The optional web backend uses speech-to-text and pocket-tts on port 8000. The independent web console and its existing deployment remain outside this engine transfer.

Historical benchmarks under `docs/gap-close-evidence/voice-latency-2026-09-10/` describe retired test harnesses.
