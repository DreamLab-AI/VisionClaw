//! `visionclaw-server root-access-rule [--apply]`: the access rule at the root
//! of the pod store.
//!
//! A pod's rules are its own, under `/<npub>/`, and the server writes none at
//! the root. Earlier releases did, each time a pod was made, naming whoever
//! made it. A rule at the root holds for everything that has no nearer one, so
//! one that gives more than reading reaches past its writer's own pod. The
//! server does not remove it by itself, since an operator may have written it:
//! it says so in the log each time it starts ([`report`]), and this command
//! shows it.
//!
//! Without `--apply` nothing is written. With it, and the server stopped, a
//! rule that gives more than reading is moved to
//! `$DATA_DIR/root-access-rule-archive/`. What has no nearer rule is then
//! closed to everyone.

use std::path::Path;

use anyhow::{Context, Result};
use solid_pod_rs::error::PodError;
use solid_pod_rs::storage::Storage;
use solid_pod_rs::wac::{AclAuthorization, IdOrIds};

use super::one_shot::{claim_offline, keep};
use super::ontology_generation::PublishedStorage;
use super::respelt_keys::pods::{pod_owner, rule_files, DID};
use crate::handlers::solid_proxy_handler::rules_in;

/// The first argument that selects this command.
pub const SUBCOMMAND: &str = "root-access-rule";

const ROOT_RULE: &str = "/.acl";

fn ids(of: &Option<IdOrIds>) -> Vec<&str> {
    match of {
        None => Vec::new(),
        Some(IdOrIds::Single(one)) => vec![&one.id],
        Some(IdOrIds::Multiple(all)) => all.iter().map(|i| i.id.as_str()).collect(),
    }
}

/// Each grantee in `rules` with the modes one authorization gives them.
fn grants(rules: &[AclAuthorization]) -> Vec<(&str, Vec<&str>)> {
    let mut found = Vec::new();
    for rule in rules {
        let modes: Vec<_> = ids(&rule.mode)
            .into_iter()
            .map(|m| m.rsplit(['#', ':']).next().unwrap_or(m))
            .collect();
        for who in [&rule.agent, &rule.agent_class, &rule.agent_group] {
            found.extend(ids(who).into_iter().map(|w| (w, modes.clone())));
        }
    }
    found
}

/// The rule at the root of a pod store.
#[derive(Debug, PartialEq, Eq)]
enum RootRule {
    Absent,
    /// It lets people read, at most. What it says, a line for each grantee.
    Reading(Vec<String>),
    /// It gives somebody more than that.
    Ruling(Vec<String>),
    /// It lets nobody in.
    Unreadable(String),
}

async fn root_rule(storage: &PublishedStorage) -> RootRule {
    let body = match storage.get(ROOT_RULE).await {
        Ok((body, _)) => body,
        Err(PodError::NotFound(_)) => return RootRule::Absent,
        Err(e) => return RootRule::Unreadable(e.to_string()),
    };
    let Some(rules) = rules_in(&body) else {
        return RootRule::Unreadable("it holds no rule that can be read".into());
    };
    let grants = grants(&rules);
    let said = grants
        .iter()
        .map(|(who, modes)| format!("{who}: {}", modes.join(", ")))
        .collect();
    if grants.iter().any(|(_, m)| m.iter().any(|m| *m != "Read")) {
        RootRule::Ruling(said)
    } else {
        RootRule::Reading(said)
    }
}

/// Say in the log what is wrong with the rule at the root, if anything is.
pub async fn report(storage: &PublishedStorage) {
    let at = storage.root().display();
    match root_rule(storage).await {
        RootRule::Absent => {}
        RootRule::Unreadable(why) => {
            log::warn!("the access rule at the root of the pod store ({at}{ROOT_RULE}): {why}")
        }
        RootRule::Reading(said) => log::warn!(
            "the access rule at the root of the pod store ({at}{ROOT_RULE}) opens everything \
             that has no nearer one: {}",
            said.join("; ")
        ),
        RootRule::Ruling(said) => log::error!(
            "SECURITY: the access rule at the root of the pod store ({at}{ROOT_RULE}) gives more \
             than reading, over everything that has no nearer rule: {}. This server writes no \
             such rule. Stop it and run `visionclaw-server {SUBCOMMAND}` to see the rule; \
             `--apply` removes it",
            said.join("; ")
        ),
    }
}

