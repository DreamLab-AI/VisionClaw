//! Invented releases, one for each rule, and invented scores with a planted answer.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use later_links::cases::{Answer, Cases, Question, Set, CONTROLS, FEWEST};
use later_links::meaning::{Model, Vectors};
use later_links::release::Release;
use later_links::report::{Label, Results};
use later_links::score::{halves, whole, Scored, Scorer};
use later_links::seeds::Seeds;

/// A package: name, source, extra fields.
type Package = (String, String, String);

/// Words that name no package: letters only, no plural.
fn word(n: usize) -> String {
    let letter = |k: usize| char::from(b'a' + (k % 26) as u8);
    format!("w{}{}{}q", letter(n), letter(n / 26), letter(n / 676))
}

fn name(n: usize) -> String {
    format!("p{}x", word(n))
}

/// Eighty packages, each with a text of its own; every third needs two others.
fn plain() -> Vec<Package> {
    let fields = |n: usize| {
        let mut fields = String::new();
        if n.is_multiple_of(3) {
            let _ = writeln!(fields, "Depends: {}, {}", name(n / 3 + 1), name(n / 5 + 2));
        }
        fields
    };
    let package = |n| (name(n), name(n), fields(n));
    (0..80).map(package).collect()
}

fn release(packages: &[Package]) -> Release {
    let mut text = String::new();
    for (n, (package, source, fields)) in packages.iter().enumerate() {
        let words: Vec<String> = (0..60).map(|k| word(5_000 + 7 * n + k)).collect();
        let first = words[..30].join(" ");
        let second = words[30..].join(" ");
        let _ = write!(
            text,
            "Package: {package}\nSource: {source} (1)\nMaintainer: M\nSection: s\n\
             Description: A {first}. The {second}\n{fields}\n"
        );
    }
    Release::read(&text, "")
}

fn seeds() -> Seeds {
    Seeds {
        step: "test".into(),
    }
}

fn set(packages: &mut [Package], n: usize, field: &str) {
    packages[n].2 = field.to_owned() + "\n";
}

/// The new need of package 40 for 70, as counted, after `change`.
fn became(change: impl Fn(&mut Vec<Package>, &mut Vec<Package>)) -> BTreeMap<String, usize> {
    let (mut old, mut new) = (plain(), plain());
    set(&mut new, 40, &format!("Depends: {}", name(70)));
    change(&mut old, &mut new);
    let cases = Cases::new(&release(&old), &release(&new), &seeds());
    let mut counts = cases.counts;
    counts.remove("new needs between packages of both releases");
    counts
}

fn only(what: &str) -> BTreeMap<String, usize> {
    BTreeMap::from([(what.to_owned(), 1)])
}

#[test]
fn a_new_need_is_a_case_with_twenty_comparable_controls() {
    let mut new = plain();
    set(&mut new, 40, &format!("Depends: {}", name(70)));
    // Linked only in the newer release: no control of 40.
    set(&mut new, 71, &format!("Suggests: {}", name(40)));
    let (old, new) = (release(&plain()), release(&new));
    let cases = Cases::new(&old, &new, &seeds());
    let main: Vec<&Question> = cases
        .questions
        .iter()
        .filter(|q| q.set == Set::Main)
        .collect();
    assert_eq!(main.len(), 1);
    let members: BTreeSet<&String> = main[0].members.iter().collect();
    assert_eq!(members.len(), CONTROLS + 1);
    assert!(members.contains(&name(70)) && !members.contains(&name(71)));
    assert_eq!(cases.answers[0].truth, name(70));
    let of = |n: &String| old.needed_by[old.page(n).unwrap()].len();
    assert!(
        members.iter().all(|m| of(m) == of(&name(70))),
        "equally popular"
    );
    let again = Cases::new(&old, &new, &seeds());
    assert_eq!(cases.questions, again.questions);
}

