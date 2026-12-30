//! Rehearsals.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use coanalysis::corpus::Snapshot;
use coanalysis::run::synthetic::{self, Row};
use coanalysis::run::{
    execute, Design, Ending, Error, Folder, LogLine, Private, State, Subject, LOG_PATH,
    RESULTS_PATH,
};
use coanalysis::synth::Size;
use serde_json::Value;

use super::git::Repository;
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
        assert_eq!(&all[&format!("coanalysis-debian-1/public/{name}")], bytes);
    }
    assert!(all.contains_key("coanalysis-debian-1/private/items.jsonl"));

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
        Subject::registered(dir.path(), coanalysis::meaning::Model::StandIn),
        Err(Error::NotRegistered)
    ));
    fs::remove_file(dir.path().join("SYNTHETIC")).unwrap();
    let design = Design::small();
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

/// The three ways in which the pre-freeze review recovered a count printed as
/// `<5`, tried on public reports alone. Returns the counts of 1 to 4 found out,
/// and which kinds of figure were held back.
fn recovered(report: &Value) -> (Vec<String>, BTreeSet<&'static str>) {
    let mut found = Vec::new();
    let mut held = BTreeSet::new();
    let sample = &report["sample"];
    let exact = |count: &Value| count.as_u64().map(|n| n as f64);
    let matched = exact(&sample["matched"]).unwrap();
    let mut small = |what: String, count: f64| {
        if (count - count.round()).abs() < 1e-2 && (1.0..5.0).contains(&count.round()) {
            found.push(format!("{what}: {count}"));
        }
    };

    // Means and shares times the number of pairs.
    for row in report["balance"].as_array().unwrap() {
        let what = row["what"].as_str().unwrap();
        for mean in row["means"].as_array().unwrap() {
            match mean.as_f64() {
                None => drop(held.insert("mean")),
                Some(share) if what.starts_with("share") => {
                    small(what.into(), share * matched);
                    small(format!("{what}, the rest"), (1.0 - share) * matched);
                }
                Some(_) if what.starts_with("log") => {}
                Some(mean) => small(what.into(), 2.0 * mean * matched),
            }
        }
    }

    // The planted share times the number of linked items.
    for row in report["leaks"]["plants_in_gaps"].as_array().unwrap() {
        match row["real_percent"].as_f64() {
            None => drop(held.insert("planted share")),
            Some(percent) => small("planted".into(), percent * matched / 100.0),
        }
    }

    // What is missing from a sum with one gap.
    let values = |name: &str| -> Vec<Value> {
        let counts = sample[name].as_object().unwrap();
        counts.values().cloned().collect()
    };
    let twice = exact(&sample["unmatched"]).map(|n| Value::from(2.0 * n));
    let twice = twice.unwrap_or(Value::Null);
    let excluded = [values("excluded"), vec![sample["eligible"].clone()]].concat();
    let parts = ["matched", "unmatched", "reserved"].map(|name| sample[name].clone());
    let two = |whole: &Value, part: &Value| (whole.clone(), vec![part.clone(), Value::Null]);
    let mut sums = vec![
        (sample["linked_pairs"].clone(), excluded),
        (sample["eligible"].clone(), parts.to_vec()),
        (twice.clone(), values("unmatched_by_domain")),
        (twice.clone(), values("unmatched_by_blocks")),
        (twice, values("unmatched_by_degree_band")),
    ];
    for flagged in sample["flagged"].as_array().unwrap() {
        sums.push(two(&sample["matched"], flagged));
    }
    for chain in values("relations") {
        sums.push(two(&chain[0], &chain[1]));
        sums.push(two(&chain[1], &chain[2]));
        sums.push(two(&chain[0], &chain[2]));
    }
    for subset in report["subsets"].as_array().into_iter().flatten() {
        sums.push(two(&sample["matched"], &subset["matches"]));
    }
    for (whole, parts) in sums {
        let gaps = parts.iter().filter(|part| exact(part).is_none()).count();
        if parts.iter().any(|part| part == "held back") {
            held.insert("sum");
        }
        if let (Some(whole), 1) = (exact(&whole), gaps) {
            let rest: f64 = parts.iter().filter_map(exact).sum();
            small(format!("missing from {parts:?}"), whole - rest);
        }
    }
    (found, held)
}

#[test]
fn no_small_count_can_be_worked_out_from_a_public_report() {
    let dir = tempfile::tempdir().unwrap();
    let vault_dir = dir.path().join("vault");
    vault(&vault_dir);
    let mut held = BTreeSet::new();
    let mut complete = 0;
    for sample_size in [10, 14, 20, 30, 45, 60, 80, 120] {
        let design = Design {
            sample_size,
            smallest_sample: 5,
            ..Design::small()
        };
        let subject = Subject::rehearsal(&vault_dir, design).unwrap();
        let place = private(&dir.path().join(format!("private-{sample_size}")));
        let repository = dir.path().join(format!("repository-{sample_size}"));
        let mut ledger = ledger(Folder::new(&repository), &subject);
        let ending = execute(&subject, &place, &mut ledger).unwrap();
        complete += usize::from(ending == Ending::Complete);
        let public = files(&repository.join(RESULTS_PATH));
        let report = public
            .iter()
            .find(|(name, _)| name.ends_with("report.json"));
        let report: Value = serde_json::from_slice(report.unwrap().1).unwrap();
        let (found, kinds) = recovered(&report);
        assert!(found.is_empty(), "{sample_size} pairs: {found:#?}");
        held.extend(kinds);
    }
    println!("{complete} complete, held back: {held:?}");
    // Each of the three was there to be found.
    assert_eq!(held.len(), 3, "{held:?}");
}

/// Section 14, "Determinism", at full size: the registered sizes, a full vault, and
/// the real path of a line through git to a local remote.
#[test]
#[ignore = "takes about a quarter of an hour"]
fn a_full_rehearsal_through_git_is_the_same_on_one_thread_and_forty() {
    let dir = tempfile::tempdir().unwrap();
    let vault_dir = dir.path().join("vault");
    synthetic::write(&Row::WordingOnly.spec(Size::Full), &vault_dir).unwrap();
    let subject = Subject::rehearsal(&vault_dir, Design::default()).unwrap();
    let runs = [40, 1].map(|threads| {
        let place = dir.path().join(format!("private-{threads}"));
        let repository = Repository::new(subject.digest());
        let started = std::time::Instant::now();
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads);
        let ending = pool
            .build()
            .unwrap()
            .install(|| execute(&subject, &private(&place), &mut repository.ledger()).unwrap());
        let seconds = started.elapsed().as_secs();
        println!("{threads} threads: {ending:?} in {seconds} s");
        assert_eq!(ending, Ending::Complete);
        assert_eq!(
            repository.states(),
            [State::Prepared, State::Scoring, State::Complete]
        );
        let written = files(&place);
        for name in ["report.json", "report.md"] {
            let pushed = repository.published_file(&format!("{RESULTS_PATH}/{name}"));
            assert!(pushed.as_bytes() == written[&format!("coanalysis-debian-1/public/{name}")]);
        }
        let report = &written["coanalysis-debian-1/public/report.json"];
        let (found, _) = recovered(&serde_json::from_slice(report).unwrap());
        assert!(found.is_empty(), "{found:#?}");
        written
    });
    assert!(runs[0].len() > 5);
    assert!(
        runs[0] == runs[1],
        "output differs between 1 and 40 threads"
    );
}
