// src/services/page_parser.rs
//! The single page-parsing seam for corpus ingest (ADR-2114).
//!
//! Ingest turns a page's markdown into structured ontology content through
//! exactly one function, [`parse_page`], which delegates to
//! [`vault_core::page::parse_page`] — the parser `vault build` uses, so the
//! graph and the published ontology read the corpus through one
//! implementation (ADR-2113). The corpus is frontmatter-only (ADR-2112): a
//! page's ontology identity is its `type`, `resource`, `title` and `slug`
//! properties, its links are the curated `links` list (else the body's
//! wikilinks), and its relations are the list-of-wikilink keys that
//! `ontology/vocabulary.yaml` declares. Neither `key:: value` lines nor
//! `json-ld` fences carry meaning.

use std::collections::HashMap;

use vault_core::vocabulary::Vocabulary;
use visionclaw_domain::models::canonical_entity::{CanonicalEntity, EntityKind, OutboundLink};
use visionclaw_domain::ports::ontology_repository::{AxiomType, OwlAxiom, OwlClass};
use visionclaw_domain::utils::visibility_filter::{name_key, page_key};
use visionclaw_domain::vault::PageMeta;

pub use vault_core::page::Page;

/// The class namespace resources are minted in (vocabulary.yaml `namespace`).
/// A migrated page always declares its `resource`; this is only the fallback
/// `namespace + slug` for a page that does not.
pub const CLASS_NAMESPACE: &str = "urn:ngm:class:";

/// The individual namespace (vocabulary.yaml `individual_namespace`), the
/// fallback for an `Individual` page with no declared `resource`.
pub const INDIVIDUAL_NAMESPACE: &str = "urn:ngm:individual:";

/// The vault root whose pages may declare ontology (PRD-sovereign-corpus Q16:
/// "Governed ontology bundle = `type: Class|Property|Individual` in
/// `knowledge/` only").
pub const ONTOLOGY_VAULT_PREFIX: &str = "knowledge/";

/// The OKF `type` values that make a page part of the ontology bundle.
pub const ONTOLOGY_PAGE_TYPES: [&str; 3] = ["Class", "Property", "Individual"];

/// A page that declares ontology content: the canonical entity the graph node
/// is built from, the parsed page its relations are read from, and the
/// declared OKF type.
#[derive(Debug, Clone)]
pub struct ParsedPage {
    /// The page's graph identity, IRIs, publication flag and outbound links.
    pub entity: CanonicalEntity,
    /// The page as `vault_core` parsed it — frontmatter plus body.
    pub page: Page,
    /// The declared ontology type: one of [`ONTOLOGY_PAGE_TYPES`].
    pub ontology_type: String,
}

/// Parse one corpus page.
///
/// * `Ok(Some(parsed))` — the page declares ontology content: it lives under
///   `knowledge/` and its frontmatter `type` is one of
///   [`ONTOLOGY_PAGE_TYPES`].
/// * `Ok(None)` — any other page. The caller ingests it on the plain
///   markdown/wikilink path that populates the working graph.
/// * `Err(_)` — the page opens a frontmatter block that is not valid YAML.
///   The caller skips it and logs: a page whose metadata cannot be read has no
///   readable publication flag either, so skipping is the fail-closed answer.
///
/// `source_path` is the source-relative page path (`knowledge/Ns/Foo.md`) and
/// `base_paths` the configured vault roots (`GITHUB_BASE_PATH` /
/// `VAULT_BASE_PATHS`, e.g. `knowledge,working`); the page id is the path
/// relative to the base that prefixes it, without `.md`
/// ([`visionclaw_domain::vault::page_name_from_repo_path`]). A path under no
/// configured base, or under vault furniture (`templates/`, `bases/`,
/// `assets/`, `journals/`, a dot-folder), is not a page and is an `Err`: the
/// corpus listing is filtered on the same rule before anything is fetched, so
/// reaching here with one is a caller defect, and fail-closed is the answer.
pub fn parse_page(
    content: &str,
    source_path: &str,
    base_paths: &[String],
) -> Result<Option<ParsedPage>, String> {
    let path = source_path.trim_start_matches("./").trim_start_matches('/');
    if visionclaw_domain::vault::page_name_from_repo_path(path, base_paths).is_none() {
        return Err(format!(
            "{path} is not a page under the configured base paths {base_paths:?}"
        ));
    }
    let vault_root =
        visionclaw_domain::vault::vault_base_of(path, base_paths).map_or("", |(base, _)| base);
    let page =
        vault_core::page::parse_page(vault_root, path, content).map_err(|e| e.to_string())?;
    let Some(ontology_type) = declared_ontology_type(path, &page) else {
        return Ok(None);
    };
    let entity = canonical_entity(&page, &ontology_type, path);
    Ok(Some(ParsedPage {
        entity,
        page,
        ontology_type,
    }))
}

