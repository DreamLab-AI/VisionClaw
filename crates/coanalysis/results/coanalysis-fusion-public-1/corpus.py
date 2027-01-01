#!/usr/bin/env python3
"""Build the public corpus of `coanalysis-fusion-public-1` (rule: CORPUS-RULE.md).

    corpus.py select  --cache DIR     walk the categories, write the manifest (run once)
    corpus.py fetch   --cache DIR     fetch the revisions that the manifest names
    corpus.py vault   --cache DIR --out DIR     write the vault the kit reads

To rebuild the corpus, use `fetch` and `vault`. Python, standard library only: this is
thin glue between a web API and a folder of Markdown, and nothing here scores anything.
"""

import argparse
import gzip
import hashlib
import html
import io
import json
import re
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from collections import deque
from pathlib import Path

API = "https://en.wikipedia.org/w/api.php"
AGENT = "corpus-sampler/0.1 (research; generic client)"
AT = "2026-12-31T00:00:00Z"
ROOTS = ["Machine learning", "Quantum mechanics", "Molecular biology", "Macroeconomics", "Epistemology", "Immunology"]
DEPTH, CAP = 3, 2_000
SKIP_CATEGORY = ("stubs", "wikipedia", "templates", "redirects")
SKIP_TITLE = ("List of", "Lists of", "Outline of", "Index of", "Glossary of", "Timeline of")
CUT = {"see also", "references", "notes", "footnotes", "citations", "notes and references", "bibliography",
       "sources", "works cited", "further reading", "external links", "gallery"}
HERE = Path(__file__).resolve().parent
MANIFEST, REDIRECTS = HERE / "manifest.tsv.gz", HERE / "redirects.tsv.gz"
COLUMNS = ["title", "pageid", "revid", "timestamp", "sha1", "domain", "category", "depth"]


# --- the API ---------------------------------------------------------------------------

def call(cache, **query):
    """One API request, kept on disk. One at a time, with maxlag and growing waits."""
    query = {"action": "query", "format": "json", "formatversion": "2", "maxlag": "5", **query}
    body = urllib.parse.urlencode(sorted(query.items())).encode()
    kept = cache / "api" / (hashlib.sha256(body).hexdigest() + ".json.gz")
    if kept.exists():
        return json.loads(gzip.decompress(kept.read_bytes()))
    wait = 2
    for _ in range(10):
        try:
            request = urllib.request.Request(API, body, {"User-Agent": AGENT, "Accept-Encoding": "gzip"})
            with urllib.request.urlopen(request, timeout=120) as reply:
                raw = reply.read()
                if reply.headers.get("Content-Encoding") == "gzip":
                    raw = gzip.decompress(raw)
            answer = json.loads(raw)
            if "error" not in answer:
                kept.parent.mkdir(parents=True, exist_ok=True)
                part = kept.with_suffix(".part")
                part.write_bytes(gzip.compress(raw))
                part.rename(kept)
                time.sleep(1)
                return answer
            print("API says", answer["error"].get("code"), file=sys.stderr)
            if answer["error"].get("code") not in ("maxlag", "ratelimited", "readonly"):
                raise SystemExit(json.dumps(answer["error"]))
        except urllib.error.HTTPError as e:
            asked = e.headers.get("Retry-After", "")
            wait = max(wait, int(asked) if asked.isdigit() else 0)
            print(f"HTTP {e.code}, waiting {wait} s", file=sys.stderr)
        except (urllib.error.URLError, TimeoutError, ConnectionError, json.JSONDecodeError) as e:
            print("retry after", e, file=sys.stderr)
        time.sleep(wait)
        wait = min(2 * wait, 120)
    raise SystemExit("the API does not answer")


def pages_of(cache, **query):
    """Every page of a query, over all its continuations."""
    more = {}
    while True:
        answer = call(cache, **query, **more)
        yield from answer.get("query", {}).get("pages", [])
        more = answer.get("continue")
        if not more:
            return


def batches(items, size):
    for at in range(0, len(items), size):
        yield items[at:at + size]


