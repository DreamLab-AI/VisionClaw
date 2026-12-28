use coanalysis::corpus::Snapshot;
use coanalysis::eligible::Ground;
use coanalysis::matching::{Item, Matching, Removal};
use coanalysis::seeds::Seeds;
use coanalysis::text::Texts;
use coanalysis::view::{Level, View, Views};

use crate::vault::{ix, random, Shape, Vault};

fn fixture() -> Vault {
    Vault::default()
        .page(
            "Ana",
            "aliases: [Old Anas, A]\nuses: ['[[Bol]]', '[[Hub]]']",
            "Intro words. A [[Bol|round]] secret. Follow on. More text https://x.org/bol-x. The hub",
        )
        .page("Bol", "uses: ['[[Hub]]']", "Bol text")
        .page("Hub", "", "Hub text text")
        .page("Far", "related-to: ['[[Hub]]']", "Secret far words")
}

fn item(s: &Snapshot, linked: bool, ends: [(&str, &str); 2], units: [&[usize]; 2]) -> Item {
    let removals = [0, 1].map(|end| {
        let hidden = ix(s, ends[end].1);
        Removal {
            hidden,
            keys: Vec::new(),
            blocks: Vec::new(),
            units: units[end].to_vec(),
            neighbours: vec![hidden],
        }
    });
    Item {
        id: 0,
        linked,
        a: ix(s, ends[0].0),
        b: ix(s, ends[1].0),
        partner_item: 1,
        draw: 1,
        wide: false,
        removals,
    }
}

