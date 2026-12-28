use coanalysis::corpus::Snapshot;
use coanalysis::eligible::Ground;
use coanalysis::matching::Matching;
use coanalysis::names::fold_tokens;
use coanalysis::residue::{self, fold_again, HitKind, Residue};
use coanalysis::seeds::Seeds;
use coanalysis::text::{split_units, Texts};
use coanalysis::view::{Level, Views};
use rand::Rng;

use crate::vault::{ix, random, Shape, Vault};

fn vault() -> Vault {
    Vault::default()
        .page(
            "Zorb of Vell Colours",
            "aliases: [Quux Frame, QIT]\nslug: gronk-hold",
            "Text.",
        )
        .page("Reader", "", "The quux frame (QxF) waits.")
}

fn found(snapshot: &Snapshot, texts: &Texts, unit: &str) -> Residue {
    let page = ix(snapshot, "Zorb of Vell Colours");
    search(snapshot, texts, page, unit, &[])
}

/// Search a body from which some units, by number, are taken.
fn search(s: &Snapshot, texts: &Texts, page: usize, body: &str, gone: &[usize]) -> Residue {
    let units = split_units(body).into_iter().enumerate();
    let kept = units
        .filter(|(i, _)| !gone.contains(i))
        .map(|(_, u)| u.range);
    residue::search(body, kept, page, texts.names(), &s.corpus.resolver)
}

#[test]
fn every_planted_form_of_a_name_is_caught() {
    use HitKind::{Cased, Folded, Wikilink};
    let snapshot = vault().load();
    let texts = Texts::new(&snapshot.corpus);
    for (form, unit, kind) in [
        ("title", "The zorb of vell colours stays.", Folded),
        ("alias", "A quux frame.", Folded),
        ("slug", "See gronk-hold now.", Folded),
        ("link", "A [[Quux Frame|round thing]].", Wikilink),
        (
            "link by slug",
            "A [[gronk-hold#part|round thing]].",
            Wikilink,
        ),
        ("initials", "The ZoVC stays.", Cased),
        ("initials, short", "The ZVCs stay.", Cased),
        ("bracketed", "The QxF stays.", Cased),
        ("capitals", "Two QITs.", Cased),
        ("hyphenated", "A quux-frame-like thing.", Folded),
        ("joined", "A quuxframe.", Folded),
        ("plural", "Quux frames.", Folded),
        ("spelling", "Zorb of Vell Colors.", Folded),
        ("in code", "```\nquux frame\n```", Folded),
        ("in a label", "[[Reader|the quux frame]]", Folded),
    ] {
        let residue = found(&snapshot, &texts, unit);
        assert!(residue.hits.contains_key(&kind), "{form}: {residue:?}");
        // The remover sees what the searcher sees.
        let reread = Vault::default()
            .page(
                "Zorb of Vell Colours",
                "aliases: [Quux Frame, QIT]\nslug: gronk-hold",
                "Text.",
            )
            .page("Other", "", "The quux frame (QxF) waits.")
            .page("Reader", "", unit)
            .load();
        let texts = Texts::new(&reread.corpus);
        let page = ix(&reread, "Zorb of Vell Colours");
        assert_eq!(
            texts.page(ix(&reread, "Reader")).blocks(page),
            [0],
            "{form}"
        );
    }
}