#[test]
fn each_rule_drops_what_it_should() {
    assert_eq!(became(|_, _| {}), only("cases"));
    // A link of any kind before.
    let before = became(|old, _| set(old, 70, &format!("Enhances: {}", name(40))));
    assert_eq!(before, BTreeMap::new());
    let implied = became(|old, new| {
        for list in [old, new] {
            set(list, 41, &format!("Depends: {}", name(70)));
        }
    });
    assert_eq!(implied, only("cases"), "41 is not on the way from 40");
    let implied = became(|old, new| {
        set(old, 40, &format!("Depends: {}", name(41)));
        for list in [old, new] {
            set(list, 41, &format!("Depends: {}", name(70)));
        }
    });
    assert_eq!(implied, only("dropped: already implied"));
    let version = became(|old, new| {
        for list in [old, new] {
            list.push((
                format!("{}2", name(70)),
                format!("{}2", name(70)),
                String::new(),
            ));
        }
    });
    assert_eq!(version, only("dropped: another version"));
    let named = became(|old, new| {
        for list in [old, new] {
            // The fixture's own field comes first and is overwritten.
            set(list, 70, &format!("Description: Made for {}", name(40)));
        }
    });
    assert_eq!(named, only("dropped: the text names it"));
    let nested = became(|old, new| {
        for list in [old, new] {
            let long = format!("lib{}-{}", name(40), word(9));
            list[70] = (long.clone(), long, String::new());
        }
        let long = format!("Depends: lib{}-{}", name(40), word(9));
        set(new, 40, &long);
    });
    assert_eq!(nested, only("dropped: names nest"));
}

#[test]
fn a_package_that_only_moved_is_no_case() {
    let moved = "dropped: only moved to another source";
    // 40 needed the package before; it came from 71 then and from 70 now.
    let same_need = became(|old, new| {
        old.push(("tool".into(), name(71), String::new()));
        new.push(("tool".into(), name(70), String::new()));
        set(old, 40, "Depends: tool");
        set(new, 40, "Depends: tool");
    });
    assert_eq!(same_need, only(moved));
    // It did not, but the package came from elsewhere.
    let other_source = became(|old, new| {
        old.push(("tool".into(), name(71), String::new()));
        new.push(("tool".into(), name(70), String::new()));
        set(new, 40, "Depends: tool");
    });
    assert_eq!(other_source, only(moved));
    // A package that is new altogether is a case.
    let fresh = became(|_, new| {
        new.push(("tool".into(), name(70), String::new()));
        set(new, 40, "Depends: tool");
    });
    assert_eq!(fresh, only("cases"));
}

fn vectors(old: &Release) -> Vectors {
    let pages = 0..old.names.len();
    let mut texts: BTreeSet<String> = pages.clone().map(|p| whole(old, p)).collect();
    texts.extend(pages.flat_map(|p| halves(old, p)));
    let id = std::thread::current().id();
    let file = std::env::temp_dir().join(format!("later-{}-{id:?}", std::process::id()));
    Vectors::make(&Model::StandIn, &texts, &file).unwrap();
    let vectors = Vectors::load(&file).unwrap();
    std::fs::remove_file(file).unwrap();
    vectors
}

/// Check 1 rests on this: a known need leaves no trace in the scores.
#[test]
fn a_removed_link_scores_as_if_it_had_never_been() {
    let with = plain();
    let mut without = plain();
    // Package 30 needs 11 and 8.
    set(&mut without, 30, &format!("Depends: {}", name(8)));
    let (with, without) = (release(&with), release(&without));
    assert_ne!(with.needs, without.needs);
    let question = Question {
        set: Set::KnownNeed,
        id: 0,
        page: name(30),
        members: (9..30).map(name).collect(),
    };
    let texts = vectors(&with);
    let a = Scorer::new(&with, &texts).score(&question).unwrap();
    let b = Scorer::new(&without, &texts).score(&question).unwrap();
    assert_eq!(a, b);
    assert!(a.scores.iter().any(|s| s[1] > 0.0), "something is shared");
}

#[test]
fn the_other_half_of_a_page_is_found_only_if_it_is_like_the_first() {
    let old = release(&plain());
    let texts = vectors(&old);
    let question = Question {
        set: Set::Halves,
        id: 0,
        page: name(3),
        members: vec![name(3), name(60)],
    };
    let scored = Scorer::new(&old, &texts).score(&question).unwrap();
    // The invented halves share no word, so nothing may be found.
    assert_eq!(scored.scores[0][3], scored.scores[1][3]);
}

