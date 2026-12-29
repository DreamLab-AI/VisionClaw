//! The kinds of candidate that a rule finds: unexpected links, missing steps and
//! conflicting evidence, over planted synthetic vaults and small invented ones.

mod bundle_support;

use std::path::Path;

use bundle_support::{check_references, check_threads, page, planted, read, ruled, vault};
use coanalysis::bundle::{make, Count, Made};
use coanalysis::synth::{PlantKind, Size, Spec};
use visionclaw_candidate::{Kind, QuestionCode};

fn made(root: &Path, kind: Kind, limit: u32) -> (Made, Count) {
    let made = make(root, &ruled([kind], limit)).unwrap();
    let count = made.counts[0];
    (made, count)
}

/// The pages of every question, in its order.
fn asked(made: &Made) -> Vec<Vec<&str>> {
    let candidates = made.bundle.candidates().iter();
    let mut asked: Vec<Vec<&str>> = candidates
        .map(|c| c.question.pages().iter().map(|p| p.as_str()).collect())
        .collect();
    asked.sort_unstable();
    asked
}

const PLANTS: usize = 5;

// --- (d) unexpected links -----------------------------------------------------

#[test]
fn planted_unexpected_links_come_first() {
    for (spec, unplanted) in [
        (Spec::planted(Size::Small), 28),
        (Spec::no_signal(Size::Small), 37),
    ] {
        let (dir, cases) = planted(spec.clone(), PLANTS);
        // `K` is the number planted: the rule puts nothing before them.
        let (made, count) = made(dir.path(), Kind::UnexpectedLink, PLANTS as u32);
        check_references(dir.path(), &made);
        let asked = asked(&made);
        for (_, pages) in cases.iter().filter(|(k, _)| *k == PlantKind::Unexpected) {
            assert!(asked.contains(&pages.iter().map(String::as_str).collect()));
        }
        for candidate in made.bundle.candidates() {
            assert_eq!(candidate.question.code(), QuestionCode::RecordedLink);
            assert_eq!(candidate.evidence.paths.len(), 1);
            assert_eq!(candidate.finding.novelty, None);
            let [entry] = &read(dir.path(), &candidate.evidence.passages_for)[..] else {
                panic!("one page records it");
            };
            assert!(entry.contains(": bridges-to:\n"), "{entry}");
        }

        // What it reports of a vault with nothing planted, out of some 19,000.
        let (dir, _) = planted(spec, 0);
        let (_, without) = self::made(dir.path(), Kind::UnexpectedLink, 1);
        assert_eq!(without.found, unplanted);
        assert!(count.found <= unplanted + 2 * PLANTS, "{count:?}");
    }
}

#[test]
fn an_unexpected_link_does_not_depend_on_threads() {
    let (dir, _) = planted(Spec::wording_only(Size::Small), PLANTS);
    check_threads(dir.path(), &ruled([Kind::UnexpectedLink], 20));
}

/// `Odd Anvil` – `Far Beacon` in a vault whose other links are all expected.
/// `anvil` and `beacon` are added to the headers, `text` is the body of the anvil.
/// With `chain`, the friend of the anvil leads to the beacon in two more steps.
fn odd(anvil: &str, beacon: &str, text: &str, chain: bool) -> Vec<Vec<String>> {
    let dir = vault();
    let root = dir.path();
    page(
        root,
        "Odd Anvil.md",
        &format!("uses: ['[[Far Beacon]]']\n{anvil}"),
        text,
    );
    page(root, "Far Beacon.md", beacon, "Quince lantern orchard.");
    let steps = if chain {
        [
            "is-a: ['[[Beacon Friend]]']\n",
            "is-a: ['[[Far Beacon]]']\n",
        ]
    } else {
        ["", ""]
    };
    page(root, "Anvil Friend.md", steps[0], "Iron forge hammer.");
    page(
        root,
        "Beacon Friend.md",
        steps[1],
        "Quince lantern harbour.",
    );
    // Everything here names and links everything.
    let names = [
        "Bramble", "Cobalt", "Dapple", "Ember", "Fennel", "Gusset", "Hollow", "Indigo", "Juniper",
        "Kestrel", "Larder", "Mortar",
    ];
    for (i, name) in names.iter().enumerate() {
        let others: Vec<String> = names[i + 1..]
            .iter()
            .map(|n| format!("'[[{n}]]'"))
            .collect();
        let header = format!("is-a: [{}]\n", others.join(", "));
        let body = format!("{name}: {}", names.join(" and "));
        page(root, &format!("{name}.md"), &header, &body);
    }
    let (made, count) = made(root, Kind::UnexpectedLink, 100);
    assert!(count.considered >= 66, "{count:?}");
    check_references(root, &made);
    let ends = ["Odd Anvil", "Far Beacon"];
    asked(&made)
        .into_iter()
        .filter(|pages| *pages == ends)
        .map(|pages| pages.into_iter().map(str::to_owned).collect())
        .collect()
}

#[test]
fn each_part_of_the_rule_for_an_unexpected_link_counts() {
    let (friend, light) = (
        "is-a: ['[[Anvil Friend]]']\n",
        "is-a: ['[[Beacon Friend]]']\n",
    );
    let text = "Iron forge tongs.";
    assert_eq!(odd(friend, light, text, false).len(), 1);
    // The body names the other page.
    assert!(odd(friend, light, "Iron forge tongs of the Far Beacon.", false).is_empty());
    // A shared neighbour.
    assert!(odd(friend, friend, text, false).is_empty());
    // It is the only link of one page.
    assert!(odd("", light, text, false).is_empty());
    // No text, so nothing could be found in it.
    assert!(odd(friend, light, "", false).is_empty());
    // It follows from the other links.
    assert!(odd(friend, "", text, true).is_empty());
}

