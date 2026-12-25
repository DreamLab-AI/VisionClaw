//! Resolution of the optional agent-runtime integrations from the environment.
//!
//! The agent runtime that VisionClaw once reached at fixed container names
//! (`agentic-workstation`, `multi-agent-container`) no longer exists at those
//! names. A default that points at a host that is gone is worse than no default,
//! so each integration here is **unset unless configured**: the resolvers return
//! `None`, the caller logs one start-up line naming the variable to set, and the
//! integration stays off.
//!
//! Every resolver takes a lookup closure rather than reading the process
//! environment, so tests never mutate it. Production passes [`process_env`].
//!
//! | Integration | Neutral variable(s) | Legacy variable(s), still read |
//! |---|---|---|
//! | Management API | `MANAGEMENT_API_HOST`, `MANAGEMENT_API_PORT` | none |
//! | MCP TCP server (monitor, agent list, analytics, voice commands, class index) | `MCP_HOST`, `MCP_TCP_PORT` | `CLAUDE_FLOW_HOST` |
//! | Voice-intent receiver (full URL) | `VOICE_INTENT_URL` | `AGENTBOX_VOICE_INTENT_URL` |
//! | Voice-intent receiver (base URL) | `MANAGEMENT_URL` | `AGENTBOX_MANAGEMENT_URL` |
//! | Speech recogniser for held speech (`ws://` or `wss://` URL) | `VISIONCLAW_ASR_URL` | none |
//! | Speech service (base URL), and its voice | `VISIONCLAW_TTS_URL`, `VISIONCLAW_TTS_VOICE` | the settings `pocketTts.apiUrl`, `pocketTts.defaultVoice` |
//!
//! Where a neutral and a legacy name are both set, the neutral name wins.
//!
//! The MCP server is reached from several places (the agent monitor, the
//! `BotsClient` agent poll, the multi-MCP discovery, the analytics handlers,
//! voice commands and the class index). Each of them once read the variables
//! itself, with three different defaults (`localhost`, `agentic-workstation`,
//! `multi-agent-container`); all now call [`mcp_target`], and a test in this
//! module fails if any other Rust file names one of [`MCP_VARIABLES`].

/// Path appended to a base management URL to reach the voice-intent endpoint.
pub const VOICE_INTENT_PATH: &str = "/v1/voice-intent";

/// Default Management API port, used only once a host has been configured.
pub const DEFAULT_MANAGEMENT_API_PORT: u16 = 9090;

/// Default MCP TCP port, used only once a host has been configured.
pub const DEFAULT_MCP_TCP_PORT: u16 = 9500;

/// Every environment variable that locates the MCP TCP server. Only this
/// module may read them; everything else calls [`mcp_target`].
pub const MCP_VARIABLES: [&str; 3] = ["MCP_HOST", "CLAUDE_FLOW_HOST", "MCP_TCP_PORT"];

/// Lookup backed by the real process environment.
pub fn process_env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// A non-blank, trimmed value for `name`, or `None`.
fn non_blank(get: &impl Fn(&str) -> Option<String>, name: &str) -> Option<String> {
    get(name)
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn port_or(get: &impl Fn(&str) -> Option<String>, name: &str, default: u16) -> u16 {
    non_blank(get, name)
        .and_then(|p| p.parse::<u16>().ok())
        .unwrap_or(default)
}

/// Host and port of the Management API, or `None` when `MANAGEMENT_API_HOST`
/// is unset or blank (the integration is then off).
pub fn management_api_target(get: impl Fn(&str) -> Option<String>) -> Option<(String, u16)> {
    let host = non_blank(&get, "MANAGEMENT_API_HOST")?;
    Some((
        host,
        port_or(&get, "MANAGEMENT_API_PORT", DEFAULT_MANAGEMENT_API_PORT),
    ))
}

/// Host and port of the MCP TCP server, or `None` when neither `MCP_HOST` nor
/// the legacy `CLAUDE_FLOW_HOST` is set to a non-blank value (every MCP
/// integration is then off). `MCP_HOST` wins when both are set.
pub fn mcp_target(get: impl Fn(&str) -> Option<String>) -> Option<(String, u16)> {
    let host = non_blank(&get, "MCP_HOST").or_else(|| non_blank(&get, "CLAUDE_FLOW_HOST"))?;
    Some((host, port_or(&get, "MCP_TCP_PORT", DEFAULT_MCP_TCP_PORT)))
}

/// Full URL of the voice-intent receiver, or `None` when none is configured.
///
/// Precedence, most specific and neutral first: `VOICE_INTENT_URL`,
/// `AGENTBOX_VOICE_INTENT_URL` (both full URLs), then `MANAGEMENT_URL`,
/// `AGENTBOX_MANAGEMENT_URL` (bases, to which [`VOICE_INTENT_PATH`] is appended).
pub fn voice_intent_endpoint(get: impl Fn(&str) -> Option<String>) -> Option<String> {
    non_blank(&get, "VOICE_INTENT_URL")
        .or_else(|| non_blank(&get, "AGENTBOX_VOICE_INTENT_URL"))
        .or_else(|| {
            non_blank(&get, "MANAGEMENT_URL")
                .or_else(|| non_blank(&get, "AGENTBOX_MANAGEMENT_URL"))
                .map(|base| format!("{}{}", base.trim_end_matches('/'), VOICE_INTENT_PATH))
        })
}

/// URL of the streaming speech recogniser (ADR-2262), or `None` when none is
/// configured. There is no default: what people say goes only where the operator
/// has said it may.
pub fn speech_recogniser_url(get: impl Fn(&str) -> Option<String>) -> Option<String> {
    non_blank(&get, "VISIONCLAW_ASR_URL")
}

/// The voice of the speech service that `pocket-tts` is an instance of.
const POCKET_TTS_VOICE: &str = "alba";

/// Where speech is made, and in which voice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeechVoice {
    /// Base URL without a closing slash; `None` when the operator has named none.
    pub url: Option<String>,
    pub voice: String,
}

