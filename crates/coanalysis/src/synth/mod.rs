//! Synthetic Markdown vaults with known truth (`PROTOCOL.md` section 14).
//!
//! Section 14 requires the registered test to be proved on generated vaults
//! before it touches real data. Each constructor of [`Spec`] builds the vault
//! of one row, [`write()`] puts it on disk in the form
//! [`Snapshot::load`](crate::corpus::Snapshot::load) reads, and the returned
//! [`Truth`] says what was put there and why.
//!
//! | Section 14 row | Constructor | What carries signal |
//! |---|---|---|
//! | No signal | [`Spec::no_signal`] | degree and domain only |
//! | Planted signal | [`Spec::planted`] | link communities and topic words |
//! | Below δ | [`Spec::below_delta`] | the same, very weakly |
//! | Wording only | [`Spec::wording_only`] | linked pages name each other |
//! | Wording with follow-on | [`Spec::wording_follow_on`] | naming, then content words |
//! | Tool trace, links | [`Spec::tool_trace_links`] | links drawn by tool |
//! | Tool trace, text | [`Spec::tool_trace_text`] | links by tool, one template per tool |
//! | Ordinary-word abbreviation | [`Spec::ordinary_abbreviation`] | nothing planted |
//!
//! Beside the rows, [`Spec::plants`] plants cases for the kinds of candidate that
//! a rule finds (ADR-2275 (a), (b) and (d)). No row has any, and a vault without
//! them has the bytes it had before there was the option. [`Spec::withheld`] leaves
//! drawn links out, for the model screen; the same holds for it.
//!
//! # Model
//!
//! * **Degrees.** Each page has a popularity drawn log-normally (median 11,
//!   spread 1.15, cut at `900 · N / 9900`, section 13); the ten domain roots
//!   take a quarter of the cut. Half the sum of popularities is the number of links drawn.
//!   One end of a link is drawn by popularity; the other from that page's
//!   community, topic, tool or domain, with the shares of [`LinkShares`], or
//!   from all pages, again by popularity.
//! * **Relations.** Each linked pair gets one relation in the shares of
//!   [`RELATION_SHARES`]. Where an inverse is declared, 15% of pairs are
//!   authored from both sides; 4% of pairs carry a second plain relation.
//!   `is-a`, `requires`, `depends-on`, `has-part` and `part-of` follow one
//!   hidden rank, so none of them has a cycle.
//! * **Words.** Every invented word opens with `z v k g y j`, closes with
//!   `x q h w` and uses neither letter set inside, so a run of words reads
//!   back one way only: a page is named only where a name was written. A
//!   title is a topic's head word and one to three words used by no other
//!   name.
//! * **Bodies.** Headings, prose lines of one to three sentences, bullets, a
//!   table and fenced code now and then; a median near 17 units and 242
//!   tokens (section 16, item 6). Namings and follow-ons add to that: about
//!   19 units in the "Wording only" vault and 22 with follow-ons.

mod body;
mod graph;
mod lexicon;
mod plant;

use std::fs;
use std::io::{self, Write as _};
use std::path::Path;

use crate::seeds::Seeds;

/// Pages of a full vault, the `N` of section 3: what section 14 calls a "full"
/// vault, used by every row that gives no number.
pub const FULL_PAGES: usize = 9_900;
/// Pages of a small vault, for quick checks. No row of section 14 is judged on
/// one.
pub const SMALL_PAGES: usize = 2_000;
/// Domains of every vault, each with one root page (section 4.3 (2)). A root
/// is a quarter as popular as the most popular page allowed.
pub const DOMAINS: usize = 10;
/// Share of the pages in each domain. Section 14's "No signal" row draws links
/// by degree and domain, so the sizes are unequal.
pub const DOMAIN_SHARES: [f64; DOMAINS] =
    [0.20, 0.16, 0.14, 0.12, 0.10, 0.08, 0.07, 0.05, 0.045, 0.035];