// --- (b) missing steps --------------------------------------------------------

/// The cases of one kind, as the names of their pages.
fn of_kind(cases: &[(PlantKind, Vec<String>)], kind: PlantKind) -> Vec<Vec<&str>> {
    let cases = cases.iter().filter(|(k, _)| *k == kind);
    cases
        .map(|(_, pages)| pages.iter().map(String::as_str).collect())
        .collect()
}

#[test]
fn planted_steps_are_found() {
    for (spec, unplanted) in [
        (Spec::planted(Size::Small), 0),
        (Spec::no_signal(Size::Small), 0),
        (Spec::wording_only(Size::Small), 0),
    ] {
        let (dir, cases) = planted(spec.clone(), PLANTS);
        let (made, _) = made(dir.path(), Kind::MissingStep, 100);
        check_references(dir.path(), &made);
        let asked = asked(&made);
        for pages in of_kind(&cases, PlantKind::Step) {
            assert!(asked.contains(&pages), "{pages:?}");
        }
        for candidate in made.bundle.candidates() {
            assert_eq!(candidate.question.code(), QuestionCode::StepProposed);
            assert_eq!(candidate.evidence.paths.len(), 2);
            assert!(!candidate.evidence.passages_for.is_empty());
        }

        let (dir, _) = planted(spec, 0);
        let (_, without) = self::made(dir.path(), Kind::MissingStep, 1);
        assert_eq!(without.found, unplanted);
        assert_eq!(made.counts[0].found, unplanted + PLANTS);
    }
}

#[test]
fn a_missing_step_does_not_depend_on_threads() {
    let (dir, _) = planted(Spec::wording_only(Size::Small), PLANTS);
    check_threads(dir.path(), &ruled([Kind::MissingStep], 20));
}

/// The questions about a vault of these pages, `(name, header, body)`.
fn steps(pages: &[(&str, &str, &str)]) -> Vec<Vec<String>> {
    let dir = vault();
    for (name, header, body) in pages {
        page(dir.path(), &format!("{name}.md"), header, body);
    }
    let (made, _) = made(dir.path(), Kind::MissingStep, 100);
    check_references(dir.path(), &made);
    let own = |pages: Vec<&str>| pages.into_iter().map(str::to_owned).collect();
    asked(&made).into_iter().map(own).collect()
}

const PUG: (&str, &str, &str) = ("Pug", "is-a: ['[[Hound]]', '[[Beast]]']\n", "Small.");
const BEAST: (&str, &str, &str) = ("Beast", "", "It breathes.");

#[test]
fn a_step_lies_between_where_one_half_is_recorded_and_the_other_named() {
    let hound = ("Hound", "", "It is old. A Beast that barks.");
    let found = steps(&[PUG, hound, BEAST]);
    assert_eq!(found, [["Pug", "Hound", "Beast"]]);
    // The other half is the one that is missing.
    let found = steps(&[
        ("Pug", "is-a: ['[[Beast]]']\n", "A small Hound."),
        ("Hound", "is-a: ['[[Beast]]']\n", "It barks."),
        BEAST,
    ]);
    assert_eq!(found, [["Pug", "Hound", "Beast"]]);
    // Each names the other, so both orders are asked.
    let found = steps(&[
        PUG,
        ("Hound", "", "A Beast that barks."),
        ("Beast", "", "The Hound is one."),
    ]);
    assert_eq!(
        found,
        [["Pug", "Beast", "Hound"], ["Pug", "Hound", "Beast"]]
    );
}

#[test]
fn no_step_is_missing_where_it_is_recorded_ruled_out_or_not_indicated() {
    let text = "A Beast that barks.";
    let kin = ("Kin", "is-a: ['[[Beast]]']\n", "A group.");
    for pages in [
        // Nothing names anything.
        vec![PUG, ("Hound", "", "It barks."), BEAST],
        // Recorded, directly or by a chain.
        vec![PUG, ("Hound", "is-a: ['[[Beast]]']\n", text), BEAST],
        vec![PUG, ("Hound", "is-a: ['[[Kin]]']\n", text), kin, BEAST],
        // The order is the other way.
        vec![
            PUG,
            ("Hound", "", text),
            ("Beast", "is-a: ['[[Hound]]']\n", ""),
        ],
        // Another link explains the name, or denies the step.
        vec![PUG, ("Hound", "uses: ['[[Beast]]']\n", text), BEAST],
        vec![
            PUG,
            ("Hound", "disjoint-with: ['[[Beast]]']\n", text),
            BEAST,
        ],
        vec![
            PUG,
            ("Hound", "", text),
            ("Beast", "contrasts-with: ['[[Hound]]']\n", ""),
        ],
        // A relation that does not chain.
        vec![
            ("Pug", "uses: ['[[Hound]]', '[[Beast]]']\n", ""),
            ("Hound", "", text),
            BEAST,
        ],
        // One of the three may not be named.
        vec![PUG, ("Hound", "public: false\n", text), BEAST],
    ] {
        assert_eq!(steps(&pages), Vec::<Vec<String>>::new(), "{pages:?}");
    }
}
