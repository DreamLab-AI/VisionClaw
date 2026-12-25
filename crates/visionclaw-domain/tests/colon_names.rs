//! A page name with a colon and no blank after it is not an address of another host.

use std::collections::HashMap;
use std::sync::Arc;
use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::node::Node;
use visionclaw_domain::utils::visibility_filter::subgraph_without;
use visionclaw_domain::utils::withheld_names::WithheldNames;

fn page(id: u32, name: &str) -> Node {
    let mut node = Node::new_with_id(name.to_string(), Some(id));
    node.label = name.to_string();
    node.metadata = HashMap::from([("type".to_string(), "page".to_string())]);
    node
}

#[test]
fn a_link_to_a_hidden_page_with_a_colon_in_its_name_goes() {
    for (name, link) in [
        ("Re:Plan", "[[Re:Plan#Why|zebra]]"),
        ("Re:Plan", "[zebra](Re:Plan.md#why)"),
        ("mv:Robot", "[[mv:Robot^b|zebra]]"),
        ("Meeting: Q3", "[zebra](Meeting:%20Q3.md)"),
        ("AI:Safety Case", "[zebra](AI:Safety%20Case.md)"),
        ("Ns/Re:Plan", "[[Re:Plan]]"),
        ("R&D", "obsidian://open?vault=v&file=R%26D"),
        ("A=B", "[zebra](obsidian://open?vault=v&file=A%3DB)"),
        ("Plan", "<b data-wikilink=\"Plan\">"),
    ] {
        let mut stays = page(1, "Stays");
        let text = format!("A {link} B");
        stays.metadata.insert("definition".into(), text);
        let mut graph = GraphData::new();
        graph.nodes = vec![stays, page(2, name)];
        let out = subgraph_without(
            &Arc::new(graph),
            |n| n.id == 1,
            Arc::new(WithheldNames::complete([])),
        );
        let left = &out.nodes[0].metadata["definition"];
        assert_eq!(left, "A  B", "{name:?} {link:?}");
    }
}

#[test]
fn an_address_of_another_host_stays() {
    let text = "[a](mailto:plan@example.org) [b](https://example.org/Plan) [c](doi:10.1/Plan) file:///v/Plan.md.";
    let mut stays = page(1, "Stays");
    stays.metadata.insert("definition".into(), text.into());
    let mut graph = GraphData::new();
    graph.nodes = vec![stays, page(2, "Plan")];
    let names = Arc::new(WithheldNames::complete([]));
    let out = subgraph_without(&Arc::new(graph), |n| n.id == 1, names);
    let left = &out.nodes[0].metadata["definition"];
    // The file in the vault goes, with the full stop after it.
    assert_eq!(left, text.trim_end_matches("file:///v/Plan.md."));
}
