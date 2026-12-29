//! Rehearsals.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use coanalysis::corpus::Snapshot;
use coanalysis::run::{
    execute, Ending, Error, Folder, LogLine, Private, State, Subject, LOG_PATH, RESULTS_PATH,
};

use super::{ledger, private, subject, vault};

/// Every file below a folder, by path.
fn files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut open = vec![root.to_path_buf()];
    while let Some(dir) = open.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path);
            } else {
                let name = path.strip_prefix(root).unwrap().to_string_lossy();
                found.insert(name.into_owned(), fs::read(&path).unwrap());
            }
        }
    }
    found
}

fn states(repository: &Path) -> Vec<State> {
    let log = fs::read_to_string(repository.join(LOG_PATH)).unwrap();
    log.lines()
        .map(|line| serde_json::from_str::<LogLine>(line).unwrap().state)
        .collect()
}

/// Section 14, "Determinism", on a small vault; and what is published of it.
#[test]
fn one_thread_and_forty_write_the_same_and_no_title_is_published() {
    let dir = tempfile::tempdir().unwrap();
    let vault_dir = dir.path().join("vault");
    vault(&vault_dir);
    let subject = subject(&vault_dir);
    let runs = [1, 40].map(|threads| {
        let place = dir.path().join(format!("private-{threads}"));
        let repository = dir.path().join(format!("repository-{threads}"));
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads);
        let ending = pool.build().unwrap().install(|| {
            let mut ledger = ledger(Folder::new(&repository), &subject);
            execute(&subject, &private(&place), &mut ledger).unwrap()
        });
        assert_eq!(ending, Ending::Complete);
        assert_eq!(
            states(&repository),
            [State::Prepared, State::Scoring, State::Complete]
        );
        (files(&place), files(&repository.join(RESULTS_PATH)))
    });
    assert!(
        runs[0] == runs[1],
        "output differs between 1 and 40 threads"
    );

    let (all, public) = &runs[0];
    let names: Vec<&String> = public.keys().collect();
    assert_eq!(names, ["report.json", "report.md"]);
    for (name, bytes) in public {
        assert_eq!(&all[&format!("coanalysis-1/public/{name}")], bytes);
    }
    assert!(all.contains_key("coanalysis-1/private/items.jsonl"));

    // The titles of this vault are made-up words, so any hit is a leak.
    let corpus = Snapshot::load(&vault_dir).unwrap().corpus;
    let text = public
        .values()
        .map(|bytes| String::from_utf8_lossy(bytes).to_lowercase())
        .collect::<String>();
    for page in &corpus.pages {
        for name in [&page.title, &page.id].into_iter().chain(&page.aliases) {
            assert!(!text.contains(&name.to_lowercase()), "{name} is published");
        }
        let tool = page.tool.as_ref().map(|t| t.via.to_lowercase());
        assert!(tool.is_none_or(|tool| !text.contains(&tool)));
    }

    // The same folder holds a finished run, and the log a complete one.
    let place = dir.path().join("private-1");
    let mut again = ledger(Folder::new(&dir.path().join("repository-2")), &subject);
    let refused = execute(&subject, &private(&place), &mut again);
    assert!(matches!(refused, Err(Error::PrivateFolder(_))));
    let mut again = ledger(Folder::new(&dir.path().join("repository-1")), &subject);
    let refused = execute(&subject, &private(&dir.path().join("new")), &mut again);
    assert!(matches!(refused, Err(Error::Ledger(_))));
}

#[test]
fn a_rehearsal_needs_a_marked_vault_and_the_registered_run_its_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    vault(dir.path());
    assert!(matches!(
        Subject::registered(dir.path()),
        Err(Error::NotRegistered)
    ));
    fs::remove_file(dir.path().join("SYNTHETIC")).unwrap();
    let design = coanalysis::run::Design::small();
    assert!(matches!(
        Subject::rehearsal(dir.path(), design),
        Err(Error::NotSynthetic)
    ));
}

#[test]
fn private_output_stays_out_of_git_and_of_the_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let tree = dir.path().join("tree");
    fs::create_dir_all(tree.join(".git")).unwrap();
    for (folder, snapshot) in [
        (tree.join("a/b"), None),
        (dir.path().join("s/p"), Some("s")),
    ] {
        let snapshot = snapshot.map(|s| dir.path().join(s));
        let opened = Private::open(&folder, snapshot.as_deref());
        assert!(matches!(opened, Err(Error::PrivateFolder(_))));
    }
}
