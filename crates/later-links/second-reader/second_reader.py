#!/usr/bin/env python3
"""Check 5: the same cases and scores by a second program that shares no code.

second_reader.py cases  <old Packages> <old Translation> <new Packages> <dir>
second_reader.py scores <old Packages> <old Translation> <dir>

<dir> holds questions.jsonl and key.jsonl, and for `scores` also scores.jsonl. Written
from PROTOCOL.md. Standard library only; run it with `python3 -I`.
"""
import bz2
import collections
import json
import lzma
import math
import multiprocessing
import re
import sys
import unicodedata

HARD, SOFT = ("Pre-Depends", "Depends"), ("Recommends", "Suggests", "Enhances")

# ---- names and words -------------------------------------------------------------
SPELLING = [(re.compile(p, re.A if i > 1 else 0), r) for i, (p, r) in enumerate([
    (r"is(ed|ing|ation|ations|e|es|er|ers)(?![^\W])", r"iz\1"),
    (r"ys(ed|ing|e|es|er|ers)(?![^\W])", r"yz\1"),
    ("our", "or"), ("centre", "center"), ("metre", "meter"), ("programme", "program"),
    ("catalogue", "catalog"), ("modelling", "modeling"), ("labelling", "labeling"),
    ("defence", "defense"), ("licence", "license"), ("analogue", "analog"),
    ("grey", "gray"), ("behaviour", "behavior")])]
FOLDED = {}
ABBREVIATED = {"e.g", "i.e", "etc", "vs", "cf", "al", "Fig", "No", "Dr"}


def fold(word):
    if word not in FOLDED:
        w = word
        for pattern, by in SPELLING:
            w = pattern.sub(by, w)
        if len(w) >= 4 and not re.search(r"(ss|us|is|ics|sis|xis|ous|ws)$", w):
            if w.endswith("ies"):
                w = w[:-3] + "y"
            elif re.search(r"(ches|shes|xes|sses|zes)$", w):
                w = w[:-2]
            elif w.endswith("s"):
                w = w[:-1]
        FOLDED[word] = w
    return FOLDED[word]


def words(text):
    plain = "".join(c for c in unicodedata.normalize("NFKD", text)
                    if not unicodedata.category(c).startswith("M")).lower()
    return tuple(fold(w) for w in re.findall(r"[a-z0-9]+", plain))


def without_addresses(text):
    out, at = [], 0
    for m in re.finditer(r'\b(?:[a-z][a-z0-9+.\-]*://|www\.)[^\s<>"|\]]+', text, re.I):
        depth, end = 0, m.end()
        for i in range(m.start(), m.end()):
            depth += (text[i] == "(") - (text[i] == ")")
            if depth < 0:
                end = i
                break
        out += [text[at:m.start()], " "]
        at = end
    return "".join(out) + text[at:]


def sentences(text):
    """Cut after . ! or ? before a space and a capital, digit or opening quote, unless what
    stands before the mark is a lone letter, a number or a usual abbreviation."""
    out, start = [], 0
    for m in re.finditer(r"[.!?](?=\s+(\S))", text):
        after = m[1]
        last = re.sub(r"^[\W_]+", "", (text[:m.start()].split() or [""])[-1]
                      if not text[:m.start()][-1:].isspace() else "")
        stays = (len(last) == 1 and last.isalpha() or last in ABBREVIATED
                 or re.fullmatch(r"[0-9.,]*[0-9][0-9.,]*", last))
        if (after.isupper() or after in "0123456789\"'“”‘’«[") and not stays:
            out.append(text[start:m.end()])
            start = m.end()
    return [x for x in out + [text[start:]] if x.strip()]


def pieces(description):
    first, *rest = description.split("\n")
    out, is_open = [first.strip()], False
    for line in rest:
        text = line.strip()
        if text in ("", "."):
            is_open = False
        elif line.startswith("  ") or text[:2] in ("- ", "* ", "+ ", "o "):
            text = text.lstrip("-*+").strip()
            out.append(text[2:] if text.startswith("o ") else text)
            is_open = False
        elif is_open:
            out[-1] += " " + text
        else:
            out.append(text)
            is_open = True
    return out


