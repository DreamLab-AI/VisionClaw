//! `visionclaw-server fold-respelt-keys [--apply]`: records kept under another
//! spelling of an owner's key.
//!
//! A public key is 64 hexadecimal digits, and earlier releases stored it as the
//! caller had written it. The server now looks an owner up under one spelling,
//! [`canonicalise_pubkey`], and so no longer finds
//!
//! * rows of `settings` and `physics_profiles` whose owner is spelt otherwise;
//! * a pod's access rule that names the pod's owner otherwise.
//!
//! This moves each onto the canonical spelling where only one owner is possible
//! and nothing is replaced: a row is left alone if the owner already has one of
//! that name, or if two spellings compete for it; a rule is changed only in the
//! pod whose own name (`/<npub>/`) is that key, and not in a document that names
//! the owner properly somewhere already. No other grantee, mode or resource of a
//! rule is touched, so nobody but the pod's owner gains by it.
//!
//! Without `--apply` nothing is written. With it, the previous row is kept in
//! `settings_archive` and the previous rules under
//! `$DATA_DIR/respelt-keys-archive/`. The server must be stopped ([`claim_offline`]).

use std::path::Path;

use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection, OpenFlags};

use super::role_store::canonicalise_pubkey;
use crate::utils::sole_process::{self, SoleProcess};

/// The first argument that selects this command.
pub const SUBCOMMAND: &str = "fold-respelt-keys";

const REASON: &str = "fold-respelt-keys: owner moved to the canonical spelling";

/// The canonical spelling of `owner`, if it is a key spelt otherwise.
fn respelt(owner: &str) -> Option<String> {
    let key = canonicalise_pubkey(owner);
    let is_key = key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit());
    (is_key && key != owner).then_some(key)
}

/// Fold the rows of `table`, whose key is (`name`, `owner_pubkey`).
fn fold_table(
    db: &Connection,
    (table, name, value): (&str, &str, &str),
    apply: bool,
    log: &mut Vec<String>,
) -> Result<()> {
    let rows: Vec<(String, String)> = db
        .prepare(&format!(
            "SELECT {name}, owner_pubkey FROM {table} ORDER BY 1, 2"
        ))?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (row, owner) in &rows {
        let Some(key) = respelt(owner) else { continue };
        let what = format!("{table} {row:?} of {owner:?}");
        let rivals = rows
            .iter()
            .filter(|(r, o)| r == row && canonicalise_pubkey(o) == key)
            .count();
        if rivals > 1 {
            log.push(format!("left: {what}: the owner has another row"));
            continue;
        }
        if apply {
            db.execute(
                &format!(
                    "INSERT INTO settings_archive (key, owner_pubkey, value, reason)
                     SELECT ?1, owner_pubkey, {value}, ?2 FROM {table}
                     WHERE {name} = ?3 AND owner_pubkey = ?4"
                ),
                params![format!("{table}:{row}"), REASON, row, owner],
            )?;
            db.execute(
                &format!(
                    "UPDATE {table} SET owner_pubkey = ?1
                     WHERE {name} = ?2 AND owner_pubkey = ?3"
                ),
                params![key, row, owner],
            )?;
        }
        log.push(format!("fold: {what}: now of {key}"));
    }
    Ok(())
}

/// Fold the rows of the settings database at `path`, in one transaction.
pub fn fold_settings(path: &Path, apply: bool, log: &mut Vec<String>) -> Result<()> {
    if !path.exists() {
        log.push(format!("no settings database at {}", path.display()));
        return Ok(());
    }
    let access = if apply {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    } else {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    };
    let mut db = Connection::open_with_flags(path, access)
        .with_context(|| format!("open {}", path.display()))?;
    let tx = db.transaction()?;
    if apply {
        tx.execute_batch(crate::adapters::sqlite_settings_repository::SETTINGS_ARCHIVE)?;
    }
    for table in [
        ("settings", "key", "value"),
        ("physics_profiles", "profile_name", "settings_json"),
    ] {
        fold_table(&tx, table, apply, log)?;
    }
    tx.commit()?;
    Ok(())
}

#[cfg(feature = "solid-pod-embed")]
mod pods {
    use super::*;
    use crate::services::ontology_generation::PublishedStorage;
    use nostr_sdk::{FromBech32, PublicKey};
    use serde_json::Value;
    use solid_pod_rs::storage::Storage;

    const DID: &str = "did:nostr:";