/// Invented scores: `better(case, method)` is the chance that the truth wins.
fn invented(better: impl Fn(Set, usize, usize) -> f64, dropped: impl Fn(usize) -> bool) -> Outcome {
    let (mut questions, mut answers, mut scored) = (vec![], vec![], vec![]);
    for set in [
        Set::Main,
        Set::Archive,
        Set::Soft,
        Set::KnownNeed,
        Set::Halves,
    ] {
        for id in 0..600 {
            let members: Vec<String> = (0..21).map(|m| format!("m{}", id + m)).collect();
            let scores = (0..21).map(|m| {
                std::array::from_fn(|k| {
                    let chance = |salt: usize| {
                        let x = (id * 7_919 + k * 104_729 + m * 1_299_709 + salt) as u64;
                        (x.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40) as f64 / 16_777_216.0
                    };
                    let checked = !matches!(set, Set::Main | Set::Archive | Set::Soft);
                    let p = if checked { 0.9 } else { better(set, id, k) };
                    if m == 0 && chance(1) < p {
                        2.0
                    } else {
                        chance(2)
                    }
                })
            });
            scored.push(Scored {
                set,
                id,
                members: members.clone(),
                scores: scores.collect(),
            });
            answers.push(Answer {
                set,
                id,
                truth: members[0].clone(),
                dropped_a_need: dropped(id),
                same_maintainer: id % 4 == 0,
            });
            questions.push(Question {
                set,
                id,
                page: format!("q{}", id / 2),
                members,
            });
        }
    }
    Outcome {
        questions,
        answers,
        scored,
    }
}

struct Outcome {
    questions: Vec<Question>,
    answers: Vec<Answer>,
    scored: Vec<Scored>,
}

impl Outcome {
    fn lists(&self) -> Vec<later_links::score::Listed> {
        let pages: BTreeSet<&String> = self.questions.iter().map(|q| &q.page).collect();
        let list = |page: &&String| later_links::score::Listed {
            page: (*page).clone(),
            allowed: 100,
            first: vec![vec!["m0".to_owned()]; 8],
        };
        pages.iter().map(list).collect()
    }
}

#[test]
fn planted_gains_get_their_labels_and_marks() {
    // SN is better throughout,  TS only where a need was dropped, KW is no better.
    let better = |_: Set, id: usize, method: usize| match method {
        1 => 0.8,
        3 if id.is_multiple_of(2) => 0.9,
        _ => 0.0,
    };
    let made = invented(better, |id| id % 2 == 0);
    let seeds = seeds();
    let results = Results::new(&made.questions, &made.scored, &made.answers, &seeds);
    let checks = results.checks().unwrap();
    assert!(checks.pass(), "{}", checks.markdown());
    let report = results.report(&made.lists()).unwrap();
    let [sn, kw, ts, em, _] = &report.primary[..] else {
        panic!("five methods")
    };
    assert_eq!(
        (sn.label, sn.may_rest_on_migrations),
        (Label::Predicts, false)
    );
    assert_eq!(
        (ts.label, ts.may_rest_on_migrations),
        (Label::Predicts, true)
    );
    assert_ne!(kw.label, Label::Predicts);
    assert_ne!(em.label, Label::Predicts);
    assert_eq!(report.meaning, "worse");
    assert!((report.main.a[1].value - 0.9).abs() < 0.03);
}

/// Planted faults: each check must be able to fail.
#[test]
fn the_checks_fail_when_they_should() {
    let seeds = seeds();
    for (set, method) in [(Set::KnownNeed, 5), (Set::KnownNeed, 1), (Set::Halves, 4)] {
        let mut made = invented(|_, _, _| 0.0, |_| false);
        for s in made.scored.iter_mut().filter(|s| s.set == set) {
            s.scores.iter_mut().for_each(|row| row[method] = 0.0);
        }
        let results = Results::new(&made.questions, &made.scored, &made.answers, &seeds);
        let failed: Vec<_> = results.checks().unwrap().0;
        assert_eq!(failed.iter().filter(|c| !c.passes).count(), 1);
    }
}

/// Cases that share the needed package are not independent.
#[test]
fn shared_ends_widen_the_interval() {
    let width = |shared: bool| {
        let mut made = invented(
            |_, id, m| f64::from(u8::from(m == 1 && id % 4 == 0)),
            |_| false,
        );
        // Cases with a signal share few packages, or none.
        for (q, (s, a)) in made
            .questions
            .iter_mut()
            .zip(made.scored.iter_mut().zip(&mut made.answers))
        {
            let new = if shared {
                format!("t{}", q.id % 8)
            } else {
                format!("t{}", q.id)
            };
            q.members[0] = new.clone();
            s.members[0] = new.clone();
            a.truth = new;
        }
        let seeds = seeds();
        let results = Results::new(&made.questions, &made.scored, &made.answers, &seeds);
        let report = results.report(&made.lists()).unwrap();
        report.main.gain[0].interval.width()
    };
    assert!(width(true) > 2.0 * width(false));
}