/// The speech service: `VISIONCLAW_TTS_URL` and `VISIONCLAW_TTS_VOICE`, each of which wins
/// over its setting (`pocketTts.apiUrl`, `pocketTts.defaultVoice`).
pub fn speech_voice(
    get: impl Fn(&str) -> Option<String>,
    settings: Option<&crate::config::PocketTtsSettings>,
) -> SpeechVoice {
    let setting = |value: Option<&String>| {
        value
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    SpeechVoice {
        url: non_blank(&get, "VISIONCLAW_TTS_URL")
            .or_else(|| setting(settings.and_then(|s| s.api_url.as_ref())))
            .map(|url| url.trim_end_matches('/').to_string()),
        voice: non_blank(&get, "VISIONCLAW_TTS_VOICE")
            .or_else(|| setting(settings.and_then(|s| s.default_voice.as_ref())))
            .unwrap_or_else(|| POCKET_TTS_VOICE.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_speech_recogniser_is_only_what_was_configured() {
        assert_eq!(speech_recogniser_url(env(&[])), None);
        assert_eq!(
            speech_recogniser_url(env(&[("VISIONCLAW_ASR_URL", " ")])),
            None
        );
        // Codescape's variable is Codescape's.
        assert_eq!(
            speech_recogniser_url(env(&[("CODESCAPE_ASR_URL", "ws://asr:8000/a")])),
            None
        );
        assert_eq!(
            speech_recogniser_url(env(&[("VISIONCLAW_ASR_URL", " ws://asr:8000/a ")])),
            Some("ws://asr:8000/a".to_string())
        );
    }

    #[test]
    fn the_speech_service_is_named_by_its_variables_and_else_by_the_settings() {
        let settings = crate::config::PocketTtsSettings {
            api_url: Some("http://set:8000/".into()),
            default_voice: Some("set-voice".into()),
            ..Default::default()
        };
        let both = [
            ("VISIONCLAW_TTS_URL", " http://env:8000/ "),
            ("VISIONCLAW_TTS_VOICE", "env-voice"),
        ];
        let is = |v: SpeechVoice, url: Option<&str>, voice: &str| {
            assert_eq!((v.url.as_deref(), v.voice.as_str()), (url, voice));
        };
        is(speech_voice(env(&[]), None), None, "alba");
        is(
            speech_voice(env(&[]), Some(&settings)),
            Some("http://set:8000"),
            "set-voice",
        );
        is(
            speech_voice(env(&both), Some(&settings)),
            Some("http://env:8000"),
            "env-voice",
        );
        // One of them alone, and a blank one, which names nothing.
        is(
            speech_voice(
                env(&[both[0], ("VISIONCLAW_TTS_VOICE", " ")]),
                Some(&settings),
            ),
            Some("http://env:8000"),
            "set-voice",
        );
    }

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |k| {
            pairs
                .iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v.to_string())
        }
    }

    #[test]
    fn management_api_unset_is_not_configured() {
        assert_eq!(management_api_target(env(&[])), None);
        assert_eq!(
            management_api_target(env(&[("MANAGEMENT_API_HOST", "  ")])),
            None
        );
        // A port alone configures nothing.
        assert_eq!(
            management_api_target(env(&[("MANAGEMENT_API_PORT", "9090")])),
            None
        );
    }

    #[test]
    fn management_api_host_configures_with_default_or_given_port() {
        assert_eq!(
            management_api_target(env(&[("MANAGEMENT_API_HOST", "mgmt")])),
            Some(("mgmt".to_string(), 9090))
        );
        assert_eq!(
            management_api_target(env(&[
                ("MANAGEMENT_API_HOST", "mgmt"),
                ("MANAGEMENT_API_PORT", "9191")
            ])),
            Some(("mgmt".to_string(), 9191))
        );
        assert_eq!(
            management_api_target(env(&[
                ("MANAGEMENT_API_HOST", "mgmt"),
                ("MANAGEMENT_API_PORT", "junk")
            ])),
            Some(("mgmt".to_string(), 9090))
        );
    }

    #[test]
    fn mcp_unset_is_not_configured() {
        assert_eq!(mcp_target(env(&[])), None);
        assert_eq!(mcp_target(env(&[("MCP_TCP_PORT", "9500")])), None);
    }

    #[test]
    fn mcp_host_configures() {
        assert_eq!(
            mcp_target(env(&[("MCP_HOST", "mcp")])),
            Some(("mcp".to_string(), 9500))
        );
        assert_eq!(
            mcp_target(env(&[("MCP_HOST", "mcp"), ("MCP_TCP_PORT", "9600")])),
            Some(("mcp".to_string(), 9600))
        );
    }

    #[test]
    fn mcp_legacy_claude_flow_host_still_configures() {
        assert_eq!(
            mcp_target(env(&[("CLAUDE_FLOW_HOST", "cf")])),
            Some(("cf".to_string(), 9500))
        );
        assert_eq!(mcp_target(env(&[("CLAUDE_FLOW_HOST", " ")])), None);
    }

    #[test]
    fn mcp_neutral_host_wins_over_legacy() {
        assert_eq!(
            mcp_target(env(&[("MCP_HOST", "mcp"), ("CLAUDE_FLOW_HOST", "cf")])),
            Some(("mcp".to_string(), 9500))
        );
    }

    /// VCS-02: the MCP host and port are read in exactly one place, this
    /// module. Any other Rust file under `src/` or `crates/` that names one of
    /// the variables as a string literal is a second resolver with its own
    /// default, which is the defect this module exists to prevent. Use
    /// [`mcp_target`] instead.
    #[test]
    fn no_other_file_reads_the_mcp_variables() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let this_file = root.join("src/services/integration_config.rs");
        let mut offenders = Vec::new();
        let mut stack = vec![root.join("src"), root.join("crates")];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if path.file_name().is_some_and(|n| n == "target") {
                        continue;
                    }
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") && path != this_file {
                    let Ok(text) = std::fs::read_to_string(&path) else {
                        continue;
                    };
                    for (n, line) in text.lines().enumerate() {
                        if MCP_VARIABLES
                            .iter()
                            .any(|v| line.contains(&format!("\"{v}\"")))
                        {
                            offenders.push(format!(
                                "{}:{}",
                                path.strip_prefix(root).unwrap_or(&path).display(),
                                n + 1
                            ));
                        }
                    }
                }
            }
        }
        offenders.sort();
        assert!(
            offenders.is_empty(),
            "these lines read an MCP variable directly; use integration_config::mcp_target: {offenders:#?}"
        );
    }

    #[test]
    fn voice_intent_unset_is_not_configured() {
        assert_eq!(voice_intent_endpoint(env(&[])), None);
        assert_eq!(
            voice_intent_endpoint(env(&[("VOICE_INTENT_URL", ""), ("MANAGEMENT_URL", " ")])),
            None
        );
    }

    #[test]
    fn voice_intent_old_names_only_still_configure() {
        assert_eq!(
            voice_intent_endpoint(env(&[("AGENTBOX_VOICE_INTENT_URL", "http://old/vi")])),
            Some("http://old/vi".to_string())
        );
        assert_eq!(
            voice_intent_endpoint(env(&[("AGENTBOX_MANAGEMENT_URL", "http://old:9090/")])),
            Some("http://old:9090/v1/voice-intent".to_string())
        );
    }

    #[test]
    fn voice_intent_neutral_names_only_configure() {
        assert_eq!(
            voice_intent_endpoint(env(&[("VOICE_INTENT_URL", "http://new/vi")])),
            Some("http://new/vi".to_string())
        );
        assert_eq!(
            voice_intent_endpoint(env(&[("MANAGEMENT_URL", "http://new:9090")])),
            Some("http://new:9090/v1/voice-intent".to_string())
        );
    }

    #[test]
    fn voice_intent_neutral_wins_over_old() {
        assert_eq!(
            voice_intent_endpoint(env(&[
                ("VOICE_INTENT_URL", "http://new/vi"),
                ("AGENTBOX_VOICE_INTENT_URL", "http://old/vi"),
            ])),
            Some("http://new/vi".to_string())
        );
        assert_eq!(
            voice_intent_endpoint(env(&[
                ("MANAGEMENT_URL", "http://new"),
                ("AGENTBOX_MANAGEMENT_URL", "http://old"),
            ])),
            Some("http://new/v1/voice-intent".to_string())
        );
        // Mixed: a full URL beats any base, whichever name carries it.
        assert_eq!(
            voice_intent_endpoint(env(&[
                ("AGENTBOX_VOICE_INTENT_URL", "http://old/vi"),
                ("MANAGEMENT_URL", "http://new"),
            ])),
            Some("http://old/vi".to_string())
        );
    }
}