    /// Every grantee named by an `acl:agent` in `doc`.
    fn grantees<'a>(doc: &'a mut Value, found: &mut Vec<&'a mut String>) {
        fn names<'a>(v: &'a mut Value, found: &mut Vec<&'a mut String>) {
            match v {
                Value::String(s) => found.push(s),
                Value::Array(all) => all.iter_mut().for_each(|v| names(v, found)),
                Value::Object(o) => {
                    if let Some(v) = o.get_mut("@id") {
                        names(v, found)
                    }
                }
                _ => {}
            }
        }
        match doc {
            Value::Array(all) => all.iter_mut().for_each(|v| grantees(v, found)),
            Value::Object(o) => {
                for (k, v) in o.iter_mut() {
                    if k == "acl:agent" {
                        names(v, found)
                    } else {
                        grantees(v, found)
                    }
                }
            }
            _ => {}
        }
    }

    /// The rules in `body` with the owner `key` spelt canonically: `None` when
    /// there is nothing to change, or why it is left alone.
    pub(super) fn fold_rules(body: &[u8], key: &str) -> Result<Option<Vec<u8>>, &'static str> {
        let Ok(mut doc) = serde_json::from_slice::<Value>(body) else {
            let text = String::from_utf8_lossy(body);
            let named = text.to_ascii_lowercase().contains(&format!("{DID}{key}"));
            return match named && !text.contains(&format!("{DID}{key}")) {
                true => Err("the rules are not JSON-LD: correct them by hand"),
                false => Ok(None),
            };
        };
        let mut all = Vec::new();
        grantees(&mut doc, &mut all);
        let own = |s: &String| s.strip_prefix(DID).map(canonicalise_pubkey).as_deref() == Some(key);
        let mut owners: Vec<_> = all.into_iter().filter(|s| own(s)).collect();
        let right = format!("{DID}{key}");
        if owners.iter().all(|s| **s == right) {
            return Ok(None);
        }
        if owners.iter().any(|s| **s == right) {
            return Err("the owner is also named properly");
        }
        if owners.iter().any(|s| *s != owners[0]) {
            return Err("the owner is spelt in several ways");
        }
        owners.iter_mut().for_each(|s| **s = right.clone());
        serde_json::to_vec(&doc)
            .map(Some)
            .map_err(|_| "the rules cannot be written")
    }

    /// Paths, from the storage root, of the `.acl` files in the pod `npub`.
    /// Links are not followed.
    fn rule_files(root: &Path, npub: &str) -> Result<Vec<String>> {
        let mut files = Vec::new();
        let mut folders = vec![format!("/{npub}")];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(root.join(&folder[1..]))? {
                let entry = entry?;
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                let path = format!("{folder}/{name}");
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    folders.push(path);
                } else if kind.is_file() && name.ends_with(".acl") {
                    files.push(path);
                }
            }
        }
        files.sort();
        Ok(files)
    }

    /// Correct the rules of the pods under `root`, keeping the previous ones
    /// under `archive`.
    pub async fn fold(
        root: &Path,
        archive: &Path,
        apply: bool,
        log: &mut Vec<String>,
    ) -> Result<()> {
        if !root.is_dir() {
            log.push(format!("no pods at {}", root.display()));
            return Ok(());
        }
        let mut pods = Vec::new();
        for entry in std::fs::read_dir(root)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if let (true, Ok(key)) = (entry.file_type()?.is_dir(), PublicKey::from_bech32(&name)) {
                pods.push((name, key.to_hex()));
            }
        }
        pods.sort();
        let storage = PublishedStorage::new(root).await?;
        for (npub, key) in pods {
            for path in rule_files(root, &npub)? {
                let (body, meta) = storage.get(&path).await?;
                match fold_rules(&body, &key) {
                    Ok(None) => {}
                    Err(why) => log.push(format!("left: rules {path}: {why}")),
                    Ok(Some(folded)) => {
                        if apply {
                            let kept = archive.join(&path[1..]);
                            std::fs::create_dir_all(kept.parent().unwrap_or(archive))?;
                            // An earlier run's copy is the older one: keep it.
                            if !kept.exists() {
                                std::fs::write(&kept, &body)?;
                            }
                            storage
                                .put(&path, folded.into(), &meta.content_type)
                                .await?;
                        }
                        log.push(format!("fold: rules {path}: the owner is now {DID}{key}"));
                    }
                }
            }
        }
        Ok(())
    }
}

