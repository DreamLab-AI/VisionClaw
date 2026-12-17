//! Synthetic-only integration probe; no corpus or user data is sent.
use serde_json::json;
use visionclaw_jev::{config::Item, hub::JevHub, wire::Question};

#[tokio::test]
#[ignore = "requires the local System One façade"]
async fn local_facade_answers_all_three_primitives() {
    if let Ok(url) = std::env::var("SYSTEM_ONE_SMOKE_ENDPOINT") {
        let model = std::env::var("SYSTEM_ONE_SMOKE_MODEL")
            .unwrap_or_else(|_| "laya-typed-decisions".into());
        assert!(matches!(model.as_str(), "laya-typed-decisions" | "openjev"));
        let client = JevHub::with_transport(
            move |key| match key {
                "VISIONCLAW_JEV" | "VISIONCLAW_JEV_LOCAL" => Some("1".into()),
                "VISIONCLAW_JEV_ENDPOINT" => Some(url.clone()),
                "VISIONCLAW_JEV_MODEL" => Some(model.clone()),
                "VISIONCLAW_JEV_TIMEOUT_MS" => Some("4000".into()),
                _ => None,
            },
            std::sync::Arc::new(visionclaw_jev::client::HttpTransport::new().unwrap()),
        );
        check_answers(client).await;
        return;
    }
    let lookup = |key: &str| std::env::var(key).ok();
    let endpoint = visionclaw_jev::config::resolve(Item::HealthTriage, &lookup).unwrap();
    assert_eq!(
        endpoint.url,
        "http://stratum-decision-facade:8097/v1/systemone"
    );
    assert!(matches!(
        endpoint.model.as_str(),
        "laya-typed-decisions" | "openjev"
    ));
    assert!(endpoint.bearer.is_none());
    check_answers(JevHub::from_env()).await;
}

async fn check_answers(client: JevHub) {
    let answers =
        client
            .ask(
                Item::HealthTriage,
                "deployment-smoke/v1",
                json!("The switch is enabled."),
                vec![
                    (
                        "choice".into(),
                        Question::Choice {
                            instructions: "Which state is the switch in?".into(),
                            criteria: [
                                ("on".into(), "The switch is enabled.".into()),
                                ("off".into(), "The switch is disabled.".into()),
                            ]
                            .into(),
                        },
                    ),
                    (
                        "score".into(),
                        Question::Score {
                            instructions:
                                "How well does the statement support that the switch is enabled?"
                                    .into(),
                            criteria: vec![
                                "No support".into(),
                                "Partial support".into(),
                                "Explicit support".into(),
                            ],
                        },
                    ),
                    (
                        "noul".into(),
                        Question::Noul {
                            instructions: "Is the switch enabled?".into(),
                        },
                    ),
                ],
            )
            .await
            .unwrap();
    answers.choice("choice", &["on", "off"]).unwrap();
    answers.score("score", 3).unwrap();
    answers.noul("noul").unwrap();
}
