//! Tagged voice commands for SpeechService.
//!
//! A `voice_command` frame that names no agent is tagged, so that its reply can
//! be spoken to the user who sent it. The supervisor that used to act on such
//! commands is gone; the reply says to use the REST API.

use crate::actors::voice_commands::{SwarmVoiceResponse, VoiceCommand};
use crate::services::speech_service::SpeechService;
use crate::services::voice_tag_manager::{TaggedVoiceResponse, VoiceTag, VoiceTagManager};
use crate::types::speech::SpeechOptions;
use crate::utils::time;
use log::{debug, warn};
use std::sync::Arc;

#[allow(async_fn_in_trait)]
pub trait VoiceSwarmIntegration {
    /// `owner` is the pubkey of the user who sent the command.
    async fn process_voice_command_with_tags(
        &self,
        text: String,
        session_id: String,
        owner: &str,
        tag_manager: Arc<VoiceTagManager>,
    ) -> Result<VoiceTag, String>;
}

impl VoiceSwarmIntegration for SpeechService {
    async fn process_voice_command_with_tags(
        &self,
        text: String,
        session_id: String,
        owner: &str,
        tag_manager: Arc<VoiceTagManager>,
    ) -> Result<VoiceTag, String> {
        match VoiceCommand::parse(&text, session_id.clone()) {
            Ok(mut voice_cmd) => {
                debug!(
                    "Parsed voice command: {}",
                    crate::services::speech_service::describe_intent(&voice_cmd.parsed_intent)
                );

                let tagged_cmd = tag_manager
                    .create_tagged_command(voice_cmd.clone(), true, SpeechOptions::default(), None)
                    .await?;

                let mut tag = tagged_cmd.tag.clone();
                tag.owner = Some(owner.to_string());

                voice_cmd.voice_tag = Some(tag.tag_id.clone());

                warn!("Voice command processing deprecated - SupervisorActor handler removed");

                let error_response = TaggedVoiceResponse {
                    response: SwarmVoiceResponse {
                        text: "Voice command processing has been deprecated. Use the REST API endpoints instead.".to_string(),
                        use_voice: true,
                        metadata: None,
                        follow_up: None,
                        voice_tag: Some(tag.tag_id.clone()),
                        is_final: Some(true),
                    },
                    tag: tag.clone(),
                    is_final: true,
                    responded_at: time::now(),
                };

                tag_manager.process_tagged_response(error_response).await?;
                Ok(tag)
            }
            Err(e) => {
                warn!("Failed to parse voice command: {}", e);
                Err(format!("Failed to parse command: {}", e))
            }
        }
    }
}
