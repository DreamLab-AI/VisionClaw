---
type: Note
status: draft
page_resource: urn:visionflow:page:reference-syntax
visibility: public
public: true
see-also: '[[Private Diary?]]'
aside: "also [[Tidewell.html]] and [[Hidden\tPrototype]] here"
generated: { by: did:nostr:b41654017f6850b13857d19d8ae0e3f88f1365600cab0321e8101c9e92682f7a, at: '2026-12-01T00:00:00Z' }
---
Every way a public page can write a reference, each aimed at a private page.

A fenced block in a quotation, which Quartz's comment pass does not see as code:

> %%
> ```
> %%
> Quartz deletes the comment, so this line is prose on the site: [[Private Diary]].
> ```

```x``` is a paragraph, not a fence: [[Private Diary]] after it is still a link.

After that line: [a link](Private%20Diary.md), <urn:visionflow:page:private-diary> and [[Tidewell]].

A split link [one
two](Hidden%20Prototype.md) and one whose destination is on the next line [three](
Hidden%20Prototype.md).

Reference links [by r][r], [by q][q], [by s][s] and [by t][t].

[r]:
    Hidden%20Prototype.md

> [q]: Private%20Diary.md

- [s]: Tidewell.md

[t]: <Private%20Diary.md> "a title"

HTML: <a href=Hidden%20Prototype.md>unquoted</a>, <a href = "Private%20Diary.md">spaced</a>,
<A HREF='Tidewell.md'>upper case</A> and <svg><use xlink:href="Private%20Diary.md"/></svg>.

<div>
<img src="x.png" srcset="small.png 1x, Hidden%20Prototype.md 2x">
<video poster="Tidewell.md"></video><object data="Private%20Diary.md"></object>
<form action="Hidden%20Prototype.md"></form><blockquote cite="Tidewell.md">quoted</blockquote>
<a
href="Private%20Diary.md">split tag</a>
</div>

Path-qualified: [[knowledge/Hidden Prototype]] and [[../working/Private Diary]].

Anchors: [[Tidewell#Heading]] and [[Tidewell#^block-id]]; an alias: [[Shadow Model]]; an embed: ![[Hidden Prototype]]; an image: ![a picture](Private%20Diary.md).

A label that is a spelling of the name: [[Hidden Prototype|HiddenPrototype]] and [[Private Diary|private-diary]].

IRIs not at a token start: **urn:ngm:class:hidden-prototype**, _urn:ngm:class:tidewell_, id=urn:ngm:class:ai, https://example.org/?ref=urn:ngm:class:hidden-prototype, urn:visionflow:page:private-diary—then prose, URN:NGM:class:tidewell and urn%3Angm%3Aclass%3Ahidden-prototype.

An Obsidian URL: [open it](obsidian://open?vault=estate&file=working%2FPrivate%20Diary).

| Column | Link |
|---|---|
| table | [[Private Diary|in a table]] and [link](Tidewell.md) |

> [!note] A callout naming [[Tidewell]]
> and [[Hidden Prototype]] in its body.

A footnote.[^one]

[^one]: Its text links [[Private Diary]].

Invisible characters in a target: [[Private​ Diary]], [[Hidden﻿Prototype]], [[⁦Tidewell⁩]] and [words](Private%E2%80%8B%20Diary.md).

Each of these once rendered as a live link on the site before it.

Math splits a code span: $`$ [[Tidewell]] $`$, and a math block holds a fence line:

$$
```
$$
[[Hidden Prototype]] and [after math](Private%20Diary.md)
$$
```
$$

Quartz's anchor rewrite drops a backtick: [[Open Note#`|anchor]] [[Private Diary]] `end`, and over two lines [[Open Note#`|anchor]] [[Tidewell]]
`end`.

The site's slugifier: [[Hidden	Prototype]] (a tab), [[Hidden
Prototype]] (a line break), [[Hidden Prototype]] (a no-break space), [[Private Diary?]], [[Private Diary.html]], [[Tidewell.MD]] and [a page path](../working/Private%20Diary.html).

A retired page (`ontology/retired-pages.yaml`): [[Old Prototype]], [[prototype zero|a neutral label]], ![[Old Prototype]], [x](Old%20Prototype.md) and <urn:ngm:class:old-prototype>; a page IRI no page holds: urn:visionflow:page:long-gone.

Code is authored text and is left as written, except that a wikilink to a private page is removed wherever it is written (readers disagree about where code ends): `[[Tidewell]]` in a span, `[x](<Private Diary.md>)` as text, and

```
[[Hidden Prototype]] in a closed block, beside [x](<Hidden Prototype.md>) as text
```

A fence left open to the end of the page is read as prose:

```
[[Tidewell]]
