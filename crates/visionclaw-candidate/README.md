# visionclaw-candidate

The one definition of a co-analysis **candidate** for the VisionClaw server, the offline runs and the Quest XR client.
A candidate is a question about what the graph may be missing, never a fact. The decisions are in ADR-2275 and
ADR-2279 to ADR-2282 (`docs/adr/`).

It holds:

- the five kinds, the verdicts and every other code, each with one English wording;
- the question and the bytes that identify it;
- the evidence: places and digests, no text;
- the bundle that an offline run writes;
- the blind reply, the revealed reply and the list, with the published keys of the blind one;
- the body of a verdict, why it or another request is refused, and the draft of a proposal;
- the label of synthetic data.

It has the MIT licence, because the headset client links it, and depends only on `serde`, `serde_json`, `sha2` and
`thiserror`. It does not mint identifiers, read files or use the network.

## The hashed bytes

The bytes `visionclaw-candidate-v1`, without a length, then fields. A field is the number of its bytes as four bytes,
the highest first, and then its UTF-8 bytes.

| Field | Content |
|---|---|
| kind | `conflicting-evidence`, `missing-step`, `missing-link`, `unexpected-link` or `open-chain` |
| number of pages | Decimal digits, such as `2` |
| pages | One field each, in the order of ADR-2280 |
| subject | See below |

| Subject | Fields |
|---|---|
| A relation | Its declared name, or `unstated` |
| A claim that is a relation | `relation`, subject, name of the relation, object |
| A claim in words | `text`, then the 64 hexadecimal digits of the digest of the normalised words |

- **Order.** By bytes. The ends of a relation keep its direction. If it has none, or is `unstated`, the end that sorts
  first comes first, and so do subject and object of such a claim. A page in the middle stays there.
- **Pages** are hashed as they are, without Unicode normalisation.
- **Words of a claim** are put into NFC by the caller, then into lower case, then each run of white space becomes one
  space, with none at the ends.
- **`unstated`** is allowed for a missing link and an open chain only. A recorded or claimed relation has a name; a
  plain wikilink is `explicit_link`.
- **Symmetric relations** are `contrasts-with`, `disjoint-with`, `related-to` and `same-as`
  (`SYMMETRIC_RELATIONS`); every other name is directed. The corpus vocabulary marks none, since OWL 2 EL has no
  symmetric property. A new question, and so a bundle, with a relation marked otherwise is refused. A written question
  says itself whether its relation is symmetric, and is read by that: what was stored before the list changed stays
  readable.
- Whether a relation is symmetric is not hashed. Generation and method are not either.

The identifier is `urn:visionclaw:candidate:sha256-12-` and the first 12 hexadecimal digits of the SHA-256.

## The fixed vectors

`tests/candidate-vectors.json` at the root of the repository is read by the tests here and in `visionclaw-domain`. Its
digests do not come from this code. For each vector the bytes were written by hand as a `printf` format, with every
length in octal, and hashed with GNU `sha256sum`. To repeat that for one of them:

```sh
printf 'visionclaw-candidate-v1\0\0\0\014missing-link\0\0\0\0012\0\0\0\002ab\0\0\0\001c\0\0\0\010requires' | sha256sum
# 78088431ef2d731a80bc3925f77c0ef6eec9e781fe127b7fac4881f10fe06a25
```

And for all of them, from the root of the repository, with bash:

```sh
f=tests/candidate-vectors.json
for i in $(seq 0 $(($(jq '.vectors | length' $f) - 1))); do
  got=$(printf "$(jq -r ".vectors[$i].printf" $f)" | sha256sum | cut -d' ' -f1)
  [ "$got" = "$(jq -r ".vectors[$i].sha256" $f)" ] || echo "vector $i differs"
done
```

## The bundle

`{"digest": …, "content": {"schema": 1, "run": …, "pages": […], "candidates": […]}}`. The digest is the SHA-256 of the
text of `content` as it stands in the file. **Pass the file on byte for byte**: a program that parses it and writes it
again breaks the digest. `pages` has the digest of exactly the pages that the candidates name. There are no identifiers
in a bundle; the server mints them when it loads one.

## Reading

Unknown fields are ignored. An unknown kind, verdict or other code is refused with an error that names it; in a bundle
it is told by its line and column alone. Errors never name a page.

`tests/candidate-replies.json` at the root of the repository has an example of every reply and refusal, written from
these types; `tests/reply_fixture.rs` fails when it is out of date and says how to write it again. The desktop reads it
in its tests.