def cores(name):
    found = {words(name)}
    while True:
        before = name
        for usual in (r"^lib", r"^(python3?|ruby|golang|node|r-cran|r-bioc|haskell|rust|php|fonts|elpa|ocaml)-",
                      r"-(perl|java|dev|data|doc|common|utils|tools|clojure)$", r"[-.]?[0-9][0-9.]*$"):
            name = re.sub(usual, "", name, count=1)
            if len("".join(words(name))) > 1:
                found.add(words(name))
        if name == before:
            return [f for f in found if f]


# ---- a release -------------------------------------------------------------------
def blocks(path):
    opener = bz2.open if path.endswith("bz2") else lzma.open
    with opener(path, "rt", encoding="utf8", errors="replace", newline="\n") as f:
        for block in f.read().split("\n\n"):
            fields = {}
            for m in re.finditer(r"^([^\s:][^:\n]*):(.*(?:\n[ \t].*)*)", block, re.M):
                fields[m[1]] = m[2].strip()
            if "Package" in fields:
                yield fields


def asked(value):
    for group in value.split(","):
        m = re.match(r"[^\s(:\[|]+", group.strip())
        if m:
            yield m[0]


class Release:
    def __init__(self, packages, translation=None):
        binaries = {b["Package"]: b for b in blocks(packages)}
        source = {n: b.get("Source", n).split(" ")[0] for n, b in binaries.items()}
        self.pages = sorted(set(source.values()), key=lambda s: s.encode())
        provided = collections.defaultdict(set)
        for n, b in binaries.items():
            for v in asked(b.get("Provides", "")):
                provided[v].add(source[n])
        self.leads = {v: min(by) for v, by in provided.items() if len(by) == 1} | source
        self.need, self.soft = ({p: set() for p in self.pages} for _ in "ab")
        self.asked = {p: set() for p in self.pages}
        self.own = {p: {p} for p in self.pages}
        for n, b in binaries.items():
            s = source[n]
            self.own[s].add(n)
            for field in HARD + SOFT:
                for v in asked(b.get(field, "")):
                    if field in HARD:
                        self.asked[s].add(v)
                    t = self.leads.get(v)
                    if t and t != s:
                        (self.need if field in HARD else self.soft)[s].add(t)
        self.needed_by = {p: set() for p in self.pages}
        self.near = {p: self.need[p] | self.soft[p] for p in self.pages}
        for p in self.pages:
            for t in self.need[p]:
                self.needed_by[t].add(p)
        for p in self.pages:
            for t in self.need[p] | self.soft[p]:
                self.near[t].add(p)
        counts = {p: collections.Counter() for p in self.pages}
        for n, b in binaries.items():
            counts[source[n]][b.get("Section", "")] += 1
        self.section = {p: min(c, key=lambda s: (-c[s], s)) for p, c in counts.items()}
        base = {p: re.sub(r"[0-9.]", "", p).strip("-") for p in self.pages}
        count = collections.Counter(base.values())
        self.versioned = {p for p in self.pages if count[base[p]] > 1}
        if translation:
            self.read_texts(translation, binaries, source)

    def read_texts(self, translation, binaries, source):
        long = {(b["Package"], b.get("Description-md5")): b["Description-en"]
                for b in blocks(translation) if "Description-en" in b}
        names = collections.defaultdict(set)
        for p, own in self.own.items():
            for n in own:
                if len("".join(words(n))) > 1:
                    names[words(n)].add(p)
        longest = max(map(len, names))
        seen, self.units = {p: set() for p in self.pages}, {p: [] for p in self.pages}
        self.names = {p: set() for p in self.pages}
        for n in sorted(binaries, key=lambda s: s.encode()):
            b, s = binaries[n], source[n]
            for piece in pieces(long.get((n, b.get("Description-md5", "")), b.get("Description", ""))):
                for unit in sentences(piece.lstrip("#|`~-*+ >")):
                    w = words(unit)
                    if w and w not in seen[s]:
                        seen[s].add(w)
                        self.units[s].append(unit.strip())
                        for i in range(len(w)):
                            for k in range(1, min(longest, len(w) - i) + 1):
                                self.names[s] |= names.get(w[i:i + k], set())
        self.text = {p: [w for w in words(without_addresses("\n".join(u))) if len(w) > 1]
                     for p, u in self.units.items()}

    def reach(self, start, hidden=None):
        out = set()
        for lists in (self.need, self.needed_by):
            queue, seen = [start], {start}
            while queue:
                a = queue.pop()
                for b in lists[a]:
                    if b not in seen and {a, b} != {start, hidden}:
                        seen.add(b)
                        queue.append(b)
            out |= seen - {start}
        return out

    def comparable(self, i, b, reached):
        """Whether i and b meet the conditions of section 4, a link aside."""
        if i == b or i in self.versioned or b in self.versioned or b in reached:
            return False
        if b in self.names[i] or i in self.names[b]:
            return False
        spaced = [[" " + " ".join(c) + " " for c in cores(x)] for x in (i, b)]
        return not any(x in y or y in x for x in spaced[0] for y in spaced[1])


