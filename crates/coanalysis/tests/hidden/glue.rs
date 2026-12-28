//! What joins the parts: gaps of real items, tools held out, and the plants of
//! names in every form.

use coanalysis::eligible::Ground;
use coanalysis::gaps::GapTexts;
use coanalysis::leaks::{check, Blind, Edited, Effort, Failure, Form};
use coanalysis::matching::{Item, Matching};
use coanalysis::scores::score_items;
use coanalysis::seeds::Seeds;
use coanalysis::text::Texts;
use coanalysis::view::{Level, Views};

use crate::vault::{ix, name, random, word, Shape, Vault};

fn sample(ground: &Ground<'_>, purpose: &str, target: usize) -> Vec<Item> {
    let eligible = ground.eligible();
    let [one, two] =
        ["sample", "match"].map(|s| Seeds::default().generator(&format!("test/{purpose}/{s}")));
    Matching::run(ground, &eligible, one, two, target).items
}

fn refs(items: &[Item]) -> Vec<&Item> {
    items.iter().collect()
}

/// Section 7.2: runs of removed units, and the masked words beside them.
#[test]
fn gaps_show_no_names() {
    let vault = Vault::default()
        .page(
            "Ana",
            "uses: ['[[Bol]]']",
            "One two [[Cid|that thing]] three. Here Bol waits. Then it stops. Far Cid stands five.",
        )
        .page("Bol", "", "Bol text")
        .page("Cid", "", "Cid text");
    let snapshot = vault.load();
    let texts = Texts::new(&snapshot.corpus);
    let ground = Ground::new(&snapshot, &texts);
    let gap_texts = GapTexts::new(&snapshot.corpus, &texts);
    let [ana, bol] = ["Ana", "Bol"].map(|p| ix(&snapshot, p));
    let units = texts.page(ana).removed_by(&texts.page(ana).blocks(bol));
    assert_eq!(units, [1, 2]);
    // "here bol wait" and "then it stop".
    assert_eq!(gap_texts.tokens_in(ana, &units), 6);
    let removal = |hidden, units| coanalysis::matching::Removal {
        hidden,
        keys: Vec::new(),
        blocks: Vec::new(),
        units,
        neighbours: vec![hidden],
    };
    let item = Item {
        id: 0,
        linked: true,
        a: ana,
        b: bol,
        partner_item: 1,
        draw: 1,
        wide: false,
        removals: [removal(bol, units), removal(ana, Vec::new())],
    };
    let example = gap_texts.example(&item);
    let [page, other] = &example.gaps.pages;
    assert!(other.gaps.is_empty());
    assert_eq!((page.body_units, page.gaps.len()), (4, 1));
    let gap = &page.gaps[0];
    assert_eq!((gap.first_unit, gap.tokens), (1, 6));
    assert_eq!(gap.before, ["one", "two", "PAGENAME", "three"]);
    assert_eq!(gap.after, ["far", "PAGENAME", "stand", "five"]);
    drop(ground);
}

/// Section 11: views without some pages score as a vault that never had them.
#[test]
fn pages_left_out_are_as_if_never_written() {
    let shape = Shape {
        pages: 240,
        links: 1_500,
        filler: 4,
    };
    let vault = random(&shape, "test/left-out");
    let whole = vault.load();
    let texts = Texts::new(&whole.corpus);
    let ground = Ground::new(&whole, &texts);
    let views = Views::new(&whole.corpus, &texts, ground.graph());
    let out: Vec<bool> = whole
        .corpus
        .pages
        .iter()
        .map(|p| p.tool.as_ref().is_some_and(|t| t.via.contains("t1")))
        .collect();
    assert!(out.contains(&true) && out.contains(&false));
    let mut items = sample(&ground, "left-out", 200);
    items.retain(|i| !out[i.a] && !out[i.b]);
    assert!(items.len() > 40, "{} items", items.len());
    let with = score_items(&refs(&items), &views.without(&out), Level::L3).unwrap();
    assert_ne!(with, score_items(&refs(&items), &views, Level::L3).unwrap());

    let stems: Vec<&str> = whole.corpus.pages.iter().map(|p| p.id.as_str()).collect();
    let part = vault
        .keep(|stem| !out[stems.iter().position(|s| *s == stem).unwrap()])
        .load();
    let new = |page: usize| ix(&part, stems[page]);
    let moved: Vec<Item> = items
        .iter()
        .map(|item| {
            let mut item = item.clone();
            (item.a, item.b) = (new(item.a), new(item.b));
            for removal in &mut item.removals {
                // A partner may be a page left out: then it is no neighbour.
                removal.neighbours.retain(|&page| !out[page]);
                for page in &mut removal.neighbours {
                    *page = new(*page);
                }
                removal.hidden = removal.neighbours.first().copied().unwrap_or(0);
            }
            item
        })
        .collect();
    let part_texts = Texts::new(&part.corpus);
    let part_ground = Ground::new(&part, &part_texts);
    let part_views = Views::new(&part.corpus, &part_texts, part_ground.graph());
    let fresh = score_items(&refs(&moved), &part_views, Level::L3).unwrap();
    // NM is 0 throughout; the other four must agree to the last bit.
    assert_eq!(with, fresh);
}

