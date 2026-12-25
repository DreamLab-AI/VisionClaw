//! The first DOT files have a title as it is, later ones have it quoted, and a backslash is not the
//! same in both. One file: the record of private names is one for the process, and it has to be
//! complete here, as without it every link to a page nobody sees goes anyway.

use std::sync::Arc;

use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::graph_export::ExportFormat;
use visionclaw_domain::models::node::Node;
use visionclaw_domain::utils::withheld_names::{set_withheld_names, WithheldNames};
use visionclaw_server::services::share_contents::{as_of_today, Pages};

fn page(id: u32, name: &str, title: &str, public: bool) -> Node {
    let mut node = Node::new_with_id(name.into(), Some(id));
    node.id = id;
    node.label = title.into();
    let file = format!("{name}.md");
    node.metadata.insert("source_file".into(), file);
    node.metadata.insert("public".into(), public.to_string());
    node
}

/// A file with one node of this title, as it is shown today: the page has another title by now, so
/// it does not tell which reading is right.
fn shown(written: &str) -> (String, String) {
    let today = GraphData {
        nodes: vec![
            page(0, "Ns/One", "Renamed", true),
            page(1, "Gull", "Nest Gull", false),
            page(2, "Two", "M\u{f6}we \"Nest\"", false),
        ],
        ..GraphData::new()
    };
    let pages = Pages::from([("0".to_string(), ("Ns/One".to_string(), true, None))]);
    let file = format!("graph G {{\n  0 [label=\"{written}\"];\n}}\n");
    let bytes = file.clone().into_bytes();
    let format = ExportFormat::Dot;
    let seen = as_of_today(bytes, Some(&pages), false, &format, &today, None, true).unwrap();
    assert_eq!(seen.left_out, 0);
    (String::from_utf8(seen.bytes).unwrap(), file)
}

#[test]
fn a_title_that_names_a_hidden_page_in_either_reading_is_not_shown() {
    let none = Arc::new(WithheldNames::complete([]));
    set_withheld_names(none.clone(), none);
    let mut named = Vec::new();
    for title in [
        r"After [[Folder\Nest Gull]]",
        r"After [[Folder\nest gull]]",
        r"After [[Folder\\Nest Gull]]",
        r"After [x](Folder\Nest%20Gull.md)",
        r"[[Nest Gull]] and [[Folder\Nest Gull]]",
        r#"The \"[[Nest Gull]]\" one"#,
        // Only without the quoting is it the name of a page.
        "After [[M\u{f6}we \\\"Nest\\\"]]",
    ] {
        let (text, _) = shown(title);
        if text != "graph G {\n  0 [label=\"One\"];\n}\n" {
            named.push((title, text));
        }
    }
    assert!(named.is_empty(), "{named:#?}");
    // One reading: the link goes and the rest stays, or nothing goes.
    let (text, _) = shown("After [[Nest Gull]]");
    assert_eq!(text, "graph G {\n  0 [label=\"After \"];\n}\n");
    for title in [
        r"C:\Folder\[[Nobody]]",
        r"[[Folder\Nobody]]",
        r#"The \"so called\" [[One]]"#,
    ] {
        let (text, file) = shown(title);
        assert_eq!(text, file);
    }
}