/// Share of the pages stamped by each tool, largest first. The last class is
/// left unstamped: it is the tool `none` of section 3. The unequal sizes are
/// what the two "Tool trace" rows of section 14 draw links by.
pub const TOOL_SHARES: [f64; 12] = [
    0.36, 0.17, 0.13, 0.10, 0.09, 0.05, 0.03, 0.025, 0.015, 0.012, 0.01, 0.008,
];
/// Share of linked pairs given each relation key. `is-a` (transitive),
/// `requires` (transitive, restriction) and `has-part` with `part-of`
/// (restriction) are the only ones section 4.3 (5) reasons over: together a
/// quarter of pairs, sparse enough that few pairs are derivable and far more
/// than 10,000 stay eligible on a full vault. `same-as` makes two pages
/// equivalent (4.2), so it is as rare as on the real corpus, where 19 resolve.
/// The same shares serve every row of section 14.
pub const RELATION_SHARES: [(&str, f64); 14] = [
    ("is-a", 0.09),
    ("requires", 0.08),
    ("has-part", 0.05),
    ("part-of", 0.03),
    ("related-to", 0.27),
    ("uses", 0.14),
    ("supports", 0.08),
    ("enables", 0.08),
    ("enabled-by", 0.02),
    ("bridges-to", 0.08),
    ("depends-on", 0.03),
    ("supported-by", 0.01),
    ("contrasts-with", 0.0398),
    ("same-as", 0.0002),
];

/// Size of a vault (section 14, "full").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    /// [`FULL_PAGES`] pages: what the rows of section 14 are judged on.
    Full,
    /// [`SMALL_PAGES`] pages.
    Small,
}

impl Size {
    /// The number of pages, roots included; [`Size::Full`] is the vault the
    /// rows of section 14 mean.
    #[must_use]
    pub fn pages(self) -> usize {
        match self {
            Self::Full => FULL_PAGES,
            Self::Small => SMALL_PAGES,
        }
    }
}

/// Which row of section 14 a vault serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// "No signal".
    NoSignal,
    /// "Planted signal".
    Planted,
    /// "Below δ".
    BelowDelta,
    /// "Wording only".
    WordingOnly,
    /// "Wording with follow-on".
    WordingFollowOn,
    /// "Tool trace, links".
    ToolTraceLinks,
    /// "Tool trace, text".
    ToolTraceText,
    /// "Ordinary-word abbreviation".
    OrdinaryAbbreviation,
}

impl Kind {
    /// The part of the seed purpose that names the kind. The two wording kinds
    /// share it, so that replicate `k` of each has the same pages, links and
    /// naming, and the change section 14 reports is paired.
    fn stream(self) -> &'static str {
        match self {
            Self::NoSignal => "no-signal",
            Self::Planted => "planted",
            Self::BelowDelta => "below-delta",
            Self::WordingOnly | Self::WordingFollowOn => "wording",
            Self::ToolTraceLinks => "tool-links",
            Self::ToolTraceText => "tool-text",
            Self::OrdinaryAbbreviation => "ordinary",
        }
    }
}

/// Where the second end of a link is drawn from. What is left of 1 after the
/// four shares goes to all pages. Every draw is weighted by popularity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinkShares {
    /// The first end's community: the knob for shared neighbours (rows
    /// "Planted signal" and "Below δ").
    pub community: f64,
    /// The first end's topic: the knob for shared words, read by keyword
    /// search and text similarity (the same rows).
    pub topic: f64,
    /// The first end's tool (the two "Tool trace" rows).
    pub tool: f64,
    /// The first end's domain ("No signal": "degree and domain").
    pub domain: f64,
}

/// What a body's words are drawn from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Words {
    /// Share of content words drawn from the page's topic (40 words, 8 of
    /// them title head words). Topics ignore links unless
    /// [`LinkShares::topic`] is above 0.
    pub topic_share: f64,
    /// One body template per tool (row "Tool trace, text"): every page of a
    /// tool has the same lines, with `template_noise` of the words redrawn.
    pub template: bool,
    /// Share of a template's content words redrawn per page.
    pub template_noise: f64,
}

/// Where the content words of a follow-on sit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// After the removal block: the naming unit, a neutral unit (which the
    /// block takes), then the content unit. This is the *content* plant of
    /// section 7.4, "in the unit after a gap", which survives hiding.
    AfterBlock,
    /// In the unit straight after the naming unit, inside the removal block
    /// of section 3, so hiding takes it too.
    InBlock,
}

/// Content words about the named page (row "Wording with follow-on").
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FollowOn {
    /// Share of naming units followed by three content words of the other
    /// page (its head word and two of its own words), without its name.
    pub share: f64,
    /// Where they sit.
    pub placement: Placement,
}

