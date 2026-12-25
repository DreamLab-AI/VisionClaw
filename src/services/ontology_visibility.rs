//! The ontology classes one caller may not see, and the scrubbers that make each of them read
//! exactly as a class that was never in the store (ADR-060).
//!
//! The Oxigraph store keeps a formal class whose page is private (`public: false`), so every
//! ontology read surface takes the caller's [`HiddenClasses`] and passes its data through the
//! matching method here: a hidden class is dropped, and so is every edge, axiom, binding and
//! triple that names it. Hierarchy gaps are accepted; nothing is re-parented across a hidden
//! class. An empty set (filter off, or full access) passes everything through untouched.
//!
//! The text of a class that stays (its description, its page) loses the links to pages the
//! caller may not see, as the graph views do ([`HiddenLinks`]). A hidden page need not be a class,
//! so this also happens when no class is hidden.

use std::collections::{HashMap, HashSet};

use rayon::prelude::*;

use crate::services::owl_validator::ValidationReport;
use visionclaw_adapters::oxigraph_ontology_repository::node_class_iri;
use visionclaw_adapters::provenance_emitter::ProvenanceChain;
use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::ports::ontology_repository::{
    OntologyRepository, OwlAxiom, OwlClass, OwlProperty,
};
use visionclaw_domain::uri::ngm;
use visionclaw_domain::utils::visibility_filter::{node_is_visible, HiddenLinks};

/// The class IRIs hidden from one caller
/// ([`crate::handlers::graph_access::hidden_class_iris`]), and the links their text loses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HiddenClasses {
    iris: HashSet<String>,
    links: Option<HiddenLinks>,
    /// The classes of the store that are called like a hidden page and are not hidden for that.
    /// With this, an IRI made of a hidden page's name is hidden wherever it turns up.
    namesakes: Option<HashSet<String>>,
}

impl From<HashSet<String>> for HiddenClasses {
    fn from(iris: HashSet<String>) -> Self {
        Self {
            iris,
            ..Self::default()
        }
    }
}

impl HiddenClasses {
    /// Nothing hidden: the full-access view.
    pub fn none() -> Self {
        Self::default()
    }

    /// These classes, and `links` for the text of the others.
    pub fn with_links(self, links: Option<HiddenLinks>) -> Self {
        Self { links, ..self }
    }

    /// These classes and `iris`: classes that were there once and are not any more.
    pub fn with_withdrawn(mut self, iris: HashSet<String>) -> Self {
        self.iris.extend(iris);
        self
    }

    /// These classes and those of the store that pages gave it, but none in `graph` that the caller
    /// (`pubkey`) sees. During a sync and after a stop in one, the store has classes of pages that
    /// are not loaded, and nobody can say whose they are.
    pub async fn with_unknown(
        mut self,
        graph: &GraphData,
        pubkey: Option<&str>,
        ontology: &dyn OntologyRepository,
    ) -> Result<Self, String> {
        // Before the record is read: a class that comes after that is in neither.
        crate::middleware::classes_of_one_moment::judged_now(ontology).await?;
        let seen = graph.nodes.iter().filter(|n| node_is_visible(n, pubkey));
        let known = seen.map(node_class_iri).collect();
        let unknown = ontology.corpus_classes_but(known).await;
        self.iris
            .extend(unknown.map_err(|e| format!("reading the classes of the corpus: {e}"))?);
        Ok(self)
    }

    /// These classes and those the store only names, by the name of a page hidden from the caller:
    /// a page that says `is-a: "[[Private note]]"` makes an IRI of the note's name. One that a page
    /// they see could have given stays, and so does one with a class of its own in the store.
    ///
    /// Such an IRI is judged where it turns up ([`Self::contains`]); there can be far more hidden
    /// pages than the store names. Its classes are read every time, as anyone can write to it.
    pub async fn with_only_named(
        mut self,
        ontology: &dyn OntologyRepository,
    ) -> Result<Self, String> {
        let Some(links) = &self.links else {
            return Ok(self);
        };
        let classes = ontology.class_iris().await;
        let classes = classes.map_err(|e| format!("reading the classes: {e}"))?;
        let namesakes = classes.into_iter();
        let namesakes = namesakes.filter(|iri| named_as_hidden(links, iri));
        self.namesakes = Some(namesakes.collect());
        Ok(self)
    }