/// The controls of a main case are of the section and popularity of the true link; the
/// case is dropped if there are too few.
#[test]
fn main_controls_match_the_true_link() {
    let run = |others: usize| {
        let (mut old, mut new) = (plain(), plain());
        for list in [&mut old, &mut new] {
            // Section t: the target and `others` more, as unpopular as it.
            for package in list.iter_mut().skip(70 - others).take(others + 1) {
                package.2 = "Section: t\n".into();
            }
        }
        set(&mut new, 40, &format!("Depends: {}", name(70)));
        let old = release(&old);
        let cases = Cases::new(&old, &release(&new), &seeds());
        let main = cases.questions.iter().find(|q| q.set == Set::Main).cloned();
        (old, main)
    };
    let (old, main) = run(FEWEST);
    let main = main.expect("just enough controls");
    assert_eq!(main.members.len(), FEWEST + 1);
    let page = |n: &String| old.page(n).unwrap();
    assert!(main.members.iter().all(|m| old.section[page(m)] == "t"));
    assert_eq!(run(FEWEST - 1).1, None);
}

#[test]
fn a_later_alternative_is_no_new_link() {
    let counts = became(|old, _| {
        set(old, 40, &format!("Depends: {} | {}", name(3), name(70)));
    });
    assert_eq!(counts, only("dropped: already an alternative"));
}

/// Planted fault of the review: 95% intervals under the name of 99.17%.
#[test]
fn the_family_has_the_wider_intervals() {
    let mut made = invented(|_, _, m| f64::from(u8::from(m == 1)) / 2.0, |_| false);
    made.answers
        .iter_mut()
        .for_each(|a| a.same_maintainer = false);
    let seeds = seeds();
    let results = Results::new(&made.questions, &made.scored, &made.answers, &seeds);
    let report = results.report(&made.lists()).unwrap();
    // The same cases on the same draws, at 95%.
    let same = report
        .secondary
        .iter()
        .find(|c| c.what == "Different maintainers");
    let ratio = report.main.gain[0].interval.width() / same.unwrap().gain[0].interval.width();
    assert!(
        (1.25..1.45).contains(&ratio),
        "2.64 / 1.96 = 1.35, not {ratio}"
    );
}

/// Planted fault of the review: the packages that need are not drawn.
#[test]
fn both_ends_widen_the_interval() {
    let width = |share: usize| {
        let mut made = invented(
            |_, id, m| f64::from(u8::from(m == 1 && id % 8 < 4)),
            |_| false,
        );
        for (q, a) in made.questions.iter_mut().zip(&made.answers) {
            q.page = format!("q{}", if share == 0 { a.id } else { a.id % share });
        }
        let seeds = seeds();
        let results = Results::new(&made.questions, &made.scored, &made.answers, &seeds);
        let report = results.report(&made.lists()).unwrap();
        report.main.gain[0].interval.width()
    };
    assert!(width(8) > 2.0 * width(0));
}

#[test]
fn main_controls_are_within_a_tenth_of_its_popularity() {
    let (mut old, mut new) = (plain(), plain());
    for list in [&mut old, &mut new] {
        // Package 70 is needed by twenty, 60 to 69 by none, in one section.
        for package in list.iter_mut().skip(60).take(11) {
            package.2 = "Section: t\n".into();
        }
        for n in 0..20 {
            let user = format!("u{}", word(300 + n));
            list.push((user.clone(), user, format!("Depends: {}\n", name(70))));
        }
    }
    set(&mut new, 40, &format!("Depends: {}", name(70)));
    let cases = Cases::new(&release(&old), &release(&new), &seeds());
    let count = |set| cases.questions.iter().filter(|q| q.set == set).count();
    assert_eq!((count(Set::Main), count(Set::Archive)), (0, 1));
    assert_eq!(cases.counts["dropped from Main: too few controls"], 1);
}