/// Linked pages naming each other in their bodies (the two "Wording" rows).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Naming {
    /// Share of linked pairs (roots and `same-as` aside) where a body names
    /// the other page, by title, alias, abbreviation or wikilink.
    pub share: f64,
    /// Share of named pairs where both bodies do.
    pub both_ends: f64,
    /// The most names one body carries, so that a hub's body stays bounded.
    pub per_page: usize,
    /// Content words after the naming units.
    pub follow_on: Option<FollowOn>,
}

/// Abbreviations in brackets straight after a page's own name (section 3 (ii)).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Abbreviations {
    /// Share of pages with an invented four-capital abbreviation.
    pub invented: f64,
    /// Share of pages whose abbreviation is an ordinary word in capitals
    /// (`MAP`), the word being common in lower case in bodies (row
    /// "Ordinary-word abbreviation"). At most one page per word.
    pub ordinary: f64,
}

/// Everything that decides a vault, apart from the seeds. Every knob is a
/// public field; the constructors give the settings of the section 14 rows.
#[derive(Debug, Clone, PartialEq)]
pub struct Spec {
    /// The row.
    pub kind: Kind,
    /// The size (section 14, "full").
    pub size: Size,
    /// Which of a row's repeated vaults (section 14 asks for 20 of some).
    pub replicate: u32,
    /// How links are drawn.
    pub links: LinkShares,
    /// How bodies are worded.
    pub words: Words,
    /// Who names whom.
    pub naming: Naming,
    /// Which pages have abbreviations.
    pub abbreviations: Abbreviations,
    /// Pages in a link community, within one domain.
    pub community_size: usize,
    /// Pages in a topic, within one domain.
    pub topic_size: usize,
    /// Cases planted of each [`PlantKind`] once the vault is drawn; 0 in every
    /// row.
    pub plants: usize,
    /// Drawn links left out of the vault: missing links that are right, for the
    /// model screen (`PROTOCOL-MODEL-SCREEN.md` section 11). 0 in every row of section 14.
    pub withheld: usize,
}

impl Spec {
    fn base(kind: Kind, size: Size) -> Self {
        Self {
            kind,
            size,
            replicate: 0,
            links: LinkShares {
                community: 0.0,
                topic: 0.0,
                tool: 0.0,
                domain: 0.45,
            },
            words: Words {
                topic_share: 0.3,
                template: false,
                template_noise: 0.15,
            },
            naming: Naming {
                share: 0.0,
                both_ends: 0.1,
                per_page: 12,
                follow_on: None,
            },
            abbreviations: Abbreviations {
                invented: 0.01,
                ordinary: 0.001,
            },
            community_size: 20,
            topic_size: 50,
            plants: 0,
            withheld: 0,
        }
    }

    /// Row "No signal": links drawn by degree and domain, words unrelated to
    /// them. Bodies still have topics, so the text has the same make-up as in
    /// [`Spec::planted`].
    #[must_use]
    pub fn no_signal(size: Size) -> Self {
        Self::base(Kind::NoSignal, size)
    }

    /// Row "Planted signal": 15% of link draws stay in a community of 20
    /// (shared neighbours) and 37% in a topic of 50 (shared words), for gains
    /// near 0.15 over number of links on a full vault. On a small one the
    /// shared-neighbour gain is nearer 0.1.
    #[must_use]
    pub fn planted(size: Size) -> Self {
        let mut spec = Self::base(Kind::Planted, size);
        spec.links = LinkShares {
            community: 0.15,
            topic: 0.37,
            tool: 0.0,
            domain: 0.0,
        };
        spec
    }

    /// Row "Below δ": the planted vault with link shares small enough for
    /// gains near 0.01.
    #[must_use]
    pub fn below_delta(size: Size) -> Self {
        let mut spec = Self::base(Kind::BelowDelta, size);
        spec.links = LinkShares {
            community: 0.11,
            topic: 0.028,
            tool: 0.0,
            domain: 0.34,
        };
        spec
    }

    /// Row "Wording only": the links of [`Spec::no_signal`], and 55% of linked
    /// pairs naming each other. The share is above the real corpus's 41% so
    /// that the gap plants of section 7.4 can reach 40% of linked items.
    #[must_use]
    pub fn wording_only(size: Size) -> Self {
        let mut spec = Self::base(Kind::WordingOnly, size);
        spec.naming.share = 0.55;
        spec
    }