    /// These classes, and by name those of [`Self::with_only_named`] that the axioms of `ontology`
    /// name: for a read that has to know beforehand what it leaves out.
    pub async fn settled(&self, ontology: &dyn OntologyRepository) -> Result<Self, String> {
        if self.namesakes.is_none() {
            return Ok(self.clone());
        }
        let axioms = ontology.get_axioms().await;
        let axioms = axioms.map_err(|e| format!("reading the axioms: {e}"))?;
        Ok(self.settled_for(&axioms))
    }

    /// [`Self::settled`] for axioms that were read already.
    pub fn settled_for(&self, axioms: &[OwlAxiom]) -> Self {
        let mut settled = self.clone();
        let named = axioms.iter().flat_map(|a| [&a.subject, &a.object]);
        let named = named.filter(|iri| self.contains(iri));
        settled.iris.extend(named.cloned());
        settled
    }

    /// `text` without the links to pages hidden from the caller.
    pub fn text(&self, text: String) -> String {
        match &self.links {
            Some(links) => links.cut(&text),
            None => text,
        }
    }

    /// `value` without the links to hidden pages, or `None` where that leaves nothing.
    fn value(&self, value: &mut Option<String>) {
        if let Some(cut) = value.as_deref().and_then(|value| self.cut(value)) {
            *value = Some(cut).filter(|cut| !cut.is_empty());
        }
    }

    /// What is left of `value` if it loses a link.
    fn cut(&self, value: &str) -> Option<String> {
        self.links.as_ref()?.cut_value(value)
    }

    /// Whether nothing at all is hidden from the caller, neither a class nor a link.
    pub fn sees_all(&self) -> bool {
        self.is_empty() && self.links.is_none()
    }

    /// Whether no class is known to be hidden. One that is only named can still be
    /// ([`Self::settled`]), and links in text can still have to go ([`Self::text`]).
    pub fn is_empty(&self) -> bool {
        self.iris.is_empty()
    }

    /// Whether `iri` is hidden.
    pub fn contains(&self, iri: &str) -> bool {
        let by_name = || match (&self.links, &self.namesakes) {
            (Some(links), Some(namesakes)) => {
                named_as_hidden(links, iri) && !namesakes.contains(iri)
            }
            _ => false,
        };
        self.iris.contains(iri) || by_name()
    }

    /// The IRIs known to be hidden, as in [`Self::is_empty`].
    pub fn as_set(&self) -> &HashSet<String> {
        &self.iris
    }

    /// Whether `axiom` names a hidden class as its subject or object.
    pub fn mentions(&self, axiom: &OwlAxiom) -> bool {
        self.contains(&axiom.subject) || self.contains(&axiom.object)
    }

    /// `iris` without the hidden ones. A relation can also be stored as it was written, as a link.
    fn keep_visible(&self, iris: &mut Vec<String>) {
        iris.retain(|iri| !self.contains(iri) && self.cut(iri).is_none());
    }

    /// A single-class read: `None` for a hidden class, as for one never stored.
    pub fn class(&self, class: Option<OwlClass>) -> Option<OwlClass> {
        class
            .filter(|c| !self.contains(&c.iri))
            .map(|c| self.scrub_class(c))
    }

    /// A class list without the hidden classes, each survivor scrubbed of hidden IRIs.
    pub fn classes(&self, classes: Vec<OwlClass>) -> Vec<OwlClass> {
        if self.sees_all() {
            return classes;
        }
        // The text of a whole corpus: seconds on one thread.
        classes
            .into_par_iter()
            .filter(|c| !self.contains(&c.iri))
            .map(|c| self.scrub_class(c))
            .collect()
    }