/// Section 7.4, *name*, in all eight forms, which made-up words cannot offer.
#[test]
fn a_name_is_caught_in_every_form() {
    const LAST: [&str; 5] = ["Colour", "Centre", "Optimization", "Program", "Behaviour"];
    let pages = 150;
    let title = |i: usize| format!("{} {}", name(i), LAST[i % 5]);
    let mut vault = Vault::default();
    for i in 0..pages {
        let links: Vec<String> = [1, 7]
            .iter()
            .map(|step| format!("'[[{}]]'", title((i + step) % pages)))
            .collect();
        let header = format!(
            "domain: d\naliases: ['{} Alias']\nuses: [{}]",
            name(1_000 + i),
            links.join(", ")
        );
        // `Q` keeps the abbreviation apart from all others.
        let short: String = word(i)[..6].to_uppercase();
        let own = format!("{} (Q{short}) opens the page.", title(i));
        let named = title((i + 1) % pages);
        let rest = format!("Some words follow. Near {named} it ends. More words. Yet more words.");
        vault = vault.page(&title(i), &header, &format!("{own} {rest}"));
    }
    let snapshot = vault.load();
    let texts = Texts::new(&snapshot.corpus);
    let ground = Ground::new(&snapshot, &texts);
    let views = Views::new(&snapshot.corpus, &texts, ground.graph());
    let gap_texts = GapTexts::new(&snapshot.corpus, &texts);
    let items = sample(&ground, "forms", 100);
    assert!(items.len() >= 40, "{} items", items.len());
    let edited = Edited {
        ground: &ground,
        views: &views,
        gap_texts: &gap_texts,
        items: &items,
    };
    let effort = Effort {
        seeds: 3,
        must_catch: 3,
        replicates: 99,
    };
    let leaks = check(&edited, &Seeds::rehearsal(), &effort);
    assert!(leaks.balance.passes() && leaks.residue.is_clean());
    assert_eq!(leaks.still_naming, 0);
    assert_eq!(leaks.name_plants.len(), 8 * 3);
    for row in &leaks.name_plants {
        assert_eq!(row.planted, row.wanted.min(items.len()), "{row:?}");
        assert_eq!(row.caught, row.planted_in_all, "{row:?}");
    }
    assert!(leaks.name_plants.iter().any(|r| r.form == Form::Spelling));
    for row in &leaks.balance_plants {
        assert_eq!(row.caught, row.planted_in_all, "{row:?}");
    }
    // The known blind spots stay blind.
    for row in &leaks.blind_plants {
        assert!(row.planted_in_all > 0);
        if row.plant == Blind::Paraphrase {
            assert_eq!(row.caught, 0);
        }
    }
    // So few items decide nothing about the gap classifier.
    let mut failures = leaks.failures(&effort);
    failures.retain(|f| {
        !matches!(
            f,
            Failure::GapClassifier | Failure::GapPlant | Failure::NotCertified
        )
    });
    assert!(failures.is_empty(), "{failures:?}");
}
