//! Links to a page the reader may not see, in the graph the reader is given.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::node::Node;
use visionclaw_domain::utils::visibility_filter::subgraph_without;
use visionclaw_domain::utils::withheld_names::WithheldNames;

fn page(id: u32, identity: &str, label: &str) -> Node {
    let mut node = Node::new_with_id(identity.to_string(), Some(id));
    node.label = label.to_string();
    node.metadata = HashMap::from([("type".to_string(), "page".to_string())]);
    node
}

/// The definition of the one page that stays, once the others are removed.
fn after_with(text: &str, hidden: Vec<Node>) -> String {
    let mut stays = page(1, "Stays", "Stays");
    stays.metadata.insert("definition".into(), text.into());
    let mut graph = GraphData::new();
    graph.nodes = std::iter::once(stays).chain(hidden).collect();
    let out = subgraph_without(
        &Arc::new(graph),
        |n| n.id == 1,
        Arc::new(WithheldNames::complete([])),
    );
    let definition = out.nodes[0].metadata.get("definition");
    definition.cloned().unwrap_or_default()
}

fn after(text: &str) -> String {
    after_with(
        text,
        vec![page(2, "Projects/Secret Plan", "Operation Gull")],
    )
}

#[test]
fn every_way_of_writing_a_link_goes() {
    let forms = [
        "[[Secret Plan]]",
        "[[ secret_plan ]]",
        "[[Secret Plan#Why|zebra]]",
        "[[Secret Plan^ab|zebra]]",
        "| [[Secret Plan\\|zebra]] |",
        "[[Secret\nPlan]]",
        "[[Secret Plan.md|zebra]]",
        "[[Projects\\Secret Plan]]",
        "![[Secret Plan]]",
        "#[[Secret Plan]]",
        "{{embed [[Secret Plan]]}}",
        "[[[Secret Plan]]]",
        "[[Operation Gull]]",
        "[zebra](Secret%20Plan.md)",
        "[zebra](Secret%2520Plan.md)",
        "[zebra](<Secret Plan.md>)",
        "[zebra](Secret Plan.md)",
        "[zebra]( ./Projects/Secret%20Plan.md#^a \"t (x)\")",
        "[zebra](Secret&#32;Plan.md)",
        "[zebra](Secret%20Plan.md",
        "[![i](a.png) zebra](Secret%20Plan.md)",
        "[zebra [x] ](Secret%20Plan.md)",
        "[zebra]([[Secret Plan]])",
        "[the zebra affair]([[Operation Gull]])",
        "[zebra][r]\n\n[r]: Secret%20Plan.md",
        "[zebra][]\n\n[zebra]: <Secret Plan.md> \"t\"",
        "[zebra]\n\n[zebra]: Secret%20Plan.md",
        "[zebra][r]\n\n[r]:\nSecret%20Plan.md\n\"Secret Plan\"",
        "<Secret%20Plan.md>",
        "<Secret Plan.md>",
        "<obsidian://open?vault=v&file=Secret%20Plan>",
        "<a href=\"Secret%20Plan.md\">zebra</a>",
        "<a href=Secret%20Plan.md>zebra</a>",
        "<A\nHREF = 'Secret Plan.md' >zebra</A >",
        "<a data-x=\"a>b\" href=\"Secret%20Plan.md\">zebra</a>",
        "<iframe src=\"Secret%20Plan.md\">",
        "[zebra](obsidian://open?file=Secret%20Plan)",
        "[zebra](logseq://graph/g?page=Secret%20Plan)",
        "[zebra](Se\u{200b}cret%20Plan.md)",
        "[[\u{ff33}ecret Plan]]",
        "[[Secret\u{a0}Plan]]",
        "[[Secret\u{2011}Plan]]",
    ];
    for form in forms {
        let out = after(&format!("A {form} B")).to_lowercase();
        for word in ["zebra", "secret", "gull"] {
            assert!(!out.contains(word), "{form:?} -> {out:?}");
        }
    }
}