    /// [`Self::classes`] for a read that passes on the page text of a few classes only: that text
    /// is as it was stored, and goes through [`Self::text`] before anyone gets it.
    pub fn classes_with_page_text(&self, classes: Vec<OwlClass>) -> Vec<OwlClass> {
        if self.sees_all() {
            return classes;
        }
        classes
            .into_iter()
            .filter(|c| !self.contains(&c.iri))
            .map(|mut c| {
                let text = c.markdown_content.take();
                let mut c = self.scrub_class(c);
                c.markdown_content = text;
                c
            })
            .collect()
    }

    /// `class` with every edge to a hidden class removed: parents, the ADR-014 relationship
    /// lists, the other relationships (a key left empty goes too) and IRI-valued properties; and
    /// all its text without the links to hidden pages.
    fn scrub_class(&self, mut class: OwlClass) -> OwlClass {
        // No `..`: a new field of a class has to be put on one side or the other.
        let OwlClass {
            parent_classes,
            has_part,
            is_part_of,
            requires,
            depends_on,
            enables,
            relates_to,
            bridges_to,
            bridges_from,
            other_relationships,
            properties,
            belongs_to_domain,
            bridges_to_domain,
            description,
            markdown_content,
            term_id,
            preferred_term,
            label,
            source_domain,
            version,
            class_type,
            status,
            maturity,
            content_status,
            owl_physicality,
            owl_role,
            additional_metadata,
            // No text of the page.
            iri: _,
            quality_score: _,
            authority_score: _,
            public_access: _,
            source_file: _,
            file_sha1: _,
            last_synced: _,
        } = &mut class;
        for iris in [
            parent_classes,
            has_part,
            is_part_of,
            requires,
            depends_on,
            enables,
            relates_to,
            bridges_to,
            bridges_from,
        ] {
            self.keep_visible(iris);
        }
        other_relationships.retain(|_, targets| {
            self.keep_visible(targets);
            !targets.is_empty()
        });
        properties.retain(|_, value| {
            let cut = self.cut(value);
            let gone = self.contains(value) || cut.as_deref() == Some("");
            if let Some(cut) = cut {
                *value = cut;
            }
            !gone
        });
        for domain in [&mut *belongs_to_domain, &mut *bridges_to_domain] {
            if domain.as_deref().is_some_and(|d| self.contains(d)) {
                *domain = None;
            }
        }
        for text in [description, markdown_content].into_iter().flatten() {
            *text = self.text(std::mem::take(text));
        }
        for value in [
            term_id,
            preferred_term,
            label,
            source_domain,
            version,
            class_type,
            status,
            maturity,
            content_status,
            owl_physicality,
            owl_role,
            belongs_to_domain,
            bridges_to_domain,
            additional_metadata,
        ] {
            self.value(value);
        }
        class
    }

    /// A property with hidden classes removed from its domain and range.
    pub fn property(&self, mut property: OwlProperty) -> OwlProperty {
        self.keep_visible(&mut property.domain);
        self.keep_visible(&mut property.range);
        self.value(&mut property.label);
        property
    }

    /// [`Self::property`] over a list.
    pub fn properties(&self, properties: Vec<OwlProperty>) -> Vec<OwlProperty> {
        if self.sees_all() {
            return properties;
        }
        properties.into_iter().map(|p| self.property(p)).collect()
    }

    /// Axioms without those that name a hidden class.
    pub fn axioms(&self, mut axioms: Vec<OwlAxiom>) -> Vec<OwlAxiom> {
        axioms.retain(|a| !self.mentions(a));
        for axiom in &mut axioms {
            axiom.annotations.retain(|_, note| {
                let cut = self.cut(note);
                let gone = cut.as_deref() == Some("");
                if let Some(cut) = cut {
                    *note = cut;
                }
                !gone
            });
        }
        axioms
    }

    /// `(sub, sup)` pairs (the Whelk closure) without those that name a hidden class.
    pub fn pairs(&self, mut pairs: Vec<(String, String)>) -> Vec<(String, String)> {
        pairs.retain(|(sub, sup)| !self.contains(sub) && !self.contains(sup));
        pairs
    }