    /// Row "Wording with follow-on": the same vault, with half the naming
    /// units followed, after the removal block, by three content words.
    #[must_use]
    pub fn wording_follow_on(size: Size) -> Self {
        let mut spec = Self::wording_only(size);
        spec.kind = Kind::WordingFollowOn;
        spec.naming.follow_on = Some(FollowOn {
            share: 0.5,
            placement: Placement::AfterBlock,
        });
        spec
    }

    /// Row "Tool trace, links": 85% of link draws stay within a tool.
    #[must_use]
    pub fn tool_trace_links(size: Size) -> Self {
        let mut spec = Self::base(Kind::ToolTraceLinks, size);
        spec.links = LinkShares {
            community: 0.0,
            topic: 0.0,
            tool: 0.85,
            domain: 0.0,
        };
        spec
    }

    /// Row "Tool trace, text": the links of [`Spec::tool_trace_links`] and one
    /// body template per tool.
    #[must_use]
    pub fn tool_trace_text(size: Size) -> Self {
        let mut spec = Self::tool_trace_links(size);
        spec.kind = Kind::ToolTraceText;
        spec.words.template = true;
        spec.words.topic_share = 0.0;
        spec
    }

    /// Row "Ordinary-word abbreviation": nothing planted; up to one page per
    /// ordinary word takes it, in capitals, as an abbreviation.
    #[must_use]
    pub fn ordinary_abbreviation(size: Size) -> Self {
        let mut spec = Self::base(Kind::OrdinaryAbbreviation, size);
        spec.abbreviations.ordinary = 0.03;
        spec
    }

    /// The same vault settings for another replicate.
    #[must_use]
    pub fn replicate(mut self, replicate: u32) -> Self {
        self.replicate = replicate;
        self
    }

    /// The same vault with `plants` cases of each [`PlantKind`].
    #[must_use]
    pub fn with_plants(mut self, plants: usize) -> Self {
        self.plants = plants;
        self
    }

    /// The same vault with `withheld` of its drawn links left out. The words stay:
    /// a page that named the other still does.
    #[must_use]
    pub fn with_withheld(mut self, withheld: usize) -> Self {
        self.withheld = withheld;
        self
    }

    /// The seed purpose of this vault, under the `test/` prefix of section 12.
    #[must_use]
    pub fn purpose(&self) -> String {
        format!("test/synth/{}/{}", self.kind.stream(), self.replicate)
    }

    fn check(&self) -> Result<(), String> {
        let l = self.links;
        let shares = [
            ("links.community", l.community),
            ("links.topic", l.topic),
            ("links.tool", l.tool),
            ("links.domain", l.domain),
            ("words.topic_share", self.words.topic_share),
            ("words.template_noise", self.words.template_noise),
            ("naming.share", self.naming.share),
            ("naming.both_ends", self.naming.both_ends),
            (
                "naming.follow_on.share",
                self.naming.follow_on.map_or(0.0, |f| f.share),
            ),
            ("abbreviations.invented", self.abbreviations.invented),
            ("abbreviations.ordinary", self.abbreviations.ordinary),
        ];
        if let Some((name, value)) = shares.iter().find(|(_, v)| !(0.0..=1.0).contains(v)) {
            return Err(format!("{name} is {value}, not a share between 0 and 1"));
        }
        let drawn = l.community + l.topic + l.tool + l.domain;
        if drawn > 1.0 + 1e-9 {
            return Err(format!("the link shares add to {drawn}, above 1"));
        }
        if self.community_size < 2 || self.topic_size < 2 {
            return Err("communities and topics need at least two pages".to_owned());
        }
        Ok(())
    }
}

/// Why a linked pair was drawn: by community or topic (rows "Planted signal"
/// and "Below δ"), tool ("Tool trace"), or domain and degree ("No signal").
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Cause {
    /// Both ends in one community.
    Community,
    /// Both ends in one topic.
    Topic,
    /// Both ends stamped by one tool.
    Tool,
    /// Both ends in one domain.
    Domain,
    /// Popularity alone.
    Degree,
    /// Part of a planted case ([`Spec::plants`]).
    Plant,
}

/// What a planted case is for: one of the kinds of candidate that a rule finds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PlantKind {
    /// Two recorded statements that cannot both hold. The cases take turns: a
    /// parent that is contrasted with; a grandparent that is disjoint; one page
    /// that is the same and disjoint; two pages that are each other's parent; and
    /// two disjoint pages with a common child.
    Conflict,
    /// `A requires C`, one half of `A requires B requires C`, and the first page of
    /// the other half names its last.
    Step,
    /// A link between two domains whose pages have few other links, share no
    /// neighbour and have no word in common.
    Unexpected,
}