/// The search joins units by its own code. It must find what the remover finds,
/// and nothing across what does not join.
#[test]
fn the_search_reaches_across_units_as_the_remover_does() {
    let title = (
        "page",
        "title: 'Zorb? Vell Quux (ZoVQ)'\nslug: other",
        "Text.",
    );
    let pieces = [
        "The zorb",
        "the vell",
        "quux",
        "Zorb? Vell",
        "Quux turns.",
        "ZoVQ",
        "Zo",
        "VQ",
        "[[page|x]]",
        "[[Zorb",
        "Quux]]",
        "A. The",
        "#",
        "- ",
        "| ",
        "1.",
        "```",
        "~~~",
    ];
    let joints = [
        " ", ". ", "? ", "\n", "\n", "\r\n", "\n\n", "\n \n", "\n- ", "\n# ", "\n| ",
    ];
    let mut rng = Seeds::default().generator("test/joining");
    let mut pick = |list: &[&'static str]| list[rng.gen_range(0..list.len() as u32) as usize];
    let bodies: Vec<String> = (0..1_500)
        .map(|_| {
            (0..5)
                .map(|_| pick(&pieces).to_owned() + pick(&joints))
                .collect()
        })
        .collect();
    let mut vault = Vault::default().page(title.0, title.1, title.2);
    for (i, body) in bodies.iter().enumerate() {
        vault = vault.page(&format!("Reader {i}"), "", body);
    }
    let snapshot = vault.load();
    let texts = Texts::new(&snapshot.corpus);
    let page = ix(&snapshot, "page");
    let (mut named, mut across) = (0, 0);
    for i in 0..bodies.len() {
        let reader = ix(&snapshot, &format!("Reader {i}"));
        let body = &snapshot.corpus.pages[reader].body;
        let blocks = texts.page(reader).blocks(page);
        let residue = search(&snapshot, &texts, page, body, &[]);
        assert_eq!(
            residue.is_clean(),
            blocks.is_empty(),
            "{body:?}: {residue:?}"
        );
        // Without the naming units nothing is left, although the rest move together.
        let rest = search(&snapshot, &texts, page, body, &blocks);
        assert!(rest.is_clean(), "{body:?}: {rest:?}");
        named += usize::from(!blocks.is_empty());
        across += usize::from(blocks.len() > 1);
    }
    assert!(
        named > 200 && across > 50,
        "{named} named, {across} across units"
    );
}

#[test]
fn ordinary_words_and_other_text_pass() {
    let snapshot = vault().load();
    let texts = Texts::new(&snapshot.corpus);
    // Other-case forms of case-matched names are counted, not failed.
    let ordinary = found(&snapshot, &texts, "One qit, a Qit, zvc and qxf.");
    assert!(ordinary.is_clean());
    assert_eq!(ordinary.other_case, 4);
    // Exact forms are not counted twice.
    assert_eq!(found(&snapshot, &texts, "QIT ZoVC").other_case, 0);
    for unit in [
        "A quux.\n\nFrame",
        "framequux framer",
        "xquux frame",
        "[[Reader|thing]]",
        "```\n[[gronk hol]]\n```",
        "",
    ] {
        let residue = found(&snapshot, &texts, unit);
        assert_eq!(residue.other_case, 0, "{unit}");
        assert!(residue.is_clean(), "{unit}: {residue:?}");
    }
}

#[test]
fn the_two_folds_agree_on_made_up_text() {
    const PIECES: [&str; 40] = [
        "is",
        "ys",
        "ed",
        "ing",
        "ation",
        "ations",
        "e",
        "es",
        "er",
        "ers",
        "our",
        "centre",
        "metre",
        "programme",
        "catalogue",
        "modelling",
        "labelling",
        "defence",
        "licence",
        "analogue",
        "grey",
        "behaviour",
        "s",
        "ss",
        "us",
        "ics",
        "ies",
        "ches",
        "xes",
        "zes",
        "ws",
        "Zo",
        "é",
        "ﬁ",
        "o\u{308}",
        "7",
        " ",
        "-",
        ".",
        "ß",
    ];
    let mut rng = Seeds::default().generator("test/folds");
    for _ in 0..50_000 {
        let count = rng.gen_range(1..7_u32);
        let text: String = (0..count)
            .map(|_| PIECES[rng.gen_range(0..PIECES.len() as u32) as usize])
            .collect();
        assert_eq!(fold_tokens(&text), fold_again(&text), "{text:?}");
    }
}

#[test]
fn a_matched_sample_is_clean_and_a_name_put_back_is_not() {
    let shape = Shape {
        pages: 300,
        links: 900,
        filler: 8,
    };
    let snapshot = random(&shape, "test/vault").load();
    let corpus = &snapshot.corpus;
    let texts = Texts::new(corpus);
    let ground = Ground::new(&snapshot, &texts);
    let views = Views::new(corpus, &texts, ground.graph());
    let seeds = Seeds::default();
    let mut matching = Matching::run(
        &ground,
        &ground.eligible(),
        seeds.generator("test/sample"),
        seeds.generator("test/match"),
        usize::MAX,
    );
    let check = |m: &Matching| residue::check(&m.items, &views, texts.names(), &corpus.resolver);
    assert!(check(&matching).is_clean());
    // Leave one naming unit in place.
    let item = matching
        .items
        .iter_mut()
        .find(|i| i.linked && !i.removals[0].blocks.is_empty())
        .unwrap();
    let naming = item.removals[0].blocks[0];
    item.removals[0].units.retain(|&u| u != naming);
    let kept = views.kept_units(item, Level::L3);
    assert!(kept[0].iter().any(|u| u.unit == naming));
    assert_eq!(check(&matching).hits.values().sum::<usize>().min(1), 1);
}
