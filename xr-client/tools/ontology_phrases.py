"""Convert public-page output of the single-node chooser into a local XR snapshot.

Usage: python3 ontology_phrases.py chooser.json chosen.tsv > phrases.json
Only use the public ontology corpus. Do not ship the snapshot with the client.
"""
import csv
import json
import re
import sys
import textwrap


def slug(title):
    return re.sub("[^a-z0-9]+", "-", title.lower()).strip("-")


def captions(rows, threshold, columns=32):
    result = {}
    seen = set()
    for row in rows:
        if len(row) != 14 or row[1] != "chooser":
            continue
        key = slug(row[11])
        if key in seen:
            # Two source pages can share the same normalised label.
            result.pop(key, None)
            continue
        seen.add(key)
        phrase, source = row[8].strip(), row[12].strip()
        if (not key or not phrase or not source or row[7] == row[10]
                or slug(source) == key or slug(phrase) == key
                or not threshold <= float(row[13]) <= 1):
            continue
        lines = textwrap.wrap(phrase, columns, break_long_words=False)
        if any(len(line) > columns for line in lines):
            continue
        result[key] = "\n".join(lines + textwrap.wrap("— " + source, columns))
    return result


if __name__ == "__main__":
    with open(sys.argv[1], encoding="utf8") as model:
        threshold = json.load(model)["half"]
    with open(sys.argv[2], encoding="utf8") as pairs:
        rows = csv.reader(pairs, delimiter="\t", quoting=csv.QUOTE_NONE)
        json.dump(captions(rows, threshold), sys.stdout, ensure_ascii=False)
