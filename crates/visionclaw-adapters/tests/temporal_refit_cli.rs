//! End to end: the `temporal-refit` binary against on-disk RocksDB stores. A v2
//! store is dry-run (read-only open, nothing written), refused on a wrong count,
//! rewritten with `--apply`, and a second run finds nothing; mistyped, empty,
//! foreign stores are refused.

use std::process::{Command, Output};

use oxigraph::model::{NamedNode, Quad};
use oxigraph::store::Store;

fn refit(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_temporal-refit"))
        .args(args)
        .output()
        .expect("run temporal-refit")
}

fn out(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn quad_count(path: &str) -> usize {
    Store::open_read_only(path).unwrap().len().unwrap()
}

/// Recorded-time-only closures in the fixture: each gains the `validFrom` it now carries.
const RECORDED_ONLY_CLOSURES: usize = 1;

const ALL_COUNTS: [&str; 4] = ["--expect-versions", "0", "--expect-closes", "0"];

#[test]
fn a_mistyped_path_is_an_error_and_creates_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let typo = dir.path().join("oxigraph-typo");
    let typo = typo.to_str().unwrap();
    let mut args = vec![typo, "--apply"];
    args.extend(ALL_COUNTS);
    let applied = refit(&args);
    assert_eq!(applied.status.code(), Some(2), "{}", out(&applied));
    assert!(
        !std::path::Path::new(typo).exists(),
        "the typo path was created"
    );
    // The dry run is no different.
    let dry = refit(&[typo]);
    assert_eq!(dry.status.code(), Some(2), "{}", out(&dry));
    assert!(!std::path::Path::new(typo).exists());
    // An existing directory that is not a store is not turned into one.
    let plain = dir.path().join("plain");
    std::fs::create_dir(&plain).unwrap();
    let mut args = vec![plain.to_str().unwrap(), "--apply"];
    args.extend(ALL_COUNTS);
    let applied = refit(&args);
    assert_eq!(applied.status.code(), Some(2), "{}", out(&applied));
    assert_eq!(std::fs::read_dir(&plain).unwrap().count(), 0);
}

#[test]
fn an_empty_store_and_a_foreign_store_are_refused_not_nothing_to_do() {
    let dir = tempfile::tempdir().unwrap();
    let empty = dir.path().join("empty");
    let foreign = dir.path().join("foreign");
    Store::open(&empty).unwrap();
    {
        let store = Store::open(&foreign).unwrap();
        store
            .insert(&Quad::new(
                NamedNode::new_unchecked("urn:x:a"),
                NamedNode::new_unchecked("urn:x:b"),
                NamedNode::new_unchecked("urn:x:c"),
                NamedNode::new_unchecked("urn:x:g"),
            ))
            .unwrap();
    }
    for (path, mode) in [(&empty, None), (&foreign, None), (&empty, Some("apply"))] {
        let path = path.to_str().unwrap();
        let before = quad_count(path);
        let mut args = vec![path];
        if mode.is_some() {
            args.push("--apply");
            args.extend(ALL_COUNTS);
        }
        let run = refit(&args);
        assert_eq!(run.status.code(), Some(1), "{path}: {}", out(&run));
        assert!(
            out(&run).contains("wrong or empty store path"),
            "{}",
            out(&run)
        );
        assert!(!out(&run).contains("nothing to do"), "{}", out(&run));
        assert_eq!(quad_count(path), before);
    }
}

/// The v2 rewrite, end to end through the binary, on an on-disk store holding
/// the frozen v2 fixture (built by the v2 builders at main 1c6a22ac8).
#[test]
fn the_binary_rewrites_a_v2_store_and_a_second_run_finds_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("oxigraph");
    let path = path.to_str().unwrap();
    {
        let store = Store::open(path).unwrap();
        store
            .load_from_reader(
                oxigraph::io::RdfFormat::NQuads,
                include_bytes!("fixtures/temporal/store-current-form.nq").as_slice(),
            )
            .unwrap();
    }
    let before = quad_count(path);
    assert_eq!(before, 230);

    // Dry run: read-only, prints the counts to pass, writes nothing.
    let dry = refit(&[path]);
    let text = out(&dry);
    assert!(dry.status.success(), "{text}");
    assert!(
        text.contains("DRY RUN")
            && text.contains("versions: 15")
            && text.contains("closure records: 9"),
        "{text}"
    );
    assert!(!text.contains("[FAIL]"), "{text}");
    assert_eq!(quad_count(path), before);

    // A wrong count is refused (exit 1); --apply without counts is a usage error (exit 2).
    let wrong = refit(&[
        path,
        "--apply",
        "--expect-versions",
        "16",
        "--expect-closes",
        "9",
    ]);
    assert_eq!(wrong.status.code(), Some(1), "{}", out(&wrong));
    assert!(out(&wrong).contains("expected 16 versions, found 15"));
    let bare = refit(&[path, "--apply"]);
    assert_eq!(bare.status.code(), Some(2), "{}", out(&bare));
    assert_eq!(quad_count(path), before);

    // Apply.
    let applied = refit(&[
        path,
        "--apply",
        "--expect-versions",
        "15",
        "--expect-closes",
        "9",
    ]);
    let text = out(&applied);
    assert!(applied.status.success(), "{text}");
    assert!(
        text.contains("REWRITE COMPLETE") && !text.contains("[FAIL]"),
        "{text}"
    );
    assert_eq!(quad_count(path), before - 75 + 99 + RECORDED_ONLY_CLOSURES);

    // Nothing left of the old form, and a second run finds nothing to do.
    let store = Store::open_read_only(path).unwrap();
    assert!(!store.iter().map(Result::unwrap).any(|q| {
        let q = q.to_string();
        q.contains(visionclaw_adapters::legacy_v2::PLACEHOLDER_PREFIX)
            || visionclaw_adapters::legacy_v2::RETIRED_DL_TERMS
                .iter()
                .any(|t| q.contains(t))
    }));
    drop(store);
    let again = refit(&[path]);
    let text = out(&again);
    assert!(again.status.success(), "{text}");
    assert!(
        text.contains("nothing to do") && text.contains("15 versions, 9 closure records"),
        "{text}"
    );
    let again = refit(&[
        path,
        "--apply",
        "--expect-versions",
        "15",
        "--expect-closes",
        "9",
    ]);
    assert!(
        again.status.success() && out(&again).contains("nothing to do"),
        "{}",
        out(&again)
    );

    // Export (read-only): the rewritten store as N-Quads with dateTimeStamp restored;
    // the file is also what scripts/check-temporal-conformance.sh validates with Jena.
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("temporal-conformance");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("cli-export.nq");
    let before = quad_count(path);
    let exported = refit(&[path, "--export", file.to_str().unwrap()]);
    assert!(exported.status.success(), "{}", out(&exported));
    assert_eq!(quad_count(path), before, "export is read-only");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("temporal#validFrom> \"")
            && text.contains("^^<http://www.w3.org/2001/XMLSchema#dateTimeStamp>")
    );
    let clocks: Vec<&str> = text
        .lines()
        .filter(|l| l.contains("temporal#validFrom>") || l.contains("temporal#recordedFrom>"))
        .collect();
    assert!(clocks.len() >= 48);
    assert!(clocks
        .iter()
        .all(|l| l.contains("^^<http://www.w3.org/2001/XMLSchema#dateTimeStamp>")));
    let both = refit(&[path, "--export", file.to_str().unwrap(), "--apply"]);
    assert_eq!(both.status.code(), Some(2));
}