def keep_texts(cache, wanted, key):
    """Fetch the content of `wanted` (page or revision ids), 50 at a time, and write each
    revision to text/<revid>. Gives what the API says of every page."""
    (cache / "text").mkdir(parents=True, exist_ok=True)
    found = {}
    for number, ids in enumerate(batches(sorted(wanted), 50)):
        query = {key: "|".join(map(str, ids)), "prop": "revisions", "rvslots": "main",
                 "rvprop": "ids|timestamp|sha1|content"}
        for page in pages_of(cache, **query):
            for revision in page.get("revisions", []):
                text = revision["slots"]["main"].get("content")
                if text is None:
                    continue
                found[revision["revid"]] = (page["pageid"], page["title"], revision)
                (cache / "text" / str(revision["revid"])).write_text(text, encoding="utf-8", newline="")
        if number % 20 == 0:
            print(f"texts: {len(found)} of {len(wanted)}", file=sys.stderr)
    return found


# --- select ----------------------------------------------------------------------------

def walk(cache, root, taken):
    """The articles of one domain, in the order of the rule."""
    queue, met, articles = deque([(f"Category:{root}", 0)]), {f"Category:{root}"}, []
    while queue and len(articles) < CAP:
        category, depth = queue.popleft()
        members, more = [], {}
        while more is not None:
            answer = call(cache, list="categorymembers", cmtitle=category, cmnamespace="0|14",
                          cmlimit="500", cmprop="ids|title", **more)
            members += answer["query"]["categorymembers"]
            more = answer.get("continue")
        members.sort(key=lambda m: m["title"])
        for member in members:
            title = member["title"]
            if member["ns"] == 14:
                skip = any(word in title.lower() for word in SKIP_CATEGORY)
                if depth < DEPTH and not skip and title not in met:
                    met.add(title)
                    queue.append((title, depth + 1))
            elif len(articles) < CAP and member["pageid"] not in taken:
                if title.startswith(SKIP_TITLE) or "(disambiguation)" in title:
                    continue
                taken.add(member["pageid"])
                articles.append((member["pageid"], root, category.removeprefix("Category:"), depth))
    return articles


def is_no_article(text):
    return (re.match(r"\s*#redirect", text, re.I)
            or re.search(r"\{\{\s*(disambig|disambiguation|dab|hndis|geodis|human name disambiguation|surname"
                         r"|given name|set index)\b", text, re.I))


def select(cache):
    taken, articles = set(), []
    for root in ROOTS:
        own = walk(cache, root, taken)
        print(f"{root}: {len(own)} articles, to depth {own[-1][3]}", file=sys.stderr)
        articles += own
    now = {page: (title, revision) for page, title, revision in
           keep_texts(cache, [a[0] for a in articles], "pageids").values()}
    # Step back from revisions after AT, to the one before each, until none is left.
    while late := {page: r["parentid"] for page, (_, r) in now.items() if r["timestamp"] > AT}:
        print(f"{len(late)} articles were edited after {AT}", file=sys.stderr)
        before = {page: (title, r) for page, title, r in
                  keep_texts(cache, [parent for parent in late.values() if parent], "revids").values()}
        for page in late:
            del now[page]
        now |= before
    rows, titles = [], {}
    for page, domain, category, depth in articles:
        if page not in now:
            continue
        title, revision = now[page]
        text = (cache / "text" / str(revision["revid"])).read_text(encoding="utf-8")
        if is_no_article(text):
            continue
        titles[page] = title
        rows.append([title, page, revision["revid"], revision["timestamp"], revision["sha1"], domain, category, depth])
    rows.sort(key=lambda row: row[0])
    write_table(MANIFEST, COLUMNS, rows)
    # Every redirect to an article of the sample; only those that a text uses are kept.
    used = set()
    for row in rows:
        used |= {name(target) for target in targets((cache / "text" / str(row[2])).read_text(encoding="utf-8"))}
    redirects = set()
    for ids in batches(sorted(titles), 50):
        for page in pages_of(cache, pageids="|".join(map(str, ids)), prop="redirects", rdnamespace="0",
                             rdlimit="max", rdprop="title"):
            redirects |= {(r["title"], page["title"]) for r in page.get("redirects", []) if r["title"] in used}
    write_table(REDIRECTS, ["redirect", "article"], sorted(redirects))
    print(f"{len(rows)} articles, {len(redirects)} redirects in use", file=sys.stderr)


def write_table(path, columns, rows):
    text = "".join("\t".join(map(str, row)) + "\n" for row in [columns, *rows])
    out = io.BytesIO()
    with gzip.GzipFile(fileobj=out, mode="wb", mtime=0) as packed:
        packed.write(text.encode())
    path.write_bytes(out.getvalue())


def read_table(path):
    lines = gzip.decompress(path.read_bytes()).decode().split("\n")
    return [line.split("\t") for line in lines[1:] if line]


