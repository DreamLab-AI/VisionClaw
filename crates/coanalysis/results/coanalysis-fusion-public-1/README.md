# The test of fused lists on a public corpus: how to rebuild and rerun it

Rules: [`PROTOCOL-FUSION-PUBLIC.md`](../../PROTOCOL-FUSION-PUBLIC.md). Selection rule: [`CORPUS-RULE.md`](CORPUS-RULE.md).

| File | What it is |
|---|---|
| `fusion-report.md`, `.json` | the report, made by the kit |
| `fusion-further-counts.md`, `.json` | every list's finds as exact counts, and the split by how many places named the other article |
| `links.jsonl.gz` | each hidden link, its round and the lists that found it |
| `fusion-freeze.json`, `fusion-runs.jsonl` | the freeze and the log of the one run |
| `manifest.tsv.gz` | each article: title, page id, **revision id**, time, SHA-1 of its wikitext, domain, and the category and depth that reached it |
| `redirects.tsv.gz` | the redirects that links in these articles use |
| `corpus.py` | fetch and convert |

`corpus.py` is Python with the standard library only. It is thin glue between a web API and a folder of Markdown; the scoring is all in the Rust kit.

## From a clean clone

You need git, Python 3.11 or newer and the Rust toolchain named in `fusion-freeze.json`. From the root of the repository:

```sh
cd crates/coanalysis
R=results/coanalysis-fusion-public-1
W=/some/empty/folder            # outside the clone

python3 $R/corpus.py fetch --cache $W/raw                   # the revisions in the manifest, checked by SHA-1
python3 $R/corpus.py vault --cache $W/raw --out $W/vault    # the Markdown vault

cargo build --release --example fusion_public
F=${CARGO_TARGET_DIR:-target}/release/examples/fusion_public
$F sizes --vault $W/vault       # "snapshot" must be the one in fusion-freeze.json

mkdir $W/again
$F freeze  --vault $W/vault --results $W/again --rules-commit @COMMIT@
$F prepare --vault $W/vault --results $W/again --private $W/private
$F score   --vault $W/vault --results $W/again --private $W/private
diff $W/again/fusion-report.json $R/fusion-report.json
```

The commit is the one that fixed the rules; the seed comes from it and from the digest of the kit's code, so the same links are
hidden. Later changes of the kit change that digest and with it the seed: to get the same report, build at commit `@FINAL@`. With another
compiler or maths library the freeze names them and may differ in those lines, and the last digits of a score could too.

`corpus.py select` is how the manifest was first made. Run again it would give another sample, as categories change.

@TIMES@

## Licence

The articles are the work of Wikipedia's contributors, under [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/). Their text is
not in this repository. Each is at `https://en.wikipedia.org/w/index.php?oldid=<revision id>`, with its authors in the history of the page.
The manifest and the list of redirects are taken from Wikipedia and are given under the same licence.