    /// The ontology graph without hidden class nodes or the record nodes of axioms naming one
    /// (`axiom_record_iri` maps an axiom to the IRI its record node is stored under), and
    /// without any edge touching a removed node. Node ids are renumbered densely in order so
    /// no gap marks where a node was.
    pub fn graph(
        &self,
        graph: &GraphData,
        axioms: &[OwlAxiom],
        axiom_record_iri: impl Fn(&OwlAxiom) -> String,
    ) -> GraphData {
        if self.sees_all() {
            return graph.clone();
        }
        let named = axioms.iter().filter(|a| self.mentions(a));
        let records: HashSet<String> = named.map(axiom_record_iri).collect();
        let is_removed = |iri: &str| self.contains(iri) || records.contains(iri);
        let is_node_removed = |n: &visionclaw_domain::models::node::Node| {
            is_removed(&n.metadata_id) || n.owl_class_iri.as_deref().is_some_and(is_removed)
        };
        let mut renumbered: HashMap<u32, u32> = HashMap::new();
        let mut nodes = Vec::with_capacity(graph.nodes.len());
        for node in graph.nodes.iter().filter(|n| !is_node_removed(n)) {
            let mut node = node.clone();
            let id = u32::try_from(nodes.len() + 1).expect("node count fits the wire id");
            renumbered.insert(node.id, id);
            node.id = id;
            if let Some(links) = &self.links {
                links.scrub_node(&mut node);
            }
            nodes.push(node);
        }
        let edges = graph
            .edges
            .iter()
            .filter_map(|e| {
                let (source, target) = (*renumbered.get(&e.source)?, *renumbered.get(&e.target)?);
                let mut e = e.clone();
                e.source = source;
                e.target = target;
                Some(e)
            })
            .collect();
        let mut metadata = graph.metadata.clone();
        metadata.retain(|key, _| !is_removed(key));
        if let Some(links) = &self.links {
            metadata.values_mut().for_each(|row| links.scrub_row(row));
        }
        let mut id_to_metadata = graph.id_to_metadata.clone();
        id_to_metadata.retain(|_, key| !is_removed(key));
        GraphData {
            nodes,
            edges,
            metadata,
            id_to_metadata,
            numbering: graph.numbering,
        }
    }

    /// SPARQL 1.1 JSON results without any row in which a binding's value is a hidden IRI.
    pub fn sparql_json(&self, mut results: serde_json::Value) -> serde_json::Value {
        if self.sees_all() {
            return results;
        }
        if let Some(rows) = results
            .pointer_mut("/results/bindings")
            .and_then(serde_json::Value::as_array_mut)
        {
            rows.retain(|row| {
                !row.as_object().is_some_and(|bindings| {
                    bindings.values().any(|b| {
                        b.get("value")
                            .and_then(serde_json::Value::as_str)
                            .is_some_and(|v| self.contains(v))
                    })
                })
            });
        }
        results
    }

    /// `/ontology/query` rows without any row in which a value is a hidden IRI.
    pub fn query_rows(
        &self,
        mut rows: Vec<HashMap<String, String>>,
    ) -> Vec<HashMap<String, String>> {
        rows.retain(|row| !row.values().any(|v| self.contains(v)));
        rows
    }