/// One planted case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plant {
    /// What it is for.
    pub kind: PlantKind,
    /// The pages a question about it names: the two pages of the claim in dispute
    /// or of the link, or both ends with the step in the middle.
    pub pages: Vec<usize>,
}

/// How a body names a page (rows "Wording only" and "Wording with follow-on").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    /// Its title, in plain text.
    Title,
    /// Its alias, in plain text.
    Alias,
    /// Its bracketed abbreviation, in plain text.
    Abbreviation,
    /// `[[Title]]`.
    Wikilink,
    /// `[[slug|Title]]`; a plain title in a table row, where `|` cannot be
    /// written.
    SlugWikilink,
}

/// One page as generated. Pages are in the loader's order, so page `i` here
/// is page `i` of [`Corpus::pages`](crate::corpus::Corpus::pages). These are
/// the facts the checks of section 14 are made against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageTruth {
    /// Title and file stem.
    pub title: String,
    /// The `domain` value.
    pub domain: String,
    /// The `generated.via` value; `None` for the unstamped class.
    pub tool: Option<String>,
    /// Topic number, unique over domains.
    pub topic: usize,
    /// Community number, unique over domains.
    pub community: usize,
    /// One of the ten domain roots.
    pub root: bool,
    /// The `aliases` list.
    pub aliases: Vec<String>,
    /// The `slug` value.
    pub slug: String,
    /// The abbreviation written in brackets after the page's title in its own
    /// body.
    pub abbreviation: Option<String>,
    /// The abbreviation is an ordinary word in capitals.
    pub ordinary_abbreviation: bool,
}

/// One linked pair as drawn: the truth that section 14's rows hide and recover.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkTruth {
    /// The lower page.
    pub a: usize,
    /// The higher page.
    pub b: usize,
    /// The relation key drawn (see [`RELATION_SHARES`]); an inverse or a
    /// second relation may be authored too.
    pub relation: &'static str,
    /// Why the pair was drawn.
    pub cause: Cause,
}

/// One planted naming: the body of `from` names `to` once (rows "Wording only"
/// and "Wording with follow-on").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mention {
    /// The page whose body names.
    pub from: usize,
    /// The page named.
    pub to: usize,
    /// How.
    pub form: Form,
    /// A unit with three content words of `to` follows.
    pub follow_on: bool,
}

/// What [`write()`] put into a vault. A page's own title and abbreviation in its
/// own first line are not listed as mentions. Section 14 asks for vaults "with
/// known truth"; this is it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Truth {
    /// Pages in the loader's order.
    pub pages: Vec<PageTruth>,
    /// Linked pairs, sorted by `(a, b)`: exactly the pairs the loader reports.
    pub links: Vec<LinkTruth>,
    /// Planted namings, sorted by `(from, to)`.
    pub mentions: Vec<Mention>,
    /// Planted cases, in the order they were planted.
    pub plants: Vec<Plant>,
    /// Links that were drawn and left out ([`Spec::withheld`]), sorted by `(a, b)`.
    pub withheld: Vec<LinkTruth>,
    /// Whether links were drawn within communities, and within topics.
    pub grouped: [bool; 2],
}

impl Truth {
    /// Whether a link between two pages is right in this made-up world: it was
    /// drawn, recorded or withheld, or the pages share a community or a topic and
    /// links are drawn within those. Any other missing link is known to be false.
    #[must_use]
    pub fn is_right(&self, p: usize, q: usize) -> bool {
        let ends = (p.min(q), p.max(q));
        let drawn = |links: &[LinkTruth]| links.binary_search_by_key(&ends, |l| (l.a, l.b)).is_ok();
        let (a, b) = (&self.pages[p], &self.pages[q]);
        let [by_community, by_topic] = self.grouped;
        (by_community && a.community == b.community)
            || (by_topic && a.topic == b.topic)
            || drawn(&self.links)
            || drawn(&self.withheld)
    }
}

