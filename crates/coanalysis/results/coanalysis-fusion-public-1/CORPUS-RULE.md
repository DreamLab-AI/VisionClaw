# The selection rule of the public corpus

Written on 1 January 2027, before anything was fetched for it. `corpus.py` beside this file carries it out.

1. **Source.** English Wikipedia, by its public MediaWiki API, as it stood at **T = 2026-12-31T00:00:00Z**: of each article the last
   revision at or before T. Wikipedia keeps no history of who was in a category, so categories and redirects are those of the
   time of fetching. The manifest names every revision, so the corpus can be rebuilt without them.
2. **Domains**, in this order, each with one root category: Machine learning; Quantum mechanics (the API has no members under "Quantum
   physics"); Molecular biology; Macroeconomics; Epistemology; Immunology. They are the six fields of the project's earlier, smaller sample.
3. **Walk.** From each root, breadth first, over subcategories to depth 3 (the root is depth 0). A category gives its articles in
   title order, then its subcategories are put in the queue in title order (order of code points). Passed over: subcategories
   whose title holds "stubs", "Wikipedia", "templates" or "redirects", in any case, and those met before in this domain.
4. **Articles.** Main namespace. Left out by title: those that begin with "List of", "Lists of", "Outline of", "Index of", "Glossary of" or
   "Timeline of", or hold "(disambiguation)". An article belongs to the first domain that reaches it. A domain
   stops at **2,000** articles. After fetching, articles that are redirects or disambiguation pages, or had no revision at T,
   are left out; nothing takes their places.
5. **Links.** A link is a wikilink in the running text of one article that leads to another of the sample, redirects resolved.
   Not running text, and removed before links are read: templates (infoboxes and navigation boxes among them), tables, footnotes, files,
   formulas, and the sections See also, References, Notes, Footnotes, Citations, Notes and references, Bibliography, Sources,
   Works cited, Further reading, External links and Gallery.
6. **If it is too thin.** If fewer than 40,000 pairs of articles are linked, the rule is changed once, before any score, to depth 4 and
   3,000 articles for each domain, and that is the corpus, however thin it is.

Nothing about the lists under test was looked at to choose any of this.