    /// A `{ triples: [{s, p, o}] }` graph read without any triple naming a hidden IRI, and
    /// without every triple of a `vc:Axiom` record node that names one. Text values lose the
    /// links to hidden pages.
    pub fn triples_json(&self, mut graph: serde_json::Value) -> serde_json::Value {
        const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
        const VC_AXIOM: &str = "https://narrativegoldmine.com/ns/v1#Axiom";
        if self.sees_all() {
            return graph;
        }
        let Some(triples) = graph
            .get_mut("triples")
            .and_then(serde_json::Value::as_array_mut)
        else {
            return graph;
        };
        let term = |t: &serde_json::Value, k: &str| -> String {
            t.get(k)
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        let records: HashSet<String> = triples
            .iter()
            .filter(|t| term(t, "p") == RDF_TYPE && term(t, "o") == VC_AXIOM)
            .map(|t| term(t, "s"))
            .collect();
        let removed: HashSet<String> = triples
            .iter()
            .filter(|t| records.contains(&term(t, "s")) && self.contains(&term(t, "o")))
            .map(|t| term(t, "s"))
            .collect();
        triples.retain(|t| {
            ["s", "p", "o"].iter().all(|k| {
                let iri = term(t, k);
                !self.contains(&iri) && !removed.contains(&iri)
            })
        });
        for triple in triples {
            if let Some(serde_json::Value::String(value)) = triple.get_mut("o") {
                *value = self.text(std::mem::take(value));
            }
        }
        graph
    }

    /// A validation report without the violations and inferred triples that name a hidden
    /// class. Its totals over the whole ontology stay in it: what goes to a caller is
    /// [`Self::told_report`].
    pub fn validation_report(&self, mut report: ValidationReport) -> ValidationReport {
        if self.sees_all() {
            return report;
        }
        let names = |v: &Option<String>| v.as_deref().is_some_and(|i| self.contains(i));
        report
            .violations
            .retain(|v| !names(&v.subject) && !names(&v.predicate) && !names(&v.object));
        report.inferred_triples.retain(|t| {
            !self.contains(&t.subject) && !self.contains(&t.predicate) && !self.contains(&t.object)
        });
        report
    }

    /// [`Self::validation_report`] as a reply. The totals count hidden classes too, and cannot be
    /// taken over the rest without validating again, so they are `null` for somebody who does not
    /// see everything (`sees_all`).
    pub fn told_report(&self, report: ValidationReport, sees_all: bool) -> serde_json::Value {
        let mut told = serde_json::json!(self.validation_report(report));
        if !(sees_all && self.is_empty()) {
            for total in ["total_triples", "statistics", "constraint_summary"] {
                told[total] = serde_json::Value::Null;
            }
        }
        told
    }

    /// A provenance chain as for an entity never stored when its root is hidden (no nodes),
    /// otherwise without the nodes for or about a hidden class and without derivation links to
    /// one.
    pub fn provenance_chain(&self, mut chain: ProvenanceChain) -> ProvenanceChain {
        if self.sees_all() {
            return chain;
        }
        if self.contains(&chain.root) {
            chain.nodes.clear();
            return chain;
        }
        chain.nodes.retain(|n| {
            !self.contains(&n.entity) && !n.subject.as_deref().is_some_and(|s| self.contains(s))
        });
        for node in &mut chain.nodes {
            self.keep_visible(&mut node.derived_from);
        }
        chain
    }
}

/// Whether `iri` is the IRI of a corpus class that is called like a page hidden by `links`.
fn named_as_hidden(links: &HiddenLinks, iri: &str) -> bool {
    ngm::parse_class_iri(iri).is_some_and(|slug| links.hides_slug(slug))
}

/// Helpers the route tests share: read a response and normalise it for comparison.
#[cfg(test)]
pub(crate) mod testing {
    use actix_web::HttpResponse;
    use serde_json::Value;

    /// The status and JSON body of `response`, with every `timestamp` removed (the response
    /// envelope stamps the time of the reply) and every string mention of each `(iri, label)`
    /// replaced by `label`, so a probe that echoes its IRI compares equal to another probe.
    pub(crate) async fn reply(
        response: Result<HttpResponse, actix_web::Error>,
        echoes: &[(&str, &str)],
    ) -> (u16, Value) {
        let response = response.expect("handler returns a response");
        let status = response.status().as_u16();
        let bytes = actix_web::body::to_bytes(response.into_body())
            .await
            .expect("body reads");
        let mut body: Value = serde_json::from_slice(&bytes).expect("JSON body");
        normalise(&mut body, echoes);
        (status, body)
    }

    /// [`reply`]'s normalisation on an already-parsed value.
    pub(crate) fn normalise(value: &mut Value, echoes: &[(&str, &str)]) {
        match value {
            Value::Object(map) => {
                map.remove("timestamp");
                for v in map.values_mut() {
                    normalise(v, echoes);
                }
            }
            Value::Array(items) => items.iter_mut().for_each(|v| normalise(v, echoes)),
            Value::String(s) => {
                for (iri, label) in echoes {
                    if s.contains(iri) {
                        *s = s.replace(iri, label);
                    }
                }
            }
            _ => {}
        }
    }