/// `disjoint-with` is declared only where a plant uses it.
fn vocabulary(roots: &[String], disjoint: bool) -> String {
    let disjoint = if disjoint {
        "  disjoint-with: { owl: \"owl:disjointWith\" }\n"
    } else {
        ""
    };
    format!(
        r#"version: 3
namespace: "urn:ngm:class:"
relations:
  is-a: {{ owl: "rdfs:subClassOf", characteristics: [transitive] }}
  related-to: {{ owl: "vc:relatedTo" }}
  enables: {{ owl: "vc:enables", inverse: enabled-by }}
  uses: {{ owl: "vc:uses" }}
  requires: {{ owl: "vc:requires", characteristics: [transitive], restriction: true }}
  has-part: {{ owl: "vc:hasPart", inverse: part-of, restriction: true }}
  supports: {{ owl: "vc:supports" }}
  bridges-to: {{ owl: "vc:bridgesTo" }}
  contrasts-with: {{ owl: "vc:contrastsWith" }}
  depends-on: {{ owl: "vc:dependsOn", characteristics: [transitive] }}
  part-of: {{ owl: "vc:isPartOf", inverse: has-part }}
  enabled-by: {{ owl: "vc:enabledBy", inverse: enables }}
  supported-by: {{ owl: "vc:supportedBy", inverse: supports }}
  same-as: {{ owl: "skos:exactMatch", emitted: false }}
{disjoint}scalars:
  domain: {{ type: text, required: true, roots: [{}] }}
"#,
        roots.join(", ")
    )
}

/// Write the vault of `spec` into `dir` and return its truth: the generator of
/// section 14.
///
/// The bytes written and the truth depend only on `spec` and on the master
/// seed of `seeds`, through the purpose [`Spec::purpose`].
///
/// ```
/// use coanalysis::corpus::Snapshot;
/// use coanalysis::seeds::Seeds;
/// use coanalysis::synth::{self, Size, Spec};
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let dir = tempfile::tempdir()?;
/// let truth = synth::write(&Spec::no_signal(Size::Small), dir.path(), &Seeds::default())?;
/// let corpus = Snapshot::load(dir.path())?.corpus;
/// assert_eq!(corpus.pairs.len(), truth.links.len());
/// # Ok(())
/// # }
/// ```
///
/// # Errors
/// [`io::ErrorKind::InvalidInput`] when a share of `spec` is out of range or the
/// vault has no room for its plants,
/// [`io::ErrorKind::AlreadyExists`] when `dir/knowledge` already holds
/// anything, and any error of writing the files.
pub fn write(spec: &Spec, dir: &Path, seeds: &Seeds) -> io::Result<Truth> {
    spec.check()
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    let knowledge = dir.join("knowledge");
    let ontology = dir.join("ontology");
    fs::create_dir_all(&knowledge)?;
    fs::create_dir_all(&ontology)?;
    if fs::read_dir(&knowledge)?.next().is_some() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "the vault's knowledge folder is not empty",
        ));
    }
    let purpose = spec.purpose();
    let mut plan = graph::plan(spec, seeds, &purpose);
    let mut mentions = body::mentions(spec, &plan, seeds, &purpose);
    let withheld = if spec.withheld == 0 {
        Vec::new()
    } else {
        let rng = &mut seeds.indexed(&purpose, graph::stream::WITHHELD);
        graph::withhold(spec.withheld, rng, &mut plan)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?
    };
    let plants = if spec.plants == 0 {
        Vec::new()
    } else {
        let rng = &mut seeds.indexed(&purpose, graph::stream::PLANTS);
        plant::plant(spec.plants, rng, &mut plan, &mut mentions)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?
    };

    fs::write(
        dir.join("vault.toml"),
        "[vault]\nname = \"synthetic\"\n\n[vocabulary]\npath = \"ontology/vocabulary.yaml\"\n",
    )?;
    fs::write(
        ontology.join("vocabulary.yaml"),
        vocabulary(&plan.domains, spec.plants > 0),
    )?;
    fs::write(ontology.join("collision-allowlist.yaml"), "allow: []\n")?;
    fs::write(ontology.join("collision-decisions.yaml"), "decisions: []\n")?;
    body::pages(spec, &plan, &mentions, seeds, &purpose, |title, text| {
        fs::File::create(knowledge.join(format!("{title}.md")))?.write_all(text.as_bytes())
    })?;
    let grouped = [spec.links.community > 0.0, spec.links.topic > 0.0];
    Ok(plan.truth(mentions, plants, withheld, grouped))
}
