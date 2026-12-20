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
//! | MCP TCP monitor | `MCP_HOST`, `MCP_TCP_PORT` | none |
//! | Voice-intent receiver (full URL) | `VOICE_INTENT_URL` | `AGENTBOX_VOICE_INTENT_URL` |
//! | Voice-intent receiver (base URL) | `MANAGEMENT_URL` | `AGENTBOX_MANAGEMENT_URL` |
//!
//! Where a neutral and a legacy name are both set, the neutral name wins.

/// Path appended to a base management URL to reach the voice-intent endpoint.
pub const VOICE_INTENT_PATH: &str = "/v1/voice-intent";

/// Default Management API port, used only once a host has been configured.
pub const DEFAULT_MANAGEMENT_API_PORT: u16 = 9090;

/// Default MCP TCP port, used only once a host has been configured.
pub const DEFAULT_MCP_TCP_PORT: u16 = 9500;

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

/// Host and port of the MCP TCP server, or `None` when `MCP_HOST` is unset or
/// blank (the integration is then off).
pub fn mcp_target(get: impl Fn(&str) -> Option<String>) -> Option<(String, u16)> {
    let host = non_blank(&get, "MCP_HOST")?;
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

#[cfg(test)]
mod tests {
    use super::*;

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
