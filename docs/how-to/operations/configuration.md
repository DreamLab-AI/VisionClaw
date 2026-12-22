---
title: Configuration Guide
description: Where VisionClaw settings live, and the vault and Nostr bridge settings
category: how-to
tags:
  - tutorial
  - api
  - api
  - docker
  - backend
updated-date: 2025-12-18
difficulty-level: intermediate
---


# Configuration Guide

Settings live in environment files:

| File | Use |
|------|-----|
| `env.example` | Template for development. Copy it to `.env`. |
| `env.production.template` | Template for the separate production file, passed to Compose through `ENV_FILE`. |

```bash
cp env.example .env
./scripts/launch.sh up dev
```

Variable names use underscores. The [configuration reference](../../reference/configuration.md) lists variables and their defaults. For production see the [deployment guide](../deployment.md); for roles, anonymous reads and the development bypass see [security profiles](../../SECURITY-profiles.md).

## Knowledge Graph Integration

Configure for vault and GitHub integration:

```bash
# Vault corpus source (ADR-2114 / ADR-2115: local by default, GitHub optional)
CORPUS_SOURCE=local
VAULT_ROOT=/vault/visionGraph
VAULT_BASE_PATHS=knowledge,working
```

Set up graph-specific visualisation in `data/settings.yaml`. The graph key is `knowledge`
(`GraphsSettings::knowledge`, `crates/visionclaw-domain/src/config/visualisation.rs`;
[ADR-2041](../../adr/ADR-2041-graph-settings-key-knowledge.md)). The former `logseq` key is
rejected like any other unknown key since
[ADR-2115](../../adr/ADR-2115-github-sync-is-optional-and-off.md) retired the read alias:
```yaml
visualisation:
  graphs:
    knowledge:
      physics:
        enabled: true
        spring-strength: 0.005
        repulsion-strength: 50.0
        damping: 0.9
        max-velocity: 1.0
        iterations: 200
      
      nodes:
        base-colour: '#a06522'
        node-size: 1.8
        enable-hologram: true
      
      labels:
        enable-labels: true
        show-metadata: true
        desktop-font-size: 1.2
```

## Nostr Bead Provenance

VisionClaw no longer publishes bead events. The briefing workflow that signed them
(kind 30001) was deleted on 21 December 2026
([ADR-2085](../../adr/ADR-2085-briefing-workflow-server-route-gap.md)). The bridge below
still forwards kind 30001 events that another service puts on the source relay.

VisionClaw mints its own signing key; never copy one from another service.
Mint it inside the container, onto the persistent `visionclaw-data` volume:

```bash
docker exec visionclaw_container sh -c 'umask 077 && mkdir -p /app/data/keys && \
  /app/target/dev-runtime/visionclaw-server mint-nostr-key --out /app/data/keys/k_broker.key'
```

(On the production image the binary is `/app/visionclaw-server` and the container
is `visionclaw_prod_container`.) The command writes the hex secret to a new file
at mode 0600, refuses to overwrite an existing file, and prints only two lines:
the x-only public key in hex and its `did:nostr:<hex>`. The secret is never
printed. Register that public key in the forum relay's `agent_registry`.

```bash
# Governance / ACSP panel signing key (kinds 31400-31405, decision projection,
# voice mandates). A key FILE wins over any inline key; see the reference.
ACSP_PANEL_NOSTR_KEY_FILE=/app/data/keys/k_broker.key

# Bead-provenance bridge key (64-char hex), read inline only by
# nostr_bridge.rs. Also the last-resort fallback for
# the panel key when no key file and no ACSP_PANEL_NOSTR_PRIVKEY is set.
VISIONCLAW_NOSTR_PRIVKEY=<64-char hex secret key>

# Source relay the bridge reads from (default shown)
NOSTR_RELAY_URL=ws://localhost:7000

# DreamLab forum relay for NIP-29 group messages (bridge re-publishes here)
FORUM_RELAY_URL=wss://forum.dreamlab.ai/relay
```

Bridge bot public key (for forum relay whitelist):
```
eb47d8a792a4709329270a9f85f012326c61867a913791dc5f89dc7a0a760754
```

## Bridge Reconnection

The [`NostrBridge`](../../../src/services/nostr_bridge.rs) uses exponential backoff when
the source relay connection drops:

| Attempt | Delay | Notes |
|---------|-------|-------|
| 1 | 5s | Initial reconnect |
| 2 | 10s | |
| 3 | 20s | |
| 4 | 40s | |
| 5 | 80s | |
| 6 | 160s | |
| 7+ | 300s | Maximum cap |

If a reconnection succeeds and remains healthy for > 60 seconds, the backoff resets to 5s.
Monitor bridge health via `BridgeHealth::is_connected()` and `BridgeHealth::last_event_age_secs()`.

This key must be added to the forum relay's D1 allowlist before the bridge can publish.

## Related Topics

- [Configuration reference](../../reference/configuration.md)
- [Deployment Guide](../deployment.md) - Production deployment strategies