#[test]
fn a_name_with_marks_in_it_is_still_that_name() {
    for (name, link) in [
        ("C#", "[zebra](C%23.md)"),
        ("What?", "[zebra](What%3F.md)"),
        ("A (b)", "[zebra](A%20(b).md)"),
        ("A [b]", "[[A [b]|zebra]]"),
        ("A [b]", "[zebra](A%20%5Bb%5D.md)"),
        ("100%", "[zebra](100%25.md)"),
        ("100% sure", "[zebra](<100% sure.md>)"),
        ("R&D", "[zebra](R&D.md)"),
        ("R&D;x", "[zebra](R&D;x.md)"),
        ("\u{dc}n\u{ef}", "[[u\u{308}NI\u{308}|zebra]]"),
        ("Zed, the", "[zebra](Zed%2C%20the.md)"),
        ("It's", "<a href=\"It's.md\">zebra</a>"),
    ] {
        let out = after_with(&format!("A {link} B"), vec![page(2, name, name)]);
        assert_eq!(out, "A  B", "{name:?} {link:?}");
    }
}

/// What names no hidden page stays, although it looks like a link or holds a hidden word.
#[test]
fn what_is_no_link_to_a_hidden_page_stays() {
    let hidden = || {
        vec![
            page(2, "Projects/Notes", "Notes"),
            page(3, "i", "i"),
            page(4, "Draft", "Draft"),
        ]
    };
    for text in [
        "see [the paper][12] below",
        "m[i][j] = 0",
        "arr[notes] = 1",
        "[x](https://example.com/Notes)",
        "[x](//example.com/Notes)",
        "[x](www.example.com/notes)",
        "[x](ftp://example.com/notes/a.txt)",
        "[x](zotero://select/notes)",
        "<https://example.com/notes>",
        "<a href=\"https://example.com/notes\">site</a>",
        "[x](#Notes)",
        "[[Stays#Notes]]",
        "[x](Stays.md#Draft)",
        "[x](files/notes.pdf)",
        "I wrote notes and a draft.",
        "- [x] done [ ] not",
        "[see](Other.md \"Notes\")",
        "<span class=\"draft\">t</span>",
        "<div id=notes>t</div>",
    ] {
        let text = format!("A {text} B");
        assert_eq!(after_with(&text, hidden()), text);
    }
}

#[test]
fn any_text_is_read_without_a_panic() {
    let bits = [
        "[",
        "]",
        "(",
        ")",
        "<",
        ">",
        "\\",
        "\"",
        "'",
        ":",
        "!",
        " ",
        "\n",
        "|",
        "#",
        "%",
        "&",
        ";",
        "=",
        "a",
        "\u{e9}",
        "/",
        "href",
        "</a",
        "[[",
        "]]",
        "](",
        "][",
        "]:",
        "Secret Plan",
        ".md",
        "%20",
        "\u{200b}",
    ];
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for _ in 0..50_000 {
        let text: String = (0..1 + next(24)).map(|_| bits[next(bits.len())]).collect();
        after(&text);
    }
}

#[test]
fn a_megabyte_of_hostile_text_is_read_in_bounded_time() {
    for unit in [
        "](",
        "[x](",
        "[[",
        "<a ",
        "<a\"",
        "<a href=",
        "]: ",
        "[a]: ",
        "](a/a/a/a/",
        "](a ",
        "][",
        "]( <",
        "[[a/a/a/a/a/a/a/a/a/a/a/a/a/a/a/a/a/a/a/a]]",
        "![",
    ] {
        let text = unit.repeat((1 << 20) / unit.len());
        let started = Instant::now();
        after(&text);
        let took = started.elapsed();
        // Far above what a debug build needs: this catches a quadratic pass only.
        assert!(took < Duration::from_secs(60), "{unit:?} took {took:?}");
    }
}