def fetch(cache):
    rows = read_table(MANIFEST)
    missing = [int(row[2]) for row in rows if not (cache / "text" / row[2]).exists()]
    keep_texts(cache, missing, "revids")
    wrong = [row[0] for row in rows if not (cache / "text" / row[2]).exists()
             or hashlib.sha1((cache / "text" / row[2]).read_bytes()).hexdigest() != row[4]]
    print(f"{len(rows) - len(wrong)} of {len(rows)} revisions are as the manifest says")
    if wrong:
        raise SystemExit(f"missing or different: {wrong[:20]}")


# --- wikitext to Markdown --------------------------------------------------------------

LINK = re.compile(r"\[\[([^\[\]|]+)(?:\|([^\[\]]*))?\]\]([a-z]*)")


def name(target):
    """A link target as the title it means."""
    target = re.sub(r"[\s_]+", " ", html.unescape(target).split("#")[0]).strip().lstrip(":").strip()
    return target[:1].upper() + target[1:]


def template_end(text, at):
    """Where the template that opens at `at` ends, or nothing if it never does."""
    open_braces = []
    while at < len(text):
        if text[at] == "{":
            size = 2 if text.startswith("{{", at) else 1
            open_braces.append(size)
            at += size
        elif text[at] == "}":
            size = open_braces[-1]
            if text.startswith("}" * size, at):
                open_braces.pop()
                at += size
                if not open_braces:
                    return at
            else:
                at += 1
        else:
            at = min((i for i in (text.find("{", at), text.find("}", at)) if i >= 0), default=len(text))
    return None


def without_templates(text):
    out, at = [], 0
    while (start := text.find("{{", at)) >= 0:
        out.append(text[at:start])
        at = template_end(text, start) or start + 2
    return "".join(out) + text[at:]


def without_files(text):
    """Drop [[File:...]], [[Image:...]] and [[Category:...]], with the links inside them."""
    out, at = [], 0
    for found in re.finditer(r"\[\[\s*(?:file|image|category)\s*:", text, re.I):
        if found.start() < at:
            continue
        depth, end = 0, found.start()
        while end < len(text):
            pair = text[end:end + 2]
            if pair == "[[":
                depth, end = depth + 1, end + 2
            elif pair == "]]":
                depth, end = depth - 1, end + 2
                if depth == 0:
                    break
            else:
                end += 1
        out.append(text[at:found.start()])
        at = end
    return "".join(out) + text[at:]


def without_tables(text):
    kept, depth = [], 0
    for line in text.split("\n"):
        start = line.lstrip(" :*#")
        if start.startswith("{|"):
            depth += 1
        elif depth and start.startswith("|}"):
            depth -= 1
        elif not depth:
            kept.append(line)
    return "\n".join(kept)


def running_text(text):
    """What rule 5 calls running text, still with its wikilinks."""
    text = re.sub(r"<!--.*?-->", "", text, flags=re.S)
    text = re.sub(r"<ref\b[^>]*/\s*>", "", text, flags=re.I)
    text = re.sub(r"<ref\b[^>]*>.*?</ref\s*>", "", text, flags=re.I | re.S)
    drop = "math|chem|ce|gallery|syntaxhighlight|source|timeline|score|imagemap|table|references"
    text = re.sub(rf"<({drop})\b[^>]*/\s*>", "", text, flags=re.I)
    text = re.sub(rf"<({drop})\b[^>]*>.*?</\1\s*>", "", text, flags=re.I | re.S)
    text = without_files(without_tables(without_templates(text)))
    kept, cut = [], False
    for line in text.split("\n"):
        heading = re.match(r"^(=+)\s*(.*?)\s*\1\s*$", line)
        if heading and len(heading[1]) <= 2:
            cut = re.sub(r"<[^>]*>|'{2,}", "", heading[2]).strip().lower() in CUT
        if not cut:
            kept.append(line)
    return "\n".join(kept)


def targets(text):
    return [found[1] for found in LINK.finditer(running_text(text))]


def stem(title):
    """The file name of an article: its title without what a file or a wikilink cannot hold."""
    return re.sub(r'[/\\:*?"<>|#^\[\]]', "-", title).lstrip(".").strip()