    /// Whether `iri` appears anywhere in `value`.
    pub(crate) fn mentions(value: &Value, iri: &str) -> bool {
        value.to_string().contains(iri)
    }

    /// `value` with every array sorted by its serialised elements, so two answers that list
    /// the same things in a different (store- or hash-dependent) order compare equal.
    pub(crate) fn sorted(mut value: Value) -> Value {
        fn sort(v: &mut Value) {
            match v {
                Value::Object(map) => map.values_mut().for_each(sort),
                Value::Array(items) => {
                    items.iter_mut().for_each(sort);
                    items.sort_by_key(|a| a.to_string());
                }
                _ => {}
            }
        }
        sort(&mut value);
        value
    }
}

#[cfg(test)]
mod every_field {
    use super::*;
    use serde_json::{json, Value};

    /// Each text of a class is checked, also those that no page fills today.
    #[test]
    fn of_a_class_is_checked_like_text() {
        let mut graph = GraphData::default();
        for (id, name) in [(1, "Qzplan"), (2, "Open")] {
            let mut node =
                visionclaw_domain::models::node::Node::new_with_id(name.into(), Some(id));
            if name == "Open" {
                node.metadata.insert("public".into(), "true".into());
            }
            graph.nodes.push(node);
        }
        let hidden = HiddenClasses::none().with_links(HiddenLinks::for_caller(&graph, None, true));

        // Not texts of the page; `scrub_class` names the same ones.
        let other = [
            "quality_score",
            "authority_score",
            "public_access",
            "source_file",
            "file_sha1",
            "last_synced",
        ];
        for value in ["[x](Qzplan.md)", "[[Qzplan]] and more", "[Draft] Open"] {
            let mut class = serde_json::to_value(OwlClass::default()).unwrap();
            let mut filled = 0;
            for (key, field) in class.as_object_mut().unwrap() {
                if field.is_null() && !other.contains(&key.as_str()) {
                    *field = json!(value);
                    filled += 1;
                }
            }
            class["properties"] = json!({ "note": value });
            assert!(filled > 10, "{filled}");
            let class: OwlClass = serde_json::from_value(class).unwrap();
            let before = serde_json::to_value(&class).unwrap();
            let shown = serde_json::to_value(hidden.class(Some(class)).unwrap()).unwrap();
            if value.starts_with("[Draft]") {
                assert_eq!(shown, before);
                continue;
            }
            for (key, field) in shown.as_object().unwrap() {
                assert!(!testing::mentions(field, "Qzplan"), "{key}: {field}");
            }
            assert_ne!(shown["label"], Value::from(value));
        }
    }
}

#[cfg(test)]
mod cost {
    use super::*;

    /// What every read of the class list costs. Run with `--ignored --nocapture`.
    #[test]
    #[ignore = "a measurement"]
    fn cutting_the_text_of_all_classes() {
        let mut graph = GraphData::default();
        for i in 0..9_000u32 {
            let name = format!("Page {i}");
            let mut node = visionclaw_domain::models::node::Node::new_with_id(name, Some(i));
            if i > 0 {
                node.metadata.insert("public".into(), "true".into());
            }
            graph.nodes.push(node);
        }
        let line =
            "Some words about [[Page 7]] and [[Page 8|it]], as [others](https://example.org) say. ";
        let classes: Vec<OwlClass> = (0..9_000)
            .map(|i| OwlClass {
                iri: format!("mv:{i}"),
                markdown_content: Some(line.repeat(5_000 / line.len())),
                ..OwlClass::default()
            })
            .collect();
        let start = std::time::Instant::now();
        let hidden = HiddenClasses::none().with_links(HiddenLinks::for_caller(&graph, None, true));
        println!("the names: {:?}", start.elapsed());
        for _ in 0..3 {
            let copy = classes.clone();
            let start = std::time::Instant::now();
            hidden.classes(copy);
            println!("9,000 classes of 5 kB: {:?}", start.elapsed());
            let copy = classes.clone();
            let start = std::time::Instant::now();
            hidden.classes_with_page_text(copy);
            println!("the same but for the page text: {:?}", start.elapsed());
        }
    }
}