/// The server's stores, for a command that changes them while it is stopped.
///
/// `data` must hold the settings database: `DATA_DIR` has a default relative to
/// the current directory, so a command run from elsewhere would find an empty
/// one, and would not meet the server's lock.
pub(super) fn claim_offline(data: &Path, solid: &Path) -> Result<Vec<SoleProcess>> {
    let database = data.join("settings.sqlite3");
    if !database.is_file() {
        bail!(
            "{} is not there, so DATA_DIR is not the server's; nothing was changed",
            database.display()
        );
    }
    let mut claims = vec![sole_process::claim(data).context("stop the server first")?];
    if solid.is_dir() {
        claims.push(sole_process::claim_pods(solid).context("stop the server first")?);
    }
    Ok(claims)
}

/// Fold everything under `data` and, if this build has pods, `solid`.
pub async fn run(data: &Path, solid: &Path, apply: bool, log: &mut Vec<String>) -> Result<()> {
    let _sole = apply.then(|| claim_offline(data, solid)).transpose()?;
    fold_settings(&data.join("settings.sqlite3"), apply, log)?;
    #[cfg(feature = "solid-pod-embed")]
    pods::fold(solid, &data.join("respelt-keys-archive"), apply, log).await?;
    #[cfg(not(feature = "solid-pod-embed"))]
    let _ = solid;
    Ok(())
}