def read(path):
    with open(path, encoding="utf8") as f:
        return [json.loads(line) for line in f]


# ---- cases -----------------------------------------------------------------------
def check_question(numbered):
    n, q = numbered
    old, new, both, truth = STATE
    kind, i, wrong = q["set"], q["page"], collections.Counter()
    b = truth[kind, q["id"]]["truth"]
    controls = [m for m in q["members"] if m != b]
    wrong["not 20 different controls"] += len(set(controls)) != 20 or len(q["members"]) != 21
    if kind == "halves":
        ok = b == i and all(len(old.text[m]) >= 40 and len(old.units[m]) >= 2 for m in q["members"])
        wrong["halves"] += not ok
        return wrong
    known = kind == "known_need"
    reached = old.reach(i, b if known else None)
    section = old.section[b] if kind == "section" else None

    def allowed(c):
        return (c != b and c not in old.near[i] and old.comparable(i, c, reached)
                and (section is None or old.section[c] == section)
                and (known or (c in both and c not in new.near[i])))
    wrong["a control breaks a condition"] += not all(map(allowed, controls))
    if known:
        wrong["a known need breaks one"] += not (b in old.need[i] and old.comparable(i, b, reached))
    # Whether nothing nearer in popularity was left out: 1 question in 10.
    if n % 10 == 0:
        of = len(old.needed_by[b]) - known
        distance = lambda c: abs(len(old.needed_by[c]) - of)
        worst = max(map(distance, controls))
        wrong["a closer control was left out"] += any(
            distance(c) < worst and c not in controls and allowed(c) for c in old.pages)
    return wrong


def check_cases(old, new, folder):
    questions, key = read(folder + "/questions.jsonl"), read(folder + "/key.jsonl")
    truth = {(k["set"], k["id"]): k for k in key}
    both = set(old.pages) & set(new.pages)
    mine = {"main": {}, "soft": {}}
    for i in both:
        reached = None
        for kind, lists in (("main", new.need), ("soft", new.soft)):
            for b in lists[i] & both:
                if b in old.near[i] or (kind == "soft" and b in new.need[i]):
                    continue
                reached = old.reach(i) if reached is None else reached
                if not old.comparable(i, b, reached):
                    continue
                if kind == "main" and not any(
                        v not in old.asked[i] and old.leads.get(v, b) == b
                        for v in new.asked[i] if new.leads.get(v) == b):
                    continue
                mine[kind][i, b] = bool(old.need[i] - new.need[i])
    wrong = collections.Counter()
    theirs = {"main": {}, "soft": {}}
    for q in questions:
        if q["set"] in theirs:
            k = truth[q["set"], q["id"]]
            theirs[q["set"]][q["page"], k["truth"]] = k["dropped_a_need"]
    global STATE
    STATE = (old, new, both, truth)
    with multiprocessing.get_context("fork").Pool(16) as pool:
        for found in pool.imap_unordered(check_question, enumerate(questions), chunksize=20):
            wrong.update(found)
    print("new needs that qualify:", len(mine["main"]), "here,", len(theirs["main"]), "there; soft:",
          len(mine["soft"]), "here,", len(theirs["soft"]), "there")
    for kind in mine:
        wrong[kind + " cases differ"] = len(mine[kind].items() ^ theirs[kind].items())
    return wrong


# ---- scores ----------------------------------------------------------------------
def scaled(values):
    mean = sum(sorted(values.values(), reverse=True)[:10]) / 10 + 1e-9
    return collections.defaultdict(float, {k: v / mean for k, v in values.items()})


