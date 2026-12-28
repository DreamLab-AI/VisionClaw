---
title: Bring up a clean machine
description: A Stratum node, then VisionClaw's production profile, written from the scripts and compose file as they stand
category: how-to
diataxis: how-to
tags:
  - operations
  - deployment
updated-date: 2026-12-28
---

# Bring up a clean machine

This starts a [Stratum](https://github.com/DreamLab-AI/stratum) node and then VisionClaw's
production profile on a host that has neither.

**How far this has been tried.** The VisionClaw steps were written by reading
`scripts/launch.sh`, `docker-compose.unified.yml`, `Dockerfile.production`,
`scripts/production-startup.sh`, `env.production.template` and the start-up checks. They have
not been run on a clean machine. Each step is marked **not tried** until somebody has run it and
says so here. The Stratum steps are that repository's own quick start, which records a run on a
real host; they were not run again for this page.

## What the host needs

- Linux with cgroup v2 and systemd, and root once.
- Docker with Compose, `git`, `jq` and [`age`](https://age-encryption.org) 1.3 or later.
- For VisionClaw: an NVIDIA card, its driver and `nvidia-container-toolkit`. The compose service
  uses `runtime: nvidia`.
- The compute architecture of the card (`CUDA_ARCH`, for example `86` or `89`), which the GPU
  kernels are compiled for.

## 1. A Stratum node

Follow `docs/guides/quick-start.md` of the Stratum repository: prepare the host, start the node,
get the client, claim it, name it and start the runner. VisionClaw pins the commit it was last
checked against as the submodule `stratum-node`:

```sh
git clone https://github.com/DreamLab-AI/VisionClaw && cd VisionClaw
git submodule update --init stratum-node
```

`git -C stratum-node log -1` shows that commit; the guide is in that directory. **Not tried** from
this clone.

The node is ready when `stratum status` says `ready`. VisionClaw's production profile does not
call it in order to start. Decisions taken by a local model
(`STRATUM_DECISIONS=local` or `openjev`) do need its private decision network, and
`launch.sh` refuses `up` until that stack is healthy. Leave the variable unset for the first start.

## 2. VisionClaw, production profile

Run these in the VisionClaw checkout. All are **not tried**.

### 2.1 What compose expects to exist

The compose file declares a network and a volume as external, and nothing creates them:

```sh
docker network create visionclaw_network
# /srv/estate is a host directory with visionGraph/ inside it.
docker volume create --driver local \
  --opt type=none --opt o=bind --opt device=/srv/estate \
  multi-agent-docker_workspace
```

The production service does not mount that volume; it has to exist because the compose file
names it. The development service reads its corpus from it, so make it the bind shown and never
a bare `docker volume create`, which gives an empty corpus
([Local corpus source](corpus-source-local.md)). If the volume already exists, leave it.

### 2.2 The environment file

```sh
cp env.production.template .env.prod
chmod 600 .env.prod
```

`launch.sh` refuses `up` without the file, and refuses it if it defines `SETTINGS_AUTH_BYPASS`,
`ALLOW_INSECURE_DEFAULTS`, `VISIONCLAW_DEV_MODE` or `DEV_AUTH_LOOPBACK`, even as `false`. It also
refuses `up` and `restart` unless `VISIONCLAW_SECURITY_PROFILE` names a known profile.

Set these. The template carries the `multi-user-locked` profile with an empty owner key: fill the
key in, or change the profile and its flags together. A release build exits at start if they disagree.

| Setting | Value |
|---|---|
| `MANAGEMENT_API_KEY`, `VISIONCLAW_AGENT_KEY`, `SOLID_PROXY_SECRET_KEY` | new secrets, each its own (`openssl rand -hex 32`) |
| `VISIONCLAW_INGRESS` | `lan` or `tunnel` (ADR-2119); empty means `tunnel` |
| `CLOUDFLARE_TUNNEL_TOKEN` | for `tunnel` |
| `CORS_ALLOWED_ORIGINS` | for `lan`, the address people open, for example `http://<host>:3001`; the compose default names another site |
| `VISIONCLAW_PUBLIC_ORIGINS` | the same address; signed requests are compared with it |
| `CUDA_ARCH` | the card's |
| `VISIONCLAW_SECURITY_PROFILE` | `demo-open`, `single-tenant` or `multi-user-locked` |
| `APP_ENV` | `production`; every profile pins it |
| the profile's flags | the whole column of [Named validated profiles](../../SECURITY-profiles.md#named-validated-profiles) |

For `multi-user-locked`:

```sh
VISIONCLAW_SECURITY_PROFILE=multi-user-locked
APP_ENV=production
RBAC_PUBLIC_READS=0
RBAC_ALLOW_OWNERLESS=0
RBAC_OWNER_PUBKEY=<the owner's public key, 64 hex characters>
RBAC_DEFAULT_ROLE=viewer
PUBKEY_VISIBILITY_FILTER=1
```

### 2.3 The corpus

The production service mounts no vault, so it reads the corpus from GitHub. The server needs
`PRIVATE_REPO_GITHUB_PAT`, `GITHUB_OWNER`, `GITHUB_REPO` and `GITHUB_BASE_PATH`. The server does not
read `GITHUB_TOKEN`.
To mount a local vault instead, see [Corpus ingest](corpus-source-local.md); that needs a change
to the compose file.

### 2.4 Build and start

```sh
./scripts/launch.sh build prod
./scripts/launch.sh up prod
```

The build compiles the GPU kernels, the server and the client inside the image and takes a long
while. `up` starts `cloudflared` only when the ingress is `tunnel`.

### 2.5 Check

```sh
./scripts/launch.sh status prod
curl -fsS http://localhost:3001/readyz
./scripts/launch.sh logs prod
```

The log has one `security profile OK` line naming the profile. A refused start prints
`FATAL: security profile violation: ...` for each setting that does not agree, and exits with
status 2 before any store is opened.

Sign in at the address with the owner's key. The graph fills after the first sync.

## 3. Before anybody relies on it

- Set up backups: `scripts/backup-sqlite.sh` and `scripts/backup-secrets.sh`, and read
  [Maintenance](maintenance.md). **Not tried** on a clean machine. The zip that
  `backup-secrets.sh` writes is **not encrypted**: encrypt it before it leaves the machine.
- Keep `.env.prod` and the Stratum `age` identity somewhere other than this machine.