/// The ontology type a page DECLARES, or `None` if it declares none.
///
/// Two conditions, both necessary (PRD-sovereign-corpus Q16):
///   1. the page lives under `knowledge/` — `working/` is OKF-conformant with
///      its own types (Q9) and never contributes classes or axioms;
///   2. its frontmatter `type` is one of [`ONTOLOGY_PAGE_TYPES`].
///
/// Deriving this from the path ALONE would re-admit the non-class files Q16
/// moves out of `knowledge/`; deriving it from the `type` alone would admit a
/// `working/` page that happened to say `type: Class`. Both halves, or the
/// page is graph-only.
pub fn declared_ontology_type(source_path: &str, page: &Page) -> Option<String> {
    let path = source_path.trim_start_matches("./").trim_start_matches('/');
    if !path.starts_with(ONTOLOGY_VAULT_PREFIX) {
        return None;
    }
    let page_type = page.frontmatter.text("type")?;
    let page_type = page_type.trim();
    ONTOLOGY_PAGE_TYPES
        .contains(&page_type)
        .then(|| page_type.to_string())
}

fn canonical_entity(page: &Page, ontology_type: &str, source_path: &str) -> CanonicalEntity {
    let (kind, namespace) = if ontology_type == "Individual" {
        (EntityKind::OntologyIndividual, INDIVIDUAL_NAMESPACE)
    } else {
        (EntityKind::OntologyClass, CLASS_NAMESPACE)
    };
    let outbound_links = page
        .outbound_links()
        .into_iter()
        .map(|link| OutboundLink {
            target_iri: format!(
                "{CLASS_NAMESPACE}{}",
                vault_core::slug::slugify(&link.target)
            ),
            target_label: link.alias.clone().unwrap_or_else(|| link.target.clone()),
            target_slug: link.target,
        })
        .collect();
    CanonicalEntity {
        slug: page.slug(),
        page_iri: page.frontmatter.text("page_resource").unwrap_or_default(),
        class_iri: Some(page.resource(namespace)),
        title: page.title(),
        // Only a `knowledge/` page reaches here (`declared_ontology_type`), and a
        // knowledge page is public by `public: true` at every vocabulary version
        // (a `visibility` that is not `public` vetoes; `Page::is_public` holds
        // back a page in a `misc`/`_misc` folder by its path).
        public: page.is_public(vault_core::visibility::Rules::PublicFlag),
        kind,
        outbound_links,
        source_path: source_path.to_string(),
    }
}

/// The OWL classes and asserted `SubClassOf` axioms a set of ontology pages
/// declares, for the Oxigraph quad-store (`load_ontology`, ADR-2064).
#[derive(Debug, Clone, Default)]
pub struct OntologyProjection {
    /// One class per page, keyed by the page's `resource`.
    pub classes: Vec<OwlClass>,
    /// `class SubClassOf parent` for every target of the taxonomy relation.
    pub axioms: Vec<OwlAxiom>,
}

/// The page a link target names: `Page` in `Page#Heading`, `Page^block` and `Page.md`. A target
/// without a page (`#Heading`) stays as it is.
fn page_of(target: &str) -> &str {
    let page = target.split(['#', '^']).next().unwrap_or(target).trim();
    let page = page.strip_suffix(".md").unwrap_or(page);
    if page.is_empty() {
        target
    } else {
        page
    }
}

/// The names of the private pages: file name with and without its folders, title and aliases, in
/// one spelling, each with the name to make an IRI of.
#[derive(Debug, Clone, Default)]
pub struct PrivateNames(HashMap<String, String>);

impl PrivateNames {
    /// The page at `path`. `meta` is `None` for one that cannot be read.
    pub fn add(&mut self, path: &str, meta: Option<&PageMeta>) {
        let written = meta.map(|meta| meta.title.iter().chain(&meta.aliases));
        let names = written.into_iter().flatten().map(|name| name_key(name));
        self.0.extend(names.map(|name| (name.clone(), name)));
        let key = page_key(path);
        let ends = std::iter::successors(Some(key.as_str()), |end| Some(end.split_once('/')?.1));
        let file = last_part(&key);
        self.0
            .extend(ends.map(|end| (end.to_string(), file.to_string())));
    }