def score(q):
    r, df, total = STATE
    i, out = q["page"], []
    hidden = next((m for m in q["members"] if m in r.near[i]), None)
    near = lambda p: r.near[p] - ({hidden} if p == i else {i} if p == hidden else set())
    need = lambda p: r.need[p] - ({hidden} if p == i else {i} if p == hidden else set())
    popular = {p: len(by) for p, by in r.needed_by.items()}
    if hidden:
        popular[hidden] -= i in r.needed_by[hidden]
        popular[i] -= hidden in r.needed_by[i]
    order = r.order
    shared = collections.defaultdict(float)
    for a in sorted(near(i), key=order.get):
        others = near(a)
        for b in others:
            shared[b] += 1 / math.log(2 + len(others))
    alike = sorted(((-s / math.sqrt(1 + len(near(a))), order[a], a) for a, s in shared.items() if a != i))[:20]
    votes = collections.defaultdict(float)
    for s, _, a in alike:
        for b in need(a):
            votes[b] += s / alike[0][0]
    for a in near(i):
        for b in need(a):
            votes[b] += 0.3
    v = scaled({b: x / math.sqrt(5 + popular[b]) for b, x in votes.items()})
    s, p = scaled(shared), scaled({b: math.log1p(n) for b, n in popular.items()})
    for m in q["members"]:
        pages = len(r.pages) - 2
        own = [set(r.text[x]) for x in (i, m)]
        count = lambda w: df[w] - (w in own[0]) - (w in own[1])
        vectors = []
        for x in (i, m):
            c = collections.Counter(r.text[x])
            w = {t: (1 + math.log(f)) * (math.log((pages + 1) / (count(t) + 1)) + 1) for t, f in c.items()}
            size = math.sqrt(sum(y * y for y in w.values())) or 1
            vectors.append({t: y / size for t, y in w.items()})
        text = sum(y * vectors[1].get(t, 0) for t, y in vectors[0].items())
        average, search = (total - len(r.text[i]) - len(r.text[m])) / pages, 0
        for a, b in ((i, m), (m, i)):
            c, best, got = collections.Counter(r.text[b]), 0, 0
            for t in {w for n in r.own[a] for w in words(n) if len(w) > 1}:
                idf = math.log(1 + (pages - count(t) + .5) / (count(t) + .5))
                best += idf
                got += idf * c[t] * 2.2 / (c[t] + 1.2 * (.25 + .75 * len(r.text[b]) / average))
            search += got / best / 2 if best and r.text[b] else 0
        out.append([popular[m], len(near(i) & near(m)), search, text, None, v[m] + s[m] + .3 * p[m]])
    return out


def check_scores(folder):
    questions, key = read(folder + "/questions.jsonl"), read(folder + "/key.jsonl")
    truth = {(k["set"], k["id"]): k["truth"] for k in key}
    theirs = read(folder + "/scores.jsonl")
    rows = [(q, t["scores"]) for q, t in zip(questions, theirs) if q["set"] in ("main", "known_need")]
    with multiprocessing.get_context("fork").Pool(16) as pool:
        mine = pool.map(score, [q for q, _ in rows], chunksize=20)
    wrong = collections.Counter()
    a = collections.defaultdict(lambda: [0, 0, 0])
    for (q, there), here in zip(rows, mine):
        at = q["members"].index(truth[q["set"], q["id"]])
        for m, method in enumerate(("NL", "SN", "KW", "TS", None, "footing")):
            if method is None:
                continue
            wrong[method + " scores differ"] += any(
                abs(x[m] - y[m]) > 1e-9 for x, y in zip(here, there))
            total = a[q["set"], method]
            total[2] += 1
            for side, rows_ in enumerate((here, there)):
                x = [round(row[m], 10) for row in rows_]
                total[side] += sum((x[at] > y) + (x[at] == y) / 2
                                   for n, y in enumerate(x) if n != at) / (len(x) - 1)
    # Only whether A agrees: the values belong to the report.
    for (kind, method), (x, y, n) in a.items():
        wrong[f"A of {method} differs ({kind})"] = int(abs(x - y) / n > 1e-9)
    return wrong


if __name__ == "__main__":
    step, args = sys.argv[1], sys.argv[2:]
    old = Release(args[0], args[1])
    if step == "cases":
        wrong = check_cases(old, Release(args[2]), args[3])
    else:
        old.order = {p: n for n, p in enumerate(old.pages)}
        df = collections.Counter(w for t in old.text.values() for w in set(t))
        STATE = (old, df, sum(map(len, old.text.values())))
        wrong = check_scores(args[2])
    for what, n in wrong.items():
        print(f"{n:6}  {what}")
    print("AGREES" if not any(wrong.values()) else "DIFFERS")
    sys.exit(any(wrong.values()))
