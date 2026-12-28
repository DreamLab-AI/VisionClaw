//! What a spoken command may do.
//!
//! A voice command needs the role that may edit the graph ([`VOICE_LEVEL`],
//! ADR-2075). Beyond that:
//!
//! Speech is one more way of asking for an action the HTTP API already offers,
//! so it is allowed exactly when the speaker could make the equivalent request:
//! the level comes from the central gate's own policy
//! ([`crate::middleware::rbac_gate::required_level`]), not from a second table,
//! and read-only demo mode refuses spoken changes as it refuses HTTP ones.
//!
//! An action with no equivalent route has no permission check to borrow. It is
//! refused until one is decided.
//!
//! What gives an agent work is not done on spoken words alone, whoever says them: it is
//! proposed, shown and confirmed (ADR-2262, decision 11).

use actix_web::http::Method;

use crate::actors::voice_commands::SwarmIntent;
use crate::middleware::{public_demo::public_demo_read_only, rbac_gate::required_level};
use crate::types::speech::SpeechCaller;
use crate::utils::auth::AccessLevel;

/// What any voice command needs: the role that may edit the graph.
pub const VOICE_LEVEL: AccessLevel = AccessLevel::WriteGraph;

/// An action speech can ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceAction {
    /// Start an agent (and the swarm that holds it).
    SpawnAgent,
    /// Hand the agent runtime a task in the speaker's words.
    SubmitTask,
    /// Count or name the running agents.
    ListAgents,
    /// Send a command to the agent selected in the graph.
    AddressAgent,
    /// Propose a task, which starts nothing until it is confirmed.
    ProposeTask,
    /// Ask the settings assistant, an agent, to change the interface.
    ChangeSettings,
    /// Open a knowledge-elevation case by name.
    OpenElevationCase,
    /// Let conversation rank which concepts are proposed next.
    RankElevation,
}

impl VoiceAction {
    /// The action a parsed command would take. `None` for the intents that
    /// change nothing and disclose nothing: help, and the ones answered "not
    /// yet implemented".
    pub fn for_intent(intent: &SwarmIntent) -> Option<Self> {
        match intent {
            SwarmIntent::SpawnAgent { .. } => Some(Self::SpawnAgent),
            SwarmIntent::ExecuteTask { .. } => Some(Self::SubmitTask),
            SwarmIntent::QueryStatus { .. } | SwarmIntent::ListAgents => Some(Self::ListAgents),
            SwarmIntent::UpdateGraph { .. } | SwarmIntent::StopAgent { .. } | SwarmIntent::Help => {
                None
            }
        }
    }

    /// The HTTP requests that do the same thing. The speaker must be allowed
    /// to make every one of them.
    fn equivalent_requests(self) -> Vec<(Method, &'static str)> {
        match self {
            Self::SpawnAgent => vec![
                (Method::POST, "/api/bots/initialize-swarm"),
                (Method::POST, "/api/bots/spawn-agent-hybrid"),
            ],
            Self::SubmitTask | Self::AddressAgent | Self::ProposeTask => {
                vec![(Method::POST, "/api/bots/submit-task")]
            }
            Self::ListAgents => vec![(Method::GET, "/api/bots/agents")],
            Self::ChangeSettings => vec![(Method::POST, "/api/bots/settings-command")],
            // No route opens an elevation case or feeds its ranking.
            Self::OpenElevationCase | Self::RankElevation => vec![],
        }
    }

    /// Whether it sets an agent to work, on words that nobody has seen written.
    fn gives_an_agent_work(self) -> bool {
        matches!(
            self,
            Self::SpawnAgent | Self::SubmitTask | Self::AddressAgent | Self::ChangeSettings
        )
    }
}

/// Why a spoken action was refused. The text is safe to speak back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceRefusal {
    /// The speaker's role does not allow it.
    Role,
    /// The deployment is a read-only demo.
    ReadOnlyDemo,
    /// No permission rule exists for this action.
    NotOffered,
    /// It gives an agent work, and speech alone confirms nothing.
    NeedsConfirmation,
}

impl VoiceRefusal {
    /// The stable name of this reason on the wire.
    pub fn code(self) -> &'static str {
        match self {
            Self::Role => "role",
            Self::ReadOnlyDemo => "read_only_demo",
            Self::NotOffered => "not_offered",
            Self::NeedsConfirmation => "needs_confirmation",
        }
    }
}

impl std::fmt::Display for VoiceRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Role => "That is not permitted for your account.",
            Self::ReadOnlyDemo => "That is not permitted: this is a read-only demo.",
            Self::NotOffered => "That is not permitted by voice.",
            Self::NeedsConfirmation => {
                "That gives an agent work, so it needs a confirmation. Ask for it in the headset \
                 or on the panel. Nothing was sent."
            }
        })
    }
}

