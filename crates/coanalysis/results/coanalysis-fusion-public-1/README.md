# The test of fused lists on a public corpus: how to rebuild and rerun it

Rules: [`PROTOCOL-FUSION-PUBLIC.md`](../../PROTOCOL-FUSION-PUBLIC.md). Selection rule: [`CORPUS-RULE.md`](CORPUS-RULE.md).

**Outcome: undecided** by the table in section 5 of the rules. The fused list SN+KW ordered balanced pairs better than both its parts
(`A` 0.746 against 0.717 for SN and 0.682 for KW), and it found fewer hidden links than SN in 20 rounds of 1,000 places: 447 against 494, of 16,286. But that is 0.91
times as many with a 95% interval of 0.77 to 1.07, so the loss is not clear of chance, and the label is "no gain shown". The clear loss on the
private corpus (0.75, 0.65 to 0.86) was not reproduced, and it is not ruled out that a smaller one exists. Every hidden link here lost text, so the split by lost text says nothing.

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
$F freeze  --vault $W/vault --results $W/again --rules-commit 56771c85855dbe057a18697fb5f6358436292f15
$F prepare --vault $W/vault --results $W/again --private $W/private
$F score   --vault $W/vault --results $W/again --private $W/private
diff $W/again/fusion-report.json $R/fusion-report.json
```

The commit is the one that fixed the rules; the seed comes from it and from the digest of the kit's code, so the same links are
hidden. Later changes of the kit change that digest and with it the seed: to get the same report, build at commit `7244588d0b352bc897e1bfba7a33539095ca47da`. With another
compiler or maths library the freeze names them and may differ in those lines, and the last digits of a score could too.

`corpus.py select` is how the manifest was first made. Run again it would give another sample, as categories change.

**How long it takes.** Fetching is the slow part: the API let this client, which names no contact, make about 10 requests a minute. The texts are 240
requests or more, as the API splits large answers, so allow an hour. All of it takes about half a gigabyte of disk. Writing the vault took 16 seconds. On a machine with 72
hardware threads `prepare` took about three minutes and `score` about twelve; with fewer it is longer in proportion.

**What was checked of this.** From a clean clone at that commit the vault, the freeze and the draw of the hidden links came out the same, byte for byte. For that the
fetched texts were used again; 750 revisions were fetched afresh by their ids and were the same. `score` was not run a second time, as the rules
allow one run.

## Licence

The articles are the work of Wikipedia's contributors, under [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/). Their text is
not in this repository. Each is at `https://en.wikipedia.org/w/index.php?oldid=<revision id>`, with its authors in the history of the page.
The manifest and the list of redirects are taken from Wikipedia and are given under the same licence.
