//! Check the project routes against the consumer's resolver. The launcher tests
//! independently render all four services through Docker Compose.
use visionclaw_jev::config::{self, Item};

#[test]
fn the_compose_defaults_send_nothing_until_an_endpoint_is_named_and_declared_local() {
    let compose = include_str!("../../../docker-compose.unified.yml");
    let mut defaults = std::collections::HashMap::new();
    for line in compose.lines() {
        let Some((name, value)) = line.trim().split_once(": ") else {
            continue;
        };
        if !name.starts_with("VISIONCLAW_JEV") && !name.starts_with("AGENTBOX_SYSTEM_ONE") {
            continue;
        }
        let value = value.trim_matches('"');
        if let Some((_, default)) = value
            .strip_prefix("${")
            .and_then(|s| s.strip_suffix('}'))
            .and_then(|s| s.split_once(":-"))
        {
            defaults.insert(name.to_string(), default.to_string());
        }
    }
    let lookup = |key: &str| defaults.get(key).cloned();
    let named = |key: &str| match key {
        "AGENTBOX_SYSTEM_ONE_ENDPOINT" => Some("http://backend:8097/v1/systemone".to_string()),
        _ => lookup(key),
    };
    let local = |key: &str| key == "AGENTBOX_SYSTEM_ONE_BACKEND_LOCAL";
    let only_declared = |key: &str| {
        if local(key) {
            Some("1".into())
        } else {
            lookup(key)
        }
    };
    let both = |key: &str| {
        if local(key) {
            Some("1".into())
        } else {
            named(key)
        }
    };
    for item in Item::ALL {
        for closed in [
            config::resolve(item, &lookup),
            config::resolve(item, &named),
            config::resolve(item, &only_declared),
        ] {
            assert_eq!(
                closed,
                Err(visionclaw_jev::Fallback::NoEndpoint),
                "{}",
                item.name()
            );
        }
        let endpoint =
            config::resolve(item, &both).unwrap_or_else(|e| panic!("{}: {e:?}", item.name()));
        assert_eq!(endpoint.url, "http://backend:8097/v1/systemone");
        assert_eq!(endpoint.model, "jev-latest");
        assert!(endpoint.bearer.is_none());
    }
    assert_eq!(config::auto_min_confidence(&lookup), None);
}

#[test]
#[ignore = "invoked with the rendered service environment by test-launch-decisions.sh"]
fn resolved_local_route_covers_all_items() {
    let lookup = |key: &str| std::env::var(key).ok();
    for item in Item::ALL {
        let endpoint =
            config::resolve(item, &lookup).unwrap_or_else(|e| panic!("{}: {e:?}", item.name()));
        assert_eq!(
            endpoint.url,
            "http://stratum-decision-facade:8097/v1/systemone"
        );
        let expected = std::env::var("VISIONCLAW_JEV_MODEL").unwrap();
        assert!(matches!(
            expected.as_str(),
            "laya-typed-decisions" | "openjev"
        ));
        assert_eq!(endpoint.model, expected);
        assert!(endpoint.bearer.is_none());
        assert_eq!(endpoint.timeout.as_millis(), 4000);
    }
    assert_eq!(config::auto_min_confidence(&lookup), None);
}