fn with(check: impl FnOnce(&Snapshot, &Views<'_>)) {
    let snapshot = fixture().load();
    let texts = Texts::new(&snapshot.corpus);
    let ground = Ground::new(&snapshot, &texts);
    let views = Views::new(&snapshot.corpus, &texts, ground.graph());
    check(&snapshot, &views);
}

#[test]
fn levels_of_a_linked_pair() {
    with(|s, views| {
        let [ana, bol, hub] = ["Ana", "Bol", "Hub"].map(|p| ix(s, p));
        let item = item(s, true, [("Ana", "Bol"), ("Bol", "Ana")], [&[1, 2], &[]]);
        let at = |level| views.view(&item, level);
        let l0 = at(Level::L0);
        assert_eq!(l0.pages(), [ana, bol]);
        let mut both = vec![bol, hub];
        both.sort_unstable();
        assert_eq!(l0.neighbours(ana), both);
        assert_eq!(l0.degree(bol), 2);
        // Unit 3 has the name in a URL: named as written, but not in the text.
        assert!(l0.names_other(ana) && !l0.names_other(bol));
        let full = [
            "intro", "word", "round", "secret", "follow", "on", "more", "text", "the", "hub",
        ];
        assert_eq!(l0.text(ana), full);
        let l1 = at(Level::L1);
        assert_eq!(
            l1.text(ana),
            l0.text(ana),
            "KW and TS are equal at L0 and L1"
        );
        assert_eq!(
            (l1.neighbours(ana), l1.neighbours(bol)),
            (&[hub][..], &[hub][..])
        );
        // From the definition: units 1 and 2, and unit 3 with the unit after it.
        assert_eq!(at(Level::L2).text(ana), ["intro", "word"]);
        assert_eq!(
            views.removed_units(&item, Level::L2),
            [vec![1, 2, 3, 4], vec![]]
        );
        // L3 is what the item says.
        assert_eq!(
            at(Level::L3).text(ana),
            ["intro", "word", "more", "text", "the", "hub"]
        );
        assert_eq!(at(Level::L3).neighbours(ana), [hub]);
        assert_eq!(l0.title_tokens(ana), ["ana", "old"]);
    });
}

#[test]
fn a_link_with_another_label_stops_naming_at_l1() {
    let vault = Vault::default()
        .page("Ana", "uses: ['[[Bol]]']", "A [[Bol|round]] thing. Two")
        .page("Bol", "", "Text");
    let snapshot = vault.load();
    let texts = Texts::new(&snapshot.corpus);
    let ground = Ground::new(&snapshot, &texts);
    let views = Views::new(&snapshot.corpus, &texts, ground.graph());
    let item = item(
        &snapshot,
        true,
        [("Ana", "Bol"), ("Bol", "Ana")],
        [&[0, 1], &[]],
    );
    let names = |level| views.view(&item, level).names_other(item.a);
    assert_eq!(Level::ALL.map(names), [true, false, false, false]);
}

#[test]
fn an_unlinked_pair_loses_its_partners_only_at_l3() {
    with(|s, views| {
        let [ana, far, hub] = ["Ana", "Far", "Hub"].map(|p| ix(s, p));
        let item = item(s, false, [("Ana", "Bol"), ("Far", "Hub")], [&[1, 2], &[]]);
        for level in [Level::L0, Level::L1, Level::L2] {
            let view = views.view(&item, level);
            assert_eq!((view.degree(ana), view.degree(far)), (2, 1));
            assert!(view.text(ana).contains(&"secret".to_owned()));
        }
        let view = views.view(&item, Level::L3);
        assert_eq!(view.neighbours(ana), [hub]);
        assert!(view.neighbours(far).is_empty());
        assert!(!view.text(ana).contains(&"secret".to_owned()));
    });
}

#[test]
fn word_counts_leave_the_two_pages_out() {
    with(|s, views| {
        let item = item(s, true, [("Ana", "Bol"), ("Bol", "Ana")], [&[1, 2], &[]]);
        for level in Level::ALL {
            let view = views.view(&item, level);
            assert_eq!(view.pages_counted(), 2);
            // `Hub`: hub text text. `Far`: secret far word.
            assert!((view.avgdl() - 3.0).abs() < 1e-12);
            assert_eq!(view.doc_freq("text"), 1);
            assert_eq!(view.doc_freq("hub"), 1);
            assert_eq!(view.doc_freq("round"), 0, "only in a scored page");
            assert_eq!(view.doc_freq("bol"), 0);
            assert_eq!(view.doc_freq("nowhere"), 0);
            // The removed word counts only where another page has it.
            assert_eq!(view.doc_freq("secret"), 1);
        }
    });
}

#[test]
#[should_panic(expected = "only the two pages")]
fn a_view_refuses_any_other_page() {
    with(|s, views| {
        let item = item(s, true, [("Ana", "Bol"), ("Bol", "Ana")], [&[], &[]]);
        let _ = views.view(&item, Level::L3).text(ix(s, "Hub"));
    });
}

#[test]
fn debug_output_holds_no_text() {
    with(|s, views| {
        let item = item(s, true, [("Ana", "Bol"), ("Bol", "Ana")], [&[], &[]]);
        let shown = format!("{:?}", views.view(&item, Level::L0));
        assert!(!shown.contains("secret") && !shown.contains("ana"));
    });
}

#[test]
fn at_l3_no_item_shows_its_link_or_its_names() {
    let shape = Shape {
        pages: 300,
        links: 900,
        filler: 8,
    };
    let snapshot = random(&shape, "test/vault").load();
    let texts = Texts::new(&snapshot.corpus);
    let ground = Ground::new(&snapshot, &texts);
    let views = Views::new(&snapshot.corpus, &texts, ground.graph());
    let seeds = Seeds::default();
    let matching = Matching::run(
        &ground,
        &ground.eligible(),
        seeds.generator("test/sample"),
        seeds.generator("test/match"),
        usize::MAX,
    );
    let mut named_before = 0;
    for item in &matching.items {
        let shown = |view: &View<'_>, p: usize, q: usize| {
            let title = &view.title_tokens(q)[0];
            view.names_other(p) || view.neighbours(p).contains(&q) || view.text(p).contains(title)
        };
        let (a, b) = (item.a, item.b);
        let before = views.view(item, Level::L0);
        named_before += usize::from(shown(&before, a, b) || shown(&before, b, a));
        let after = views.view(item, Level::L3);
        assert!(!shown(&after, a, b) && !shown(&after, b, a));
        for (end, page) in [a, b].into_iter().enumerate() {
            assert_eq!(after.degree(page), before.degree(page) - 1);
            assert!(!after.neighbours(page).contains(&item.removals[end].hidden));
        }
    }
    assert!(named_before >= matching.pairs());
}
