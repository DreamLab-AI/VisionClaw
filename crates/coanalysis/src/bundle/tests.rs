use super::*;
use crate::matching::{Item, Removal};
use crate::seeds::Seeds;
use crate::synth::{self, Size, Spec};
use crate::view::{Level, Views};

fn request() -> Request {
    Request {
        method: 1,
        kind: Kind::MissingLink,
        limit: 10,
        seed: 1,
        synthetic: true,
        real_corpus: false,
    }
}

fn complete(snapshot: &str) -> String {
    format!(
        "{{\"question\":\"coanalysis-1\",\"snapshot\":\"{snapshot}\",\"freeze\":\"f\",\
         \"commit\":\"c\",\"state\":\"complete\",\"time\":\"t\"}}\n"
    )
}

fn why(outcome: Result<(), MakeError>) -> &'static str {
    match outcome {
        Err(MakeError::Refused(why)) => why,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_real_corpus_waits_for_the_registered_run() {
    let real = Request {
        synthetic: false,
        real_corpus: true,
        ..request()
    };
    let unsaid = Request {
        real_corpus: false,
        ..real
    };
    let log = complete(REGISTERED_SNAPSHOT);
    for digest in [REGISTERED_SNAPSHOT, "another"] {
        // Not said to be real.
        assert!(why(guard(digest, false, &unsaid, Some(&log))).contains("--i-know"));
        // Said, but no run is complete.
        for log in [None, Some(""), Some("not a line\n")] {
            assert!(why(guard(digest, false, &real, log)).contains("complete"));
        }
        let other = complete("another");
        assert!(why(guard(digest, false, &real, Some(&other))).contains("complete"));
        let scoring = log.replace("\"complete\"", "\"scoring\"");
        assert!(why(guard(digest, false, &real, Some(&scoring))).contains("complete"));
        assert!(guard(digest, false, &real, Some(&log)).is_ok());
    }
    // Neither the mark nor the run log makes the registered snapshot synthetic.
    let made_up = request();
    assert!(why(guard(REGISTERED_SNAPSHOT, true, &made_up, Some(&log))).contains("registered"));
    let both = Request {
        real_corpus: true,
        ..made_up
    };
    assert!(why(guard(REGISTERED_SNAPSHOT, true, &both, Some(&log))).contains("not both"));
    assert!(why(guard("another", false, &made_up, None)).contains("SYNTHETIC"));
    assert!(guard("another", true, &made_up, None).is_ok());
}

/// The pair view is the unedited view of an unlinked pair that the registered
/// methods are given, without copying the texts for every pair.
#[test]
fn a_pair_scores_as_in_the_unedited_view() {
    let dir = tempfile::tempdir().unwrap();
    synth::write(
        &Spec::wording_only(Size::Small),
        dir.path(),
        &Seeds::default(),
    )
    .unwrap();
    let snapshot = Snapshot::load(dir.path()).unwrap();
    let texts = Texts::new(&snapshot.corpus);
    let ground = Ground::new(&snapshot, &texts);
    let work = Work {
        snapshot: &snapshot,
        texts: &texts,
        ground: &ground,
        named: named(&snapshot),
    };
    let counts = Counts::new(&snapshot, &texts, &ground);
    let views = Views::new(&snapshot.corpus, &texts, ground.graph());
    let pairs = work.pairs(Kind::MissingLink);
    assert!(pairs.len() > 1_000);
    let none = |hidden| Removal {
        hidden,
        keys: Vec::new(),
        blocks: Vec::new(),
        units: Vec::new(),
        neighbours: Vec::new(),
    };
    for &pair in pairs.iter().step_by(pairs.len() / 500) {
        let [a, b] = pair;
        let item = Item {
            id: 0,
            linked: false,
            a,
            b,
            partner_item: 0,
            draw: 1,
            wide: false,
            removals: [none(b), none(a)],
        };
        let view = views.view(&item, Level::L0);
        let registered = methods::score_all(&view, a as u32, b as u32).unwrap();
        let ours = PairView {
            counts: &counts,
            texts: &texts,
            pair,
        };
        assert_eq!(ours.scores().unwrap(), registered);
    }
}

#[test]
fn a_claim_is_normalised_however_it_was_typed() {
    let composed = text_claim("Caf\u{e9} is  old").unwrap();
    assert_eq!(composed, text_claim("cafe\u{301} IS old ").unwrap());
    assert_ne!(
        composed,
        Claim::text_from_nfc("cafe\u{301} is old").unwrap()
    );
    assert!(text_claim(" \n").is_err());
}
