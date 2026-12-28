---
title: Corpus ingest from the local vault
description: How VisionClaw ingests the sovereign corpus from the mounted vault volume, and how to switch back to GitHub
category: how-to
diataxis: how-to
tags:
  - operations
  - corpus
  - ingest
updated-date: 2026-12-28
---

# Corpus ingest from the local vault

VisionClaw ingests the knowledge corpus through the `CorpusSource` port
(ADR-2114). The default source is the **local vault** mounted into the
container; GitHub is a second implementation, off by default (ADR-2115).

## How the mount works

`docker-compose.unified.yml` mounts the external volume `multi-agent-docker_workspace`
read-only at `/vault`, and ingest reads `VAULT_ROOT`, `/vault/visionGraph`. So the volume has
to hold your checkout of the vault as `visionGraph/` at its root. The name is that of the
workspace volume of Agentbox, retired on 19 December 2026.

**Do not run a bare `docker volume create` to get past a failed start.** A new volume is an
empty corpus, and the server then starts with nothing to read.

On a host that does not have the volume, make it a view of the host directory that holds the
checkout:

```bash
# /srv/estate is a host directory with visionGraph/ inside it.
docker volume create --driver local \
  --opt type=none --opt o=bind --opt device=/srv/estate \
  multi-agent-docker_workspace
```

The device path is resolved on the **host**, so it is the same whether the stack is brought up
from the host or from a container that shares the host's Docker.

Ingest then walks `${VAULT_ROOT}/knowledge` and `${VAULT_ROOT}/working` — the
two vault roots, where the pages sit (the flat Obsidian layout; the Logseq-era
`pages/` folder is gone). The Obsidian furniture beside the pages —
`templates/`, `bases/`, `assets/`, `journals/` — plus `.obsidian/`, `.trash/`,
`_misc`, `bak/`, dot-files and anything that is not `.md` are skipped at
listing time. A page's identity is its path relative to the base
(`working/field-notes/x.md` ⇒ `field-notes/x`). The incremental
filter keys on `mtime:size` per page instead of a blob SHA; an untouched vault
re-syncs nothing.

Read-only is deliberate: the ingest path never writes to the corpus. Corpus
writes go through the `vault` CLI, not through the server.

## Verifying

```bash
docker compose exec visionclaw ls /vault/visionGraph/knowledge | head
docker compose logs visionclaw | grep 'Corpus source:'
# → Corpus source: local corpus at /vault/visionGraph (sources: knowledge, working)
```

`GET /api/ontology/classes` after the first sync reports the ingested class
count.

## Switching back to GitHub

Set the source explicitly and supply credentials:

```bash
CORPUS_SOURCE=github
PRIVATE_REPO_GITHUB_PAT=<token>
GITHUB_OWNER=<owner>
GITHUB_REPO=<repo>
GITHUB_BASE_PATHS=knowledge,working
```

With `CORPUS_SOURCE=local` (or unset with `VAULT_ROOT` present) none of the
GitHub variables are read, and the server boots without them.

## Changing source forces a full re-sync

The sync database records the source identity (`kind:location:base_paths`) under
`corpus_source_identity`. When it changes, stale data is cleared and the next
sync is a full one — a store built from GitHub is never topped up incrementally
from the vault, or vice versa.

A store built **before** ADR-2114 carries no identity record, so the first local
sync after the upgrade looks like a first run. Force the rebuild once:

```bash
FORCE_FULL_SYNC=1 docker compose up -d visionclaw
# or, without a restart:
curl -X POST 'http://localhost:4000/api/admin/sync?force_full=true'
```

## The CLI

`sync_corpus` (formerly `sync_github`) runs one sync against the configured
source and prints the statistics:

```bash
cargo run --bin sync_corpus
```

`load_ontology` reads the same source for a one-shot OntologyBlock load; it takes
an optional vault-root argument that overrides `VAULT_ROOT`.

Run it once after an upgrade to the version that records links (ADR-2040). A store
filled before that does not know which links its class IRIs were made of. Until
then a relation is judged by the names of private pages and of folders alone,
which hides some relations to other pages and does not tell of every link that
it leads to a private one.