    /// The slug for `target`, which may be encoded, if it names a private page or may do so.
    ///
    /// Behind folders that are not the page's, the name can as well be the end of another one, as
    /// `IP` is of `TCP/IP`. That gets the private name and then, after `--`, what stood before it:
    /// no other slug has `--`, and `HiddenLinks::hides_slug` judges it as it does the name.
    fn slug_for(&self, target: &str) -> Option<String> {
        let slugify = vault_core::slug::slugify;
        let key = name_key(target);
        if let Some(name) = self.0.get(&key) {
            return Some(slugify(name));
        }
        let (before, last) = key.rsplit_once('/')?;
        let name = slugify(self.0.get(last)?);
        // A name without a slug says nothing, and what stood before it would.
        let alone = name.is_empty();
        Some(if alone {
            name
        } else {
            format!("{name}--{}", slugify(before))
        })
    }
}

fn last_part(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Project ontology pages to OWL classes and axioms through the vocabulary.
///
/// A relation target resolves to the `resource` of the page it names — by
/// page id, title or slug, case-insensitively, with or without a heading, a
/// block or `.md` — and otherwise to
/// `namespace + slug(target)`, the long-tail concept IRI `vault build` mints
/// too. If the target may be a private page, the slug begins with its name, so that the reads know
/// whose it is ([`PrivateNames`]). The taxonomy relation (the key whose property is `rdfs:subClassOf`)
/// fills `parent_classes` and yields the `SubClassOf` axioms; the others fill
/// the class's relationship lists.
pub fn project_ontology(
    pages: &[ParsedPage],
    vocab: &Vocabulary,
    private: &PrivateNames,
) -> OntologyProjection {
    let mut by_key: HashMap<String, String> = HashMap::new();
    let mut by_name: HashMap<String, String> = HashMap::new();
    for parsed in pages {
        let Some(iri) = parsed.entity.class_iri.clone() else {
            continue;
        };
        for name in [
            parsed.page.id.clone(),
            parsed.entity.title.clone(),
            parsed.entity.slug.clone(),
        ] {
            by_key.entry(page_key(&name)).or_insert_with(|| iri.clone());
            by_name
                .entry(name.to_lowercase())
                .or_insert_with(|| iri.clone());
        }
    }
    let resolve = |target: &str| {
        let known = |name: &str| by_name.get(&name.to_lowercase()).cloned();
        let page = page_of(target);
        known(target)
            .or_else(|| known(page))
            .or_else(|| by_key.get(&name_key(page)).cloned())
            .unwrap_or_else(|| {
                let private = private.slug_for(page);
                let slug = private.unwrap_or_else(|| vault_core::slug::slugify(page));
                format!("{CLASS_NAMESPACE}{slug}")
            })
    };
    let taxonomy = vocab.taxonomy_key();

    let mut out = OntologyProjection::default();
    for parsed in pages {
        let Some(iri) = parsed.entity.class_iri.clone() else {
            continue;
        };
        let fm = &parsed.page.frontmatter;
        let mut class = OwlClass {
            iri: iri.clone(),
            term_id: fm.text("legacy-term-id"),
            preferred_term: Some(parsed.entity.title.clone()),
            label: Some(parsed.entity.title.clone()),
            source_domain: fm.text("domain"),
            class_type: Some(parsed.ontology_type.clone()),
            status: fm.text("status"),
            maturity: fm.text("maturity"),
            quality_score: fm.number("quality").map(|q| q as f32),
            public_access: Some(parsed.entity.public),
            source_file: Some(parsed.entity.source_path.clone()),
            markdown_content: Some(parsed.page.body.clone()),
            ..OwlClass::default()
        };
        let definition = parsed.page.leading_paragraph();
        if !definition.is_empty() {
            class.description = Some(definition);
        }
        for (key, targets) in parsed
            .page
            .relations(vocab.relations.keys().map(String::as_str))
        {
            let iris: Vec<String> = targets.iter().map(|t| resolve(&t.target)).collect();
            if Some(key.as_str()) == taxonomy {
                for parent in &iris {
                    out.axioms.push(OwlAxiom {
                        id: None,
                        axiom_type: AxiomType::SubClassOf,
                        subject: iri.clone(),
                        object: parent.clone(),
                        annotations: HashMap::new(),
                    });
                }
                class.parent_classes = iris;
                continue;
            }
            match key.as_str() {
                "has-part" => class.has_part = iris,
                "part-of" => class.is_part_of = iris,
                "requires" => class.requires = iris,
                "depends-on" => class.depends_on = iris,
                "enables" => class.enables = iris,
                "related-to" => class.relates_to = iris,
                "bridges-to" => class.bridges_to = iris,
                _ => {
                    class.other_relationships.insert(key, iris);
                }
            }
        }
        out.classes.push(class);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The flat-vault base paths every fixture path is resolved against.
    fn bases() -> Vec<String> {
        vec!["knowledge".to_string(), "working".to_string()]
    }

    const CLASS_PAGE: &str = "---
type: Class
title: Alpha Beta
resource: urn:ngm:class:alpha-beta
page_resource: urn:visionflow:page:abc
slug: alpha-beta
public: true
status: stable
links:
- '[[gamma|Gamma]]'
is-a:
- '[[Delta]]'
---

A fixture class. See [[Body Only]].
";

    #[test]
    fn a_knowledge_class_page_yields_an_entity() {
        let parsed = parse_page(CLASS_PAGE, "knowledge/Ns/Alpha Beta.md", &bases())
            .expect("valid frontmatter parses")
            .expect("a knowledge Class is ontology content");
        assert_eq!(parsed.ontology_type, "Class");
        assert_eq!(parsed.page.id, "Ns/Alpha Beta");
        let e = &parsed.entity;
        assert_eq!(e.slug, "alpha-beta");
        assert_eq!(e.title, "Alpha Beta");
        assert_eq!(e.class_iri.as_deref(), Some("urn:ngm:class:alpha-beta"));
        assert_eq!(e.page_iri, "urn:visionflow:page:abc");
        assert_eq!(e.kind, EntityKind::OntologyClass);
        assert!(e.public);
        // The curated `links` list wins over the body scan.
        let targets: Vec<&str> = e
            .outbound_links
            .iter()
            .map(|l| l.target_slug.as_str())
            .collect();
        assert_eq!(targets, vec!["gamma"]);
        assert_eq!(e.outbound_links[0].target_label, "Gamma");
    }

    #[test]
    fn a_relation_to_a_part_of_a_page_names_the_page() {
        let page = |name: &str, parents: &str| {
            let text = format!("---\ntype: Class\ntitle: {name}\nis-a: [{parents}]\n---\n");
            parse_page(&text, &format!("knowledge/{name}.md"), &bases())
                .unwrap()
                .unwrap()
        };
        let links = [
            "Written#Part",
            "Written^block",
            "Written.md",
            "Nobody#Part",
            "Nobody^block",
            "Nobody.md",
            "Nobody.md#Part",
            "Nobody Else",
            "#Part",
        ];
        let links = links.map(|link| format!("'[[{link}]]'")).join(", ");
        let out = project_ontology(
            &[page("Written", ""), page("Child", &links)],
            &test_vocabulary(),
            &PrivateNames::default(),
        );
        let slugs: Vec<&str> = out.classes[1]
            .parent_classes
            .iter()
            .map(|iri| iri.strip_prefix(CLASS_NAMESPACE).unwrap())
            .collect();
        let nobody = ["nobody"; 4];
        let expected = [
            &["written"; 3][..],
            &nobody[..],
            &["nobody-else", "part"][..],
        ]
        .concat();
        assert_eq!(slugs, expected);
    }

    /// However a link spells a page it is that page; a private one gives its own name and nothing of
    /// what stood around it. What names no page stays as it was written.
    #[test]
    fn a_relation_names_the_page_however_it_is_spelt() {
        let page = |name: &str, front: &str| {
            let text = format!("---\ntype: Class\ntitle: {name}\n{front}\n---\n");
            parse_page(&text, &format!("knowledge/{name}.md"), &bases())
                .unwrap()
                .unwrap()
        };
        let links = [
            ("Caf%C3%A9%20Rouge", "red"),
            ("Cafe\u{301} Rouge", "red"),
            ("Folder/Mine%20Alone", "mine-alone--folder"),
            ("Mine Alone.md#Part", "mine-alone"),
            ("Folder/Unread", "unread--folder"),
            ("Notes/Unread", "unread"),
            ("TCP/IP", "tcp-ip"),
            ("Folder/Nobody", "folder-nobody"),
        ];
        let written = links.map(|(link, _)| format!("'[[{link}]]'")).join(", ");
        let mut private = PrivateNames::default();
        let meta = PageMeta {
            title: Some("Mine Alone".into()),
            ..PageMeta::default()
        };
        private.add("working/Diary.md", Some(&meta));
        private.add("working/Notes/Unread.md", None);
        let out = project_ontology(
            &[
                page("Caf\u{e9} Rouge", "resource: urn:ngm:class:red"),
                page("Child", &format!("is-a: [{written}]")),
            ],
            &test_vocabulary(),
            &private,
        );
        let expected = links.map(|(_, slug)| format!("{CLASS_NAMESPACE}{slug}"));
        assert_eq!(out.classes[1].parent_classes, expected);
    }

    /// A folder before the name can as well be a word of another name.
    #[test]
    fn a_private_page_is_not_merged_with_what_only_ends_like_it() {
        use visionclaw_domain::models::graph::GraphData;
        use visionclaw_domain::utils::visibility_filter::HiddenLinks;
        use visionclaw_domain::utils::withheld_names::{WithheldNames, WithheldPage};

        let links = ["IP", "TCP/IP", "UDP/IP", "Notes/IP", "TCP/\u{4e2d}"];
        let written = links.map(|link| format!("'[[{link}]]'")).join(", ");
        let text = format!("---\ntype: Class\ntitle: Child\nis-a: [{written}]\n---\n");
        let child = parse_page(&text, "knowledge/Child.md", &bases()).unwrap();
        let mut private = PrivateNames::default();
        private.add("working/Notes/IP.md", None);
        private.add("working/\u{4e2d}.md", None);
        let out = project_ontology(&[child.unwrap()], &test_vocabulary(), &private);
        let made = &out.classes[0].parent_classes;
        let expected = ["ip", "ip--tcp", "ip--udp", "ip", ""];
        assert_eq!(
            *made,
            expected.map(|slug| format!("{CLASS_NAMESPACE}{slug}"))
        );
        let note = WithheldPage {
            path: "working/Notes/IP.md".into(),
            ..WithheldPage::default()
        };
        let names = std::sync::Arc::new(WithheldNames::complete([&note]));
        let hidden = HiddenLinks::for_caller_without(&GraphData::new(), None, true, names);
        let hidden = hidden.unwrap();
        for iri in &made[..4] {
            assert!(hidden.hides_slug(&iri[CLASS_NAMESPACE.len()..]), "{iri}");
        }
    }

    #[test]
    fn the_same_type_under_working_is_not_ontology() {
        assert!(parse_page(CLASS_PAGE, "working/Alpha Beta.md", &bases())
            .expect("parses")
            .is_none());
    }

    #[test]
    fn a_non_ontology_type_is_not_ontology() {
        let note = "---\ntype: Note\npublic: true\n---\n\nBody.\n";
        assert!(parse_page(note, "knowledge/N.md", &bases())
            .expect("parses")
            .is_none());
    }

    #[test]
    fn an_individual_mints_in_the_individual_namespace() {
        let page = "---\ntype: Individual\ntitle: Ada\n---\n";
        let parsed = parse_page(page, "knowledge/Ada.md", &bases())
            .expect("parses")
            .expect("ontology content");
        assert_eq!(parsed.entity.kind, EntityKind::OntologyIndividual);
        assert_eq!(
            parsed.entity.class_iri.as_deref(),
            Some("urn:ngm:individual:ada")
        );
    }

    #[test]
    fn invalid_frontmatter_is_an_error() {
        let broken = "---\ntype: [unclosed\n---\nbody\n";
        assert!(parse_page(broken, "knowledge/B.md", &bases()).is_err());
    }

    /// ADR-2112: the corpus is frontmatter-only. A `key:: value` line carries
    /// no ontology meaning — it is body text, and a page whose only "metadata"
    /// is such a block yields no entity.
    #[test]
    fn a_logseq_property_line_is_body_text_not_metadata() {
        let page = "type:: Class\npublic:: true\nowl:class:: mv:Alpha\n\n# Alpha\n\nProse.\n";
        assert!(
            parse_page(page, "knowledge/Alpha.md", &bases())
                .expect("parsing must not fail")
                .is_none(),
            "a `key:: value` block contributes no structured content"
        );
    }

    /// The same lines inside a page that *does* carry frontmatter do not leak
    /// into the entity either.
    #[test]
    fn a_logseq_property_line_beside_frontmatter_is_ignored() {
        let page = CLASS_PAGE.replace(
            "A fixture class.",
            "resource:: urn:ngm:class:impostor\npublic:: false\n\nA fixture class.",
        );
        let parsed = parse_page(&page, "knowledge/Alpha Beta.md", &bases())
            .expect("parses")
            .expect("frontmatter is still ontology content");
        assert_eq!(
            parsed.entity.class_iri.as_deref(),
            Some("urn:ngm:class:alpha-beta"),
            "identity comes from frontmatter, never from a `key::` line"
        );
        assert!(parsed.entity.public);
    }

    /// A `json-ld` fence is body text too: it neither declares nor overrides
    /// ontology identity.
    #[test]
    fn a_json_ld_fence_is_body_text() {
        let fenced = "---\npublic: true\n---\n\n```json-ld\n{ \"@type\": \"Class\", \"@id\": \"urn:ngm:class:x\" }\n```\n";
        assert!(parse_page(fenced, "knowledge/X.md", &bases())
            .expect("parses")
            .is_none());
    }

    fn test_vocabulary() -> Vocabulary {
        Vocabulary::from_yaml_str(
            r#"
version: 3
namespace: "urn:ngm:class:"
relations:
  is-a:     { owl: "rdfs:subClassOf" }
  requires: { owl: "vc:requires" }
  uses:     { owl: "vc:uses" }
"#,
        )
        .expect("test vocabulary")
    }

    #[test]
    fn the_projection_resolves_relations_to_declared_resources() {
        let parent = "---\ntype: Class\ntitle: Device\nresource: urn:ngm:class:the-device\npublic: true\n---\nA thing.\n";
        let child = "---\ntype: Class\ntitle: Camera\nresource: urn:ngm:class:camera\npublic: true\ndomain: robotics\nquality: 0.7\nis-a:\n- '[[Device]]'\nrequires:\n- '[[Lens]]'\nuses:\n- '[[Light]]'\n---\nCaptures light.\n";
        let pages: Vec<ParsedPage> = [
            (parent, "knowledge/Device.md"),
            (child, "knowledge/Camera.md"),
        ]
        .into_iter()
        .map(|(text, path)| parse_page(text, path, &bases()).unwrap().unwrap())
        .collect();

        let projection = project_ontology(&pages, &test_vocabulary(), &PrivateNames::default());
        assert_eq!(projection.classes.len(), 2);
        let camera = projection
            .classes
            .iter()
            .find(|c| c.iri == "urn:ngm:class:camera")
            .expect("camera");
        assert_eq!(
            camera.parent_classes,
            vec!["urn:ngm:class:the-device".to_string()],
            "a page target resolves to that page's declared resource"
        );
        assert_eq!(camera.requires, vec!["urn:ngm:class:lens".to_string()]);
        assert_eq!(
            camera.other_relationships.get("uses"),
            Some(&vec!["urn:ngm:class:light".to_string()])
        );
        assert_eq!(camera.description.as_deref(), Some("Captures light."));
        assert_eq!(camera.source_domain.as_deref(), Some("robotics"));
        assert_eq!(camera.quality_score, Some(0.7));

        assert_eq!(projection.axioms.len(), 1);
        let axiom = &projection.axioms[0];
        assert_eq!(axiom.axiom_type, AxiomType::SubClassOf);
        assert_eq!(axiom.subject, "urn:ngm:class:camera");
        assert_eq!(axiom.object, "urn:ngm:class:the-device");
    }

    /// A nested namespace stays in the id, and a furniture path is refused
    /// rather than quietly given an identity.
    #[test]
    fn the_id_is_relative_to_the_matching_base_and_furniture_is_refused() {
        let parsed = parse_page(CLASS_PAGE, "knowledge/Ns/Deep/Alpha Beta.md", &bases())
            .expect("parses")
            .expect("ontology content");
        assert_eq!(parsed.page.id, "Ns/Deep/Alpha Beta");
        assert_eq!(
            parsed.page.rel_path,
            std::path::Path::new("Ns/Deep/Alpha Beta.md")
        );
        for path in [
            "knowledge/templates/Class.md",
            "knowledge/bases/All.md",
            "working/assets/x.md",
            "working/journals/2026-09-22.md",
            "knowledge/.deleted/Gone.md",
            "elsewhere/Alpha.md",
        ] {
            assert!(
                parse_page(CLASS_PAGE, path, &bases()).is_err(),
                "{path} must not be parsed as a page"
            );
        }
    }
}