def markdown(title, text, resolve, stems):
    """The body, and the articles it links to, in order."""
    linked = {}

    def link(found):
        label = (found[2] if found[2] is not None else found[1]) + found[3]
        label = re.sub(r"\s+", " ", re.sub(r"<[^>]*>|'{2,}|[\[\]|]", "", html.unescape(label))).strip()
        to = resolve.get(name(found[1]))
        if to is None or to == title or not label:
            return label
        linked[to] = None
        return f"[[{stems[to]}|{label}]]"

    text = running_text(text)
    text = re.sub(r"\[(?:https?:)?//[^\s\]]+\s*([^\]]*)\](?!\])", r"\1", text)
    lines = []
    for line in text.split("\n"):
        line = LINK.sub(link, line)
        line = html.unescape(re.sub(r"<[^>]*>|'{2,}|__[A-Z]+__|\{\{|\}\}", "", line)).replace("\u00a0", " ").strip()
        heading = re.match(r"^(=+)\s*(.*?)\s*\1$", line)
        if heading:
            line = "#" * min(len(heading[1]), 6) + " " + heading[2]
        elif re.match(r"^[*#]", line):
            line = "- " + line.lstrip("*#:; ")
        else:
            line = line.lstrip(":;| !").strip()
        if re.search(r"\w", line):
            lines.append(line)
    return "\n\n".join(lines) + "\n", list(linked)


VOCABULARY = """version: 3
namespace: "urn:ngm:class:"
relations:
  related-to: {{ owl: "vc:relatedTo" }}
scalars:
  domain: {{ type: text, required: true, roots: [{}] }}
"""


def vault(cache, out):
    rows = read_table(MANIFEST)
    (out / "knowledge").mkdir(parents=True)
    (out / "ontology").mkdir()
    (out / "vault.toml").write_text('[vault]\nname = "public"\n\n[vocabulary]\npath = "ontology/vocabulary.yaml"\n')
    (out / "ontology/vocabulary.yaml").write_text(VOCABULARY.format(", ".join(ROOTS)))
    (out / "ontology/collision-allowlist.yaml").write_text("allow: []\n")
    (out / "ontology/collision-decisions.yaml").write_text("decisions: []\n")
    stems, taken = {}, set()
    for title, page, *_ in rows:
        own = stem(title)
        if own.lower() in taken:
            own = f"{own} ({page})"
        taken.add(own.lower())
        stems[title] = own
    resolve = dict(map(tuple, read_table(REDIRECTS)))
    resolve = {redirect: to for redirect, to in resolve.items() if to in stems} | {title: title for title in stems}
    pairs, words = set(), 0
    for title, _, revision, _, _, domain, *_ in rows:
        body, linked = markdown(title, (cache / "text" / revision).read_text(encoding="utf-8"), resolve, stems)
        words += len(body.split())
        pairs |= {tuple(sorted((title, to))) for to in linked}
        quoted = json.dumps(title, ensure_ascii=False)
        head = f"---\ntype: Class\ntitle: {quoted}\npublic: true\ndomain: {domain}\n"
        if linked:
            entries = (json.dumps(f"[[{stems[to]}]]", ensure_ascii=False) for to in linked)
            head += "related-to:\n" + "".join(f"- {entry}\n" for entry in entries)
        (out / "knowledge" / f"{stems[title]}.md").write_text(f"{head}---\n{body}", encoding="utf-8", newline="")
    degree = dict.fromkeys(stems, 0)
    by_domain = dict.fromkeys(ROOTS, 0)
    for pair in pairs:
        for title in pair:
            degree[title] += 1
    for row in rows:
        by_domain[row[5]] += 1
    ranked = sorted(degree.values())
    at = lambda share: ranked[int(share * (len(ranked) - 1))]
    print(json.dumps({
        "articles": len(rows), "linked_pairs": len(pairs), "words": words, "domains": by_domain,
        "degree": {"mean": round(2 * len(pairs) / len(rows), 2), "zero": ranked.count(0),
                   "p10": at(.1), "p25": at(.25), "median": at(.5), "p75": at(.75), "p90": at(.9), "p99": at(.99),
                   "max": ranked[-1]},
        "two_step_pairs_at_most": sum(d * (d - 1) // 2 for d in ranked),
    }, indent=2))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("step", choices=["select", "fetch", "vault"])
    parser.add_argument("--cache", type=Path, required=True)
    parser.add_argument("--out", type=Path)
    of = parser.parse_args()
    if of.step == "select":
        select(of.cache)
    elif of.step == "fetch":
        fetch(of.cache)
    elif of.out is None or of.out.exists():
        parser.error("vault needs --out, a folder that does not exist yet")
    else:
        vault(of.cache, of.out)


if __name__ == "__main__":
    main()