/// What a person should look at in the rest of the store: whoever may do more
/// than read something without being the owner of the pod it is in.
fn others_beyond_reading(root: &Path, log: &mut Vec<String>) -> Result<()> {
    let found = rule_files(root, "")
        .with_context(|| format!("list the access rules in {}", root.display()))?;
    for path in found {
        if path == ROOT_RULE {
            continue;
        }
        let owner = path[1..].split('/').next().and_then(pod_owner);
        let owner = owner.map(|key| format!("{DID}{key}"));
        let body = std::fs::read(root.join(&path[1..]))
            .with_context(|| format!("read the access rule {path}"))?;
        let Some(rules) = rules_in(&body) else {
            log.push(format!(
                "check: {path} holds no rule that can be read, so it lets nobody in"
            ));
            continue;
        };
        for (who, modes) in grants(&rules) {
            if modes.iter().any(|m| *m != "Read") && owner.as_deref() != Some(who) {
                log.push(format!("check: {path} gives {who} {}", modes.join(", ")));
            }
        }
    }
    Ok(())
}

/// Look at the store at `solid`; with `apply`, move its root rule to `data`.
pub async fn run(data: &Path, solid: &Path, apply: bool, log: &mut Vec<String>) -> Result<()> {
    let _sole = apply.then(|| claim_offline(data, solid)).transpose()?;
    if !solid.is_dir() {
        log.push(format!("no pods at {}", solid.display()));
        return Ok(());
    }
    let storage = PublishedStorage::new(solid).await?;
    let remove = match root_rule(&storage).await {
        RootRule::Absent => {
            log.push(format!("fine: {ROOT_RULE} is not there"));
            false
        }
        RootRule::Reading(said) => {
            log.extend(said.iter().map(|s| format!("left: {ROOT_RULE} gives {s}")));
            false
        }
        RootRule::Ruling(said) => {
            log.extend(
                said.iter()
                    .map(|s| format!("remove: {ROOT_RULE} gives {s}")),
            );
            true
        }
        RootRule::Unreadable(why) => {
            log.push(format!("left: {ROOT_RULE}: {why}"));
            false
        }
    };
    if remove && apply {
        let kept = data.join("root-access-rule-archive").join(format!(
            "{}.acl",
            chrono::Utc::now().format("%Y%m%dT%H%M%S%.6fZ")
        ));
        let body = std::fs::read(solid.join(&ROOT_RULE[1..]))
            .with_context(|| format!("read {ROOT_RULE}"))?;
        keep(&kept, &body).with_context(|| format!("keep a copy at {}", kept.display()))?;
        storage
            .delete(ROOT_RULE)
            .await
            .with_context(|| format!("delete {ROOT_RULE}"))?;
        log.push(format!("kept: {}", kept.display()));
    }
    others_beyond_reading(solid, log)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const A: &str = "did:nostr:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn rule(who: &str, modes: &[&str]) -> serde_json::Value {
        let modes: Vec<_> = modes.iter().map(|m| json!({ "@id": m })).collect();
        json!({"acl:agent": {"@id": who}, "acl:default": {"@id": "./"}, "acl:mode": modes})
    }

    async fn stores() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let (data, solid) = (dir.path().join("data"), dir.path().join("solid"));
        std::fs::create_dir_all(&solid).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        crate::adapters::sqlite_settings_repository::SqliteSettingsRepository::open(
            &data.join("settings.sqlite3"),
        )
        .await
        .unwrap();
        (dir, data, solid)
    }

    #[tokio::test]
    async fn a_root_rule_that_gives_more_than_reading_is_moved_away_when_asked() {
        let (_dir, data, solid) = stores().await;
        let control = "http://www.w3.org/ns/auth/acl#Control";
        let public =
            json!({"acl:agentClass": {"@id": "foaf:Agent"}, "acl:mode": {"@id": "acl:Write"}});
        for (body, removed) in [
            (
                json!({"@graph": [rule(A, &["acl:Read", control])]}).to_string(),
                true,
            ),
            (
                json!({"@graph": [rule(A, &["acl:Append"])]}).to_string(),
                true,
            ),
            (json!({"@graph": [public]}).to_string(), true),
            ("neither [ of them".into(), false),
            (
                json!({"@graph": [rule(A, &["acl:Read"])]}).to_string(),
                false,
            ),
        ] {
            let at = solid.join(".acl");
            std::fs::write(&at, &body).unwrap();
            let (mut dry, mut log) = (Vec::new(), Vec::new());
            run(&data, &solid, false, &mut dry).await.unwrap();
            assert_eq!(std::fs::read_to_string(&at).unwrap(), body, "a dry run");
            run(&data, &solid, true, &mut log).await.unwrap();
            assert_eq!(at.exists(), !removed, "{body}");
            assert_eq!(dry.iter().any(|l| l.starts_with("remove: ")), removed);
            let kept = log.iter().find_map(|l| l.strip_prefix("kept: "));
            let kept = kept.map(|p| std::fs::read_to_string(p).unwrap());
            assert_eq!(kept, removed.then_some(body));
            log.retain(|l| !l.starts_with("kept: "));
            assert_eq!(dry, log, "the dry run says what would be done");
        }
    }

    #[tokio::test]
    async fn it_names_whoever_controls_what_is_not_theirs() {
        use nostr_sdk::{Keys, ToBech32};
        let (_dir, data, solid) = stores().await;
        let owner = Keys::generate().public_key();
        let (npub, did) = (
            owner.to_bech32().unwrap(),
            format!("did:nostr:{}", owner.to_hex()),
        );
        std::fs::create_dir_all(solid.join(&npub).join("shared")).unwrap();
        let write = |path: String, who: &str| {
            let doc = json!({"@graph": [rule(who, &["acl:Read", "acl:Control"])]});
            std::fs::write(solid.join(path), doc.to_string()).unwrap();
        };
        write(format!("{npub}/.acl"), &did);
        write(format!("{npub}/shared/.acl"), A);
        let mut log = Vec::new();
        run(&data, &solid, false, &mut log).await.unwrap();
        assert_eq!(
            log,
            [
                "fine: /.acl is not there".to_string(),
                format!("check: /{npub}/shared/.acl gives {A} Read, Control"),
            ]
        );
    }

    #[tokio::test]
    async fn it_changes_nothing_beside_a_running_server() {
        let (_dir, data, solid) = stores().await;
        let body = json!({"@graph": [rule(A, &["acl:Control"])]}).to_string();
        std::fs::write(solid.join(".acl"), &body).unwrap();
        let _server = crate::utils::sole_process::claim(&data).unwrap();
        assert!(run(&data, &solid, true, &mut Vec::new()).await.is_err());
        assert_eq!(std::fs::read_to_string(solid.join(".acl")).unwrap(), body);
    }

    /// Whoever can change something in a pod that is not theirs is named, not only whoever
    /// controls it; reading is not listed.
    #[tokio::test]
    async fn it_names_whoever_can_change_what_is_not_theirs() {
        let (_dir, data, solid) = stores().await;
        std::fs::create_dir_all(solid.join("shared")).unwrap();
        for (file, modes) in [
            ("shared/w.acl", &["acl:Read", "acl:Write"][..]),
            ("shared/a.acl", &["acl:Append"][..]),
            ("shared/r.acl", &["acl:Read"][..]),
        ] {
            let doc = json!({"@graph": [rule(A, modes)]});
            std::fs::write(solid.join(file), doc.to_string()).unwrap();
        }
        let mut log = Vec::new();
        run(&data, &solid, false, &mut log).await.unwrap();
        log.sort();
        assert_eq!(
            log,
            [
                format!("check: /shared/a.acl gives {A} Append"),
                format!("check: /shared/w.acl gives {A} Read, Write"),
                "fine: /.acl is not there".to_string(),
            ]
        );
    }

    #[tokio::test]
    async fn an_error_names_the_file_it_is_about() {
        use std::os::unix::fs::PermissionsExt;
        let (_dir, data, solid) = stores().await;
        std::fs::create_dir_all(solid.join("shared")).unwrap();
        let at = solid.join("shared/x.acl");
        std::fs::write(&at, "{}").unwrap();
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read(&at).is_ok() {
            return; // run by a user whom no permission stops
        }
        let why = run(&data, &solid, false, &mut Vec::new())
            .await
            .unwrap_err();
        assert!(format!("{why:#}").contains("/shared/x.acl"), "{why:#}");
    }
}