/// If `argv` (program name first) selects this command, run it on the
/// configured directories and return its exit code.
pub async fn dispatch_cli(argv: &[String]) -> Option<i32> {
    if argv.get(1).map(String::as_str) != Some(SUBCOMMAND) {
        return None;
    }
    let apply = match argv[2..].iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => false,
        ["--apply"] => true,
        _ => {
            eprintln!("usage: visionclaw-server {SUBCOMMAND} [--apply]");
            return Some(2);
        }
    };
    let dir = |name: &str, default: &str| std::env::var(name).unwrap_or_else(|_| default.into());
    let (data, solid) = (
        dir("DATA_DIR", "./data"),
        dir("SOLID_DATA_ROOT", "/data/solid"),
    );
    let mut log = Vec::new();
    let done = run(Path::new(&data), Path::new(&solid), apply, &mut log).await;
    log.iter().for_each(|line| println!("{line}"));
    let folds = log.iter().filter(|l| l.starts_with("fold: ")).count();
    match done {
        Ok(()) if apply => println!("{folds} folded"),
        Ok(()) => println!("dry run: {folds} to fold; nothing was written (--apply writes)"),
        Err(e) => {
            eprintln!("{SUBCOMMAND}: {e:#}");
            return Some(1);
        }
    }
    Some(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    async fn database(dir: &Path, rows: &[(&str, &str, &str)]) -> std::path::PathBuf {
        let path = dir.join("settings.sqlite3");
        crate::adapters::sqlite_settings_repository::SqliteSettingsRepository::open(&path)
            .await
            .unwrap();
        let db = Connection::open(&path).unwrap();
        for (key, owner, value) in rows {
            db.execute(
                "INSERT INTO settings (key, owner_pubkey, value) VALUES (?1, ?2, ?3)",
                params![key, owner, value],
            )
            .unwrap();
        }
        path
    }

    fn rows(path: &Path, sql: &str) -> Vec<(String, String, String)> {
        let db = Connection::open(path).unwrap();
        let mut q = db.prepare(sql).unwrap();
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    const ALL: &str = "SELECT key, owner_pubkey, value FROM settings ORDER BY 1, 2";

    #[tokio::test]
    async fn a_row_moves_only_to_an_owner_without_one() {
        let dir = tempfile::tempdir().unwrap();
        let (upper, mixed) = (A.to_uppercase(), A.replacen('a', "A", 1));
        let path = database(
            dir.path(),
            &[
                ("alone", &upper, "1"),
                ("both", A, "2"),
                ("both", &upper, "3"),
                ("rivals", &upper, "4"),
                ("rivals", &mixed, "5"),
                ("everyone", "", "6"),
                ("not a key", "ABC", "7"),
            ],
        )
        .await;
        let before = rows(&path, ALL);
        let (mut dry, mut log) = (Vec::new(), Vec::new());
        fold_settings(&path, false, &mut dry).unwrap();
        assert_eq!(rows(&path, ALL), before, "a dry run writes nothing");
        fold_settings(&path, true, &mut log).unwrap();
        assert_eq!(dry, log, "and says what would be done");

        let mut after = before.clone();
        after
            .iter_mut()
            .filter(|r| r.0 == "alone")
            .for_each(|r| r.1 = A.into());
        assert_eq!(rows(&path, ALL), after);
        assert_eq!(log.iter().filter(|l| l.starts_with("fold")).count(), 1);
        assert_eq!(log.iter().filter(|l| l.starts_with("left")).count(), 3);
        let kept = "SELECT key, owner_pubkey, value FROM settings_archive
                    WHERE key LIKE 'settings:%'";
        assert_eq!(
            rows(&path, kept),
            [("settings:alone".into(), upper, "1".into())]
        );
        log.clear();
        fold_settings(&path, true, &mut log).unwrap();
        assert!(log.iter().all(|l| l.starts_with("left")), "{log:?}");
    }

    #[cfg(feature = "solid-pod-embed")]
    #[tokio::test]
    async fn a_pods_owner_is_let_in_again_and_nobody_else() {
        use nostr_sdk::{Keys, ToBech32};
        use serde_json::{json, Value};

        let dir = tempfile::tempdir().unwrap();
        let (data, solid) = (dir.path().join("data"), dir.path().join("solid"));
        let (owner, guest) = (Keys::generate().public_key(), Keys::generate().public_key());
        let shout = |k: &nostr_sdk::PublicKey| format!("did:nostr:{}", k.to_hex().to_uppercase());
        let right = |k: &nostr_sdk::PublicKey| format!("did:nostr:{}", k.to_hex());
        let pod = solid.join(owner.to_bech32().unwrap());
        std::fs::create_dir_all(pod.join("shared")).unwrap();
        std::fs::create_dir_all(solid.join("elsewhere")).unwrap();
        let rule = |agent: Value, mode: &str| json!({"acl:agent": agent, "acl:mode": {"@id": mode}, "acl:accessTo": {"@id": "./"}});
        let rules = |own: &str| {
            json!({"@graph": [
                rule(json!({"@id": own}), "acl:Control"),
                rule(json!([{"@id": own}, {"@id": shout(&guest)}]), "acl:Read"),
                {"acl:agentClass": {"@id": "foaf:Agent"}, "acl:mode": {"@id": "acl:Read"}},
            ]})
        };
        let write = |path: &str, doc: &Value| {
            std::fs::write(solid.join(path), doc.to_string()).unwrap();
        };
        let name = owner.to_bech32().unwrap();
        let (root, shared) = (format!("{name}/.acl"), format!("{name}/shared/.acl"));
        write(&root, &rules(&shout(&owner)));
        let both = json!({"@graph": [
            rule(json!({"@id": right(&owner)}), "acl:Read"),
            rule(json!({"@id": shout(&owner)}), "acl:Write"),
        ]});
        write(&shared, &both);
        write("elsewhere/.acl", &rules(&shout(&owner)));
        let read = |path: &str| -> Value {
            serde_json::from_slice(&std::fs::read(solid.join(path)).unwrap()).unwrap()
        };

        let (mut dry, mut log) = (Vec::new(), Vec::new());
        run(&data, &solid, false, &mut dry).await.unwrap();
        assert_eq!(read(&root), rules(&shout(&owner)));
        assert!(!data.exists(), "a dry run writes nothing");
        let refused = run(&data, &solid, true, &mut Vec::new()).await.unwrap_err();
        assert!(refused.to_string().contains("DATA_DIR"), "{refused}");
        assert_eq!(read(&root), rules(&shout(&owner)), "not without settings");
        assert!(!data.exists(), "and no directory is made");
        std::fs::create_dir(&data).unwrap();
        database(&data, &[]).await;
        // A server on these pods, with a data directory of its own.
        let server = sole_process::claim_pods(&solid).unwrap();
        assert!(run(&data, &solid, true, &mut Vec::new()).await.is_err());
        assert_eq!(read(&root), rules(&shout(&owner)), "not beside a server");
        drop(server);
        dry.clear();
        run(&data, &solid, false, &mut dry).await.unwrap();
        run(&data, &solid, true, &mut log).await.unwrap();
        assert_eq!(dry, log);

        assert_eq!(
            read(&root),
            rules(&right(&owner)),
            "the guest stays as he was"
        );
        assert_eq!(read(&shared), both, "rules that already name the owner");
        assert_eq!(read("elsewhere/.acl"), rules(&shout(&owner)), "not a pod");
        let kept = std::fs::read(data.join("respelt-keys-archive").join(&root)).unwrap();
        assert_eq!(kept, rules(&shout(&owner)).to_string().into_bytes());
        assert!(log
            .iter()
            .any(|l| l.contains("shared/.acl: the owner is also")));
        log.clear();
        run(&data, &solid, true, &mut log).await.unwrap();
        assert!(!log.iter().any(|l| l.starts_with("fold")), "{log:?}");

        let _server = sole_process::claim(&data).unwrap();
        assert!(run(&data, &solid, true, &mut log).await.is_err());
    }
}
