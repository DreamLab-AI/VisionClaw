//! The link forms that the review of the visibility filter tried, both ways: links to a hidden
//! page go, and text that only looks like one stays.

use std::sync::Arc;

use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::node::Node;
use visionclaw_domain::utils::visibility_filter::visible_subgraph;

/// The definition of a public page beside the hidden page `file`, titled `title`.
fn left(definition: &str, file: &str, title: &str, aliases: &[&str]) -> String {
    let mut stays = Node::new_with_id("Stays".into(), None);
    stays.id = 1;
    stays.label = "Stays".into();
    stays.metadata.insert("public".into(), "true".into());
    stays
        .metadata
        .insert("definition".into(), definition.into());
    let mut hidden = Node::new_with_id(file.into(), None);
    hidden.id = 2;
    hidden.label = title.into();
    hidden
        .metadata
        .insert("source_file".into(), format!("{file}.md"));
    hidden
        .metadata
        .insert("aliases".into(), serde_json::to_string(aliases).unwrap());
    let graph = GraphData {
        nodes: vec![stays, hidden],
        ..GraphData::default()
    };
    visible_subgraph(&Arc::new(graph), None, true).nodes[0].metadata["definition"].clone()
}

#[test]
fn no_form_of_a_link_names_the_hidden_page() {
    for link in [
        "![[Secret Plan]]",
        "[[ secret_plan ]]",
        "[[Secret Plan#Why|zebra]]",
        "[[Secret Plan^ab|zebra]]",
        "| [[Secret Plan\\|zebra]] |",
        "[[Secret\nPlan]]",
        "[[Secret Plan.md|zebra]]",
        "[[Projects\\Secret Plan]]",
        "{{embed [[Secret Plan]]}}",
        "[[[Secret Plan]]]",
        "[[Operation Gull]]",
        "`[[Secret Plan]]`",
        "[zebra](Secret%20Plan.md)",
        "[zebra](Secret%2520Plan.md)",
        "[zebra](<Secret Plan.md>)",
        "[zebra](Secret Plan.md)",
        "[zebra]( ./Projects/Secret%20Plan.md#^a \"t (x)\")",
        "[zebra](Secret&#32;Plan.md)",
        "[zebra](Secret%20Plan.md",
        "[zebra](Secret%20Plan.md \"\nmore\")",
        "![zebra](Secret%20Plan.png)",
        "[![i](a.png) zebra](Secret%20Plan.md)",
        "[zebra [x] ](Secret%20Plan.md)",
        "[zebra]([[Secret Plan]])",
        "[zebra][r]\n\n[r]: Secret%20Plan.md",
        "[zebra][r] [r]: <Secret Plan.md> \"Secret Plan\"",
        "[zebra][]\n\n[zebra]: <Secret Plan.md> \"t\"",
        "[zebra]\n\n[zebra]: Secret%20Plan.md",
        "[zebra][r]\n\n[r]:\nSecret%20Plan.md\n\"Secret Plan\"",
        "[it]](Secret%20Plan.md)",
        "<Secret%20Plan.md>",
        "<Secret Plan.md>",
        "<obsidian://open?vault=v&file=Secret%20Plan>",
        "obsidian://open?file=Secret%20Plan",
        "obsidian://open?path=%2Fv%2FProjects%2FSecret%20Plan.md",
        "[zebra](obsidian://open?file=Secret%20Plan)",
        "[zebra](logseq://graph/g?page=Secret%20Plan)",
        "<a href=\"Secret%20Plan.md\">zebra</a>",
        "<a href=Secret%20Plan.md>zebra</a>",
        "<A\nHREF = 'Secret Plan.md' >zebra</A >",
        "<a data-x=\"a>b\" href=\"Secret%20Plan.md\">zebra</a>",
        "<a class=\"x\n#\" href=\"Secret%20Plan.md\">zebra</a>",
        "<img src=\"Secret%20Plan.png\" alt=\"zebra\">",
        "<iframe src=\"Secret%20Plan.md\">",
    ] {
        let text = format!("Read {link} and more.");
        let left = left(&text, "Projects/Secret Plan", "Operation Gull", &[]);
        for word in ["secret", "gull", "zebra"] {
            assert!(!left.to_lowercase().contains(word), "{link:?}: {left:?}");
        }
        assert!(left.starts_with("Read "), "{link:?}: {left:?}");
    }
}

#[test]
fn odd_names_are_recognised() {
    for (name, link) in [
        ("C#", "[zebra](C%23.md)"),
        ("C#", "[[C#|zebra]]"),
        ("What?", "[zebra](What%3F.md)"),
        ("A (b)", "[zebra](A%20(b).md)"),
        ("A [b]", "[[A [b]|zebra]]"),
        ("A [b]", "[zebra](A%20%5Bb%5D.md)"),
        ("100%", "[zebra](100%25.md)"),
        ("100% sure", "[zebra](<100% sure.md>)"),
        ("R&D", "[zebra](R&D.md)"),
        ("R&D;x", "[zebra](R&D;x.md)"),
        ("Zed, the", "[[Zed, the|zebra]]"),
        ("Zed, the", "[zebra](Zed%2C%20the.md)"),
        ("It's", "<a href=\"It's.md\">zebra</a>"),
    ] {
        let left = left(&format!("Read {link}."), name, name, &[]);
        assert!(!left.contains("zebra"), "{name}, {link}: {left}");
    }
}

#[test]
fn text_that_only_looks_like_a_link_stays() {
    for text in [
        "m[i][j] = 0",
        "see [the paper][12] below",
        "Vec<Notes> here",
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
        "<p data-kind=\"draft\">t</p>",
    ] {
        let left = left(text, "Private/Notes", "Notes", &["draft"]);
        assert_eq!(left, text);
    }
}
