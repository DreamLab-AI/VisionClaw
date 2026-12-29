<div align="center">

# VisionClaw

### Explore a knowledge graph, observe agent activity and review proposed changes

**Rust knowledge services, formal ontology checks, CUDA graph layout and desktop/XR clients.**

[Start](#quick-start) · [Architecture](#how-it-works) · [Visualisation](docs/visualisation/README.md) · [Knowledge workflow](#from-a-corpus-to-a-reviewed-change) · [Codescape](#codescape-is-a-separate-product) · [Status](#working-status) · [Docs](docs/README.md)

</div>

VisionClaw turns an identified Markdown-ontology corpus into a queryable, spatial application. It combines ontology reasoning and governed proposal workflows with GPU graph layout, interactive desktop/XR views and a stream of agent activity. People can inspect the knowledge and the proposed changes; a visualisation is not itself approval.

Use it for ontology exploration, reviewing corpus changes, following agent activity or immersive discussion of a complex domain. The corpus, agent runtime, community review surface and grounding server have separate owners and deployment requirements in the [VisionFlow estate](https://github.com/DreamLab-AI/VisionFlow).

<p align="center">
  <img src="docs/assets/media/2026-10-31-headset-portals.gif" alt="Headset view of the VisionClaw XR client: a knowledge graph inside a spatial volume, with the other volumes visible as portals, under a starfield sky" width="520">
</p>

*Godot 4.8 OpenXR headset session (31 October 2026, ~8× speed) showing enterable spatial volumes, portals ([ADR-2166](docs/adr/ADR-2166-spatial-volumes-can-be-entered-the-others-become-portals.md)) and budgeted visual extras ([ADR-2167](docs/adr/ADR-2167-the-headsets-visual-extras-are-the-allocators-last-budgeted-layer.md)).*

<details>
<summary><strong>Desktop screenshots &amp; immersive walkthrough video</strong></summary>

| Desktop ontology panel | Knowledge graph view |
|---|---|
| ![Desktop ontology panel showing classes, hierarchy and reasoning state](docs/screenshots/2026-09-02-desktop-ontology-panel.jpg) | ![Knowledge graph view showing connected concepts](docs/screenshots/2026-09-02-obsidian-graph-view.jpg) |

https://github.com/user-attachments/assets/ffb75de6-8961-40f7-b73d-847c8ec8bb50

*109-second immersive walkthrough (September 2026, no audio).*

</details>

With optional [Stratum](https://github.com/DreamLab-AI/stratum) packages, members can also follow VisionGraph backlinks in Rune Notes, edit code in a private browser session or inspect an approved Gaussian splat scene in SuperSplat.

## Quick start

Use the host deployment path. The default feature set includes GPU and ontology support, so follow the [deployment guide](docs/how-to/deployment.md) for CUDA, container-runtime and corpus requirements.

```sh
git clone https://github.com/DreamLab-AI/VisionClaw.git
cd VisionClaw
cp env.example .env
# Configure the deployment, corpus source, access policy and required secrets.
./scripts/launch.sh up dev
```

Run the launcher on the machine that owns the checkout and Docker bind paths. An agent container sharing a host Docker socket must use its authorised host-shell path; launching with container-local paths can mount stale or absent sources.

The current default is local corpus input; GitHub sync is optional and off ([ADR-2115](docs/adr/ADR-2115-github-sync-is-optional-and-off.md)). Read [the corpus contract](docs/VAULT-corpus-format.md) and current deployment configuration to select the source and its required credentials. Private authoring data is not supplied by cloning this application.

| Surface | Development address | Prerequisite |
|---|---|---|
| Desktop client | `http://localhost:3001` | Application ready and corpus configured |
| API and WebSockets | `http://localhost:4000/api` | Backend ready and relevant access policy |
| Codescape through dev proxy | `http://localhost:3001/codescape/` | Opt-in Codescape service |

After a pull or merge, `./scripts/launch.sh redeploy dev` republishes build inputs and rebuilds/restarts the backend in place. Use `rebuild dev` for the launcher’s image/dependency workflow. Read the runbook before changing a running stack.

### Code from a laptop

If you already have a Stratum workspace, you can skip the host setup above. Install the matching Stratum CLI, use your node’s HTTPS gate and point the client at your registered member Nostr key (mode `0600`). Keep the key on the laptop and out of the project’s `.env` files.

```sh
export STRATUM_ORIGIN=https://stratum.example
export STRATUM_KEY_FILE="$HOME/.config/stratum/member.nsec"
./scripts/launch.sh workspace-status
./scripts/launch.sh workspace project
```

The first command lists installed services. The second opens or resumes the private tmux session named `project`. The name selects a session, so the operator still needs to mount the checkout. Use `Ctrl-b d` to detach and repeat the command to return. These commands bypass deployment configuration and Docker. Without a local checkout, use `stratum app capabilities` and `stratum attach project` directly.

On the deployment host, `./scripts/launch.sh up dev --with-workspace` attaches after a successful launch instead of following logs. Set `STRATUM_WORKSPACE_SESSION=project` to override `main`.

## How it works

```mermaid
flowchart TB
    NOTES["Authored Markdown corpus"] --> OM["Shared Ontomark producer"]
    OM --> BUNDLE["Identified public and machine projections"]
    BUNDLE --> INGEST["Configured corpus source and admission"]
    INGEST --> STORE["Oxigraph knowledge/ontology store"]
    STORE --> REASON["Whelk classification and validation paths"]
    STORE --> GPU["CUDA graph layout"]
    GPU --> WEB["Desktop browser client"]
    GPU --> XR["Godot OpenXR client"]
    AGENTS["Configured agent activity producers"] --> EVENTS["Authenticated agent-event ingest"]
    EVENTS --> WEB
    EVENTS --> XR
    PROPOSE["Vault proposal and consequence delta"] --> REVIEW["Review and governance workflow"]
    REVIEW --> WRITE["Owning corpus mutation or pull request"]
    WRITE --> NOTES
    SQL["SQLite: settings, proposals and operational state"] --- REVIEW
```

Oxigraph is the canonical triple store; SQLite holds non-triple state by domain. Neo4j is retired. The backend workspace separates contracts, domain types, ontology/protocol/GPU functionality, adapters and actors; extraction is not complete, so the [baseline](docs/BASELINE-architecture.md) remains the guide to effective ownership.

Desktop and Godot XR are **different clients** consuming shared wire contracts. Compatibility of position records reduces duplicated protocol work; it does not establish identical interaction or device acceptance. [GPU/wire ABI](docs/GPU-wire-abi.md), [protocol registry](docs/PROTOCOL-registry.md) and [XR architecture](docs/XR-client.md) define their boundaries.

## From a corpus to a reviewed change

The [vault CLI](crates/vault/src) separates **proposing**, **certifying**, **applying** and **verifying** corpus edits so human reviewers and agents can inspect every semantic consequence before a note changes:

| Command | What it does |
|---|---|
| `vault certify` | Produces an independent RDFS derivation certificate (`rdfs-certificate`) and compares named subclass closure against Whelk |
| `vault propose` | Computes the consequence delta (named conclusions gained or lost) and submits a signed proposal + case ID to the forum |
| `vault apply` | Checks that a valid signed decision stands for that proposal, then writes the page citing both events |
| `vault verify` | Re-checks the cryptographic stamp on the applied note against the decision record |

The current elevation queue is a dedicated ontology workflow governed by [authority chain](docs/IDENTITY-authority-chain.md) and [data authority/erasure](docs/DATA-authority-erasure.md) policies. A development record marked **no human signer** identifies an agent-held key and does not substitute for human approval.

<details>
<summary><strong>Certificates and proposal consequences</strong></summary>

`vault certify` records derivations under the supported RDFS rule table and compares the named subclass closure with Whelk's result. An independent `oo-cert` checker can recheck the certificate. The certificate warrants derivation under that rule table, not factual truth or arbitrary OWL 2 EL entailment.

`vault propose` can attach a consequence delta: named consequences added or lost, examples and a count of blank-node-bearing consequences not compared. A conservative result over the named closure must not be read as proof that every semantic effect was compared.

The 20 October follow-up replaces a private certificate engine with the shared [`rdfs-certificate`](https://github.com/DreamLab-AI/ontomark/tree/main/crates/rdfs-certificate) crate. The [source adapter](crates/vault/src/certificate.rs), [proposal implementation](crates/vault/src/propose.rs) and [ADR-2147](docs/adr/ADR-2147-inferences-carry-a-re-checkable-certificate-and-proposals-carry-a-consequence-delta.md) specify the boundary and dated checker evidence. The client includes consequence display; workflow configuration invokes certification on its applicable build path. Neither fact proves that every served generation has been rechecked or that every deployment runs the new code.

</details>

<details>
<summary><strong>Agent activity, provenance and governance events</strong></summary>

Agent activity enters through `/wss/agent-events` and can be rendered as beams or other transient cues. The position protocol uses the frozen 52-byte V3 record in V5 envelopes; agent actions use the separate `0x23` opcode. See [the binary protocol](docs/reference/binary-protocol.md) and [agent-beam driver](docs/how-to/operations/agent-beams-dev-driver.md).

The Agent Control Surface uses kinds 31400–31405. Response admission depends on the forum's role/delegation policy and the consumer's checks, not a blanket assertion that only one UI or key can ever sign. The application must preserve the effective policy tier and record whether an approved action happened.

Provenance records and their query endpoints make attribution inspectable on implemented paths. Fail-open emission, incomplete receipts and external stores have their own limits; do not infer “every write is durably proven” from a successful mutation response. Read [security profiles](docs/SECURITY-profiles.md) and the [authority documents](docs/IDENTITY-authority-chain.md).

</details>

## Stratum is the agent runtime

[Stratum](https://github.com/DreamLab-AI/stratum) runs the agent workspaces this project uses. This repository pins it as the `stratum-node/` submodule, at release `v0.1.0-alpha.30`, for reference and for checks that read its shipped profiles (`STRATUM_SDK=stratum-node`). Nothing in the build reads it, so a plain clone builds without it. It replaced the `agentbox/` submodule on 23 December 2026; Agentbox is now a private repository.

```sh
git submodule update --init stratum-node
```

## Codescape is a separate product

[Codescape](https://github.com/DreamLab-AI/codescape) visualises source code and collaboration rather than the knowledge corpus. This repository mounts it as the `codescape/` submodule and supplies the host compose/proxy contract. Codescape has its own Cargo workspace, lockfile, data directory, client and acceptance evidence.

Its tested build boundary excludes knowledge stores; its shared estate dependency is the published `visionclaw-wire` record, while CUDA PTX arrives as a runtime artefact. The standalone Codescape checkout may be newer than this repository's pinned submodule; compare revisions when evaluating a feature.

```sh
# From this VisionClaw checkout, on the deployment host:
git submodule update --init codescape
./scripts/launch.sh up dev    # asks which optional sidecars to start; tick Codescape
```

The launcher remembers the choice (`.launch-sidecars`, gitignored) and offers it as the default next time. For a
non-interactive start use `./scripts/launch.sh up dev --sidecars=codescape` (or `--no-prompt` to reuse last time's
choice). The old `CODESCAPE=1` environment switch is gone; the menu and `--sidecars` are the only inputs.

If you keep a Stratum extensions checkout at `stratum/` (it is not part of this repository), select `stratum-extensions` in Codescape to explore its skills, providers, jobs, clients, scripts and sidecars. These directories are mounted read-only. Keep credentials, generated stores and job data outside them. If you override `CODESCAPE_REPO` or `CODESCAPE_PATH_MAP`, update both settings to match the new scene.

The direct client port is loopback-only in the recorded deployment; hook ingest stays on the private container network. Codescape's main-port authentication remains open in its current implementation and `--require-auth` refuses startup. The development proxy is not production authentication. Microphone capture needs a secure browser context. Read [the extraction decision](docs/adr/ADR-2143-codescape-section-separate-workspace-and-port.md) and Codescape's own README before enabling it.

## Agent workspace

Stratum is the agent workspace runtime and is distributed separately; its sources are not part of this repository. With the Stratum CLI installed, `./scripts/launch.sh workspace-status` lists your services and `./scripts/launch.sh workspace NAME` attaches to a session.

[Speech engines](voice-stack/README.md): Pocket for CPU speech synthesis and Nemotron for GPU transcription. Enable either independently.

## Working status

**Source reviewed 21 October 2026 at `e2d4e2cc1`.** Recent commits add the consequence display/certification workflow and shared certificate crate. Source presence, tests at a revision, running services and device acceptance are separate evidence classes.

| Area | Established source/evidence | Boundary |
|---|---|---|
| Ontology and storage | Oxigraph/SQLite application, Whelk and validation paths | Supported reasoning profile and loaded generation determine semantics |
| Corpus compilation | Shared Ontomark ownership; local input and optional GitHub source | No private corpus is bundled; consumers must align generation and projection |
| Certificates | Shared RDFS certificate crate and dated independent-checker run | Named closure/rule scope, not general proof of all consequences |
| Review/elevation | Case queue, rationale checks, recovery and merge polling exist | [ADR-2110](docs/adr/ADR-2110-augmentation-conditions-visionclaw-substrate.md) retains unresolved human-session and task-property acceptance boundaries |
| GPU and XR | Source, historical desktop/OpenXR runs and wire contracts | No fresh GPU, VIVE or Quest acceptance was run for this README |
| Activity | Event ingest and rendering paths | Producer hooks and current image activation are independently configured |
| Gluon attraction | Designed agent-to-target force | Do not confuse the visible beam with an implemented attractive-force edge |

The [work register](docs/TODO-unified.md), [known issues](docs/KNOWN_ISSUES.md) and governing documents contain the detailed outstanding work. Old class/kernel counts, September defect totals and whole-estate memory totals are not current application acceptance evidence.

## Where it sits in VisionFlow

| Sibling | Relationship |
|---|---|
| [VisionFlow](https://github.com/DreamLab-AI/VisionFlow) | Ecosystem canon, compatibility matrix and cross-repo diagrams |
| [Stratum](https://github.com/DreamLab-AI/stratum) (`0.1.0-alpha.31`, submodule pinned at `alpha.30`) | Sovereign multi-tenant agent runtime and coding workspaces (replaced private `agentbox` in December 2026) |
| [Ontomark](https://github.com/DreamLab-AI/ontomark) (`0.17.2`) | Shared Markdown-to-RDF compiler, reasoner and `rdfs-certificate` crate |
| [Codescape](https://github.com/DreamLab-AI/codescape) | Separate 3D code-graph sibling mounted as the `codescape/` submodule, sharing `visionclaw-wire` and CUDA PTX |
| [nostr-rust-forum](https://github.com/DreamLab-AI/nostr-rust-forum) (`1.0.0-beta.29`) | Communication and signed governance event contract (`31400`–`31405`) |
| [Loom](https://github.com/DreamLab-AI/loom) & [knowledgeGraph](https://github.com/DreamLab-AI/knowledgeGraph) | Generation-pinned grounding server and public corpus distribution |
| [solid-pod-rs](https://github.com/DreamLab-AI/solid-pod-rs) (`0.5.0-alpha.30`) | Solid storage, WAC and `did:nostr` pod primitives |

## Documentation, contribution and licence

[Docs hub](docs/README.md) · [Visualisation system](docs/visualisation/README.md) · [System overview](docs/explanation/system-overview.md) · [Vault contract](docs/VAULT-corpus-format.md) · [API](docs/reference/rest-api.md) · [Deployment](docs/how-to/deployment.md) · [Decision ledger](docs/adr/README.md) · [VisionFlow diagrams](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/estate-today/18-visionclaw-visualisation.md)

Read [CONTRIBUTING](docs/CONTRIBUTING.md) and the relevant governing document before changing authority, storage or the frozen wire. Root application code is **AGPL-3.0-only** ([LICENSE](LICENSE)); extracted crates and submodules have their own terms. The in-tree MPL proposal is not the operative root licence. [MAINTAINERS.md](MAINTAINERS.md) records maintainers and upstream credit, including Melvin Carvalho's Solid/JSS lineage.