/// May `caller` take `action` by voice?
pub fn authorise(caller: &SpeechCaller, action: VoiceAction) -> Result<(), VoiceRefusal> {
    let verdict = decide(caller, action, public_demo_read_only());
    if let Err(why) = verdict {
        log::warn!(
            "[voice] {action:?} refused for {} ({:?}): {why:?}",
            caller.pubkey,
            caller.access
        );
    }
    verdict
}

fn decide(
    caller: &SpeechCaller,
    action: VoiceAction,
    read_only_demo: bool,
) -> Result<(), VoiceRefusal> {
    if !caller.access.has_permission(&VOICE_LEVEL) {
        return Err(VoiceRefusal::Role);
    }
    let requests = action.equivalent_requests();
    if requests.is_empty() {
        return Err(VoiceRefusal::NotOffered);
    }
    for (method, path) in requests {
        if read_only_demo && !method.is_safe() {
            return Err(VoiceRefusal::ReadOnlyDemo);
        }
        // `public_reads` is about anonymous callers; a speaker is signed in.
        if let Some(level) = required_level(&method, path, false) {
            if !caller.access.has_permission(&level) {
                return Err(VoiceRefusal::Role);
            }
        }
    }
    if action.gives_an_agent_work() {
        return Err(VoiceRefusal::NeedsConfirmation);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actors::voice_commands::VoiceCommand;
    use crate::models::rbac::UserRole;
    use VoiceAction::*;

    const ALL: [VoiceAction; 8] = [
        SpawnAgent,
        SubmitTask,
        ListAgents,
        AddressAgent,
        ProposeTask,
        ChangeSettings,
        OpenElevationCase,
        RankElevation,
    ];

    fn caller(role: UserRole) -> SpeechCaller {
        SpeechCaller {
            pubkey: "aa".repeat(32),
            access: role.to_access_level(),
        }
    }

    fn allowed(role: UserRole, demo: bool) -> Vec<VoiceAction> {
        ALL.into_iter()
            .filter(|a| decide(&caller(role), *a, demo).is_ok())
            .collect()
    }

    #[test]
    fn speech_alone_reads_and_proposes_and_gives_no_agent_work() {
        assert_eq!(allowed(UserRole::Viewer, false), []);
        for role in [UserRole::Editor, UserRole::Admin, UserRole::Owner] {
            assert_eq!(allowed(role, false), [ListAgents, ProposeTask], "{role:?}");
        }
    }

    /// A voice command needs the role that may edit the graph, whatever its
    /// HTTP route would ask (ADR-2075, owner's ruling of 2026-12-28).
    #[test]
    fn no_voice_command_is_taken_from_a_role_that_may_not_edit_the_graph() {
        for action in ALL {
            assert_eq!(
                decide(&caller(UserRole::Viewer), action, false),
                Err(VoiceRefusal::Role),
                "{action:?}"
            );
        }
    }

    /// Whoever lacks the role is told that, and not to confirm what they may not do.
    #[test]
    fn work_for_an_agent_is_refused_for_the_role_first_and_then_for_the_confirmation() {
        for action in [SpawnAgent, SubmitTask, AddressAgent, ChangeSettings] {
            let why = |role| decide(&caller(role), action, false).unwrap_err();
            assert_eq!(why(UserRole::Viewer), VoiceRefusal::Role, "{action:?}");
            let admin = why(UserRole::Admin);
            assert_eq!(admin, VoiceRefusal::NeedsConfirmation, "{action:?}");
        }
        let editor = decide(&caller(UserRole::Editor), ChangeSettings, false);
        assert_eq!(editor, Err(VoiceRefusal::Role));
    }

    #[test]
    fn a_read_only_demo_leaves_reading() {
        assert_eq!(allowed(UserRole::Owner, true), [ListAgents]);
    }

    #[test]
    fn an_action_without_a_route_is_refused_to_everyone() {
        for action in [OpenElevationCase, RankElevation] {
            assert_eq!(
                decide(&caller(UserRole::Owner), action, false),
                Err(VoiceRefusal::NotOffered)
            );
        }
    }

    #[test]
    fn free_text_is_a_task_and_so_needs_the_task_level() {
        for (words, want) in [
            ("spawn a coder agent", Some(SpawnAgent)),
            ("run the weekly report", Some(SubmitTask)),
            ("what is the status", Some(ListAgents)),
            ("list agents", Some(ListAgents)),
            ("help", None),
        ] {
            let cmd = VoiceCommand::parse(words, "s".into()).unwrap();
            assert_eq!(VoiceAction::for_intent(&cmd.parsed_intent), want, "{words}");
        }
    }
}
