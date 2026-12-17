<div align="center">

# VisionClaw

### Explore a knowledge graph, observe agent activity and review proposed changes

**Rust knowledge services, formal ontology checks, CUDA graph layout and desktop/XR clients.**

[Start](#quick-start) · [Architecture](#how-it-works) · [Knowledge workflow](#from-a-corpus-to-a-reviewed-change) · [Codescape](#codescape-is-a-separate-product) · [Status](#working-status) · [Docs](docs/README.md)

</div>

VisionClaw turns an identified Markdown-ontology corpus into a queryable, spatial application. It combines ontology reasoning and governed proposal workflows with GPU graph layout, interactive desktop/XR views and a stream of agent activity. People can inspect the knowledge and the proposed changes; a visualisation is not itself approval.

Use it for ontology exploration, reviewing corpus changes, following agent activity or immersive discussion of a complex domain. The corpus, agent runtime, community review surface and grounding server have separate owners and deployment requirements in the [VisionFlow estate](https://github.com/DreamLab-AI/VisionFlow).

<p align="center">
  <img src="docs/assets/media/2026-10-31-headset-portals.gif" alt="Headset view of the VisionClaw XR client: a knowledge graph inside a spatial volume, with the other volumes visible as portals, under a starfield sky" width="432">
</p>

Headset session from 31 October 2026, sped up about 8× (6 minutes 15 seconds shown in 45). It is one eye from the desktop mirror of the Godot 4.8 OpenXR client, showing the enterable spatial volumes and portals ([ADR-2166](docs/adr/ADR-2166-spatial-volumes-can-be-entered-the-others-become-portals.md)) and the budgeted visual extras ([ADR-2167](docs/adr/ADR-2167-the-headsets-visual-extras-are-the-allocators-last-budgeted-layer.md)). It is a demonstration, not stereo or frame-rate acceptance evidence.

<details>
<summary><strong>Recorded immersive graph walkthrough, September 2026</strong></summary>

https://github.com/user-attachments/assets/ffb75de6-8961-40f7-b73d-847c8ec8bb50

[Local video](docs/assets/media/2026-09-02-immersive-agent-actions.mp4): 109 seconds, no audio. It shows an earlier immersive graph session. It is historical media, not acceptance evidence for today's source, a particular headset model or every agent integration.

</details>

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

If your workspace includes [Rune Notes](stratum/clients/notes/README.md), use `Ctrl-b w` to choose Notes. Press F3 to follow backlinks and F4 to return to today’s private VisionGraph journal. Publishing remains a separate review step.

On the deployment host, `./scripts/launch.sh up dev --with-workspace` attaches after a successful launch instead of following logs. Set `STRATUM_WORKSPACE_SESSION=project` to override `main`. Operators can [prepare a worker and skill store](stratum/README.md#prepare-a-workspace-release) independently of the application.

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

1. Configure a corpus source and load the intended generation/projection. Markdown/frontmatter defines the authored ontology; runtime stores are derived application state.
2. Query or explore the graph. GPU position and graph topology help inspection; layout does not prove a relationship or an assertion is correct.
3. Prepare a change through the supported proposal path. Integrity checks, reasoning and authorisation have different purposes and produce different outcomes.
4. Review the proposed bytes and consequences. The configured broker/forum path carries a signed decision; a permission decision is not a receipt that the mutation was applied.
5. Apply through the owning workflow and observe its receipt or pull-request lifecycle. Merge observation requires the relevant credentials and polling configuration; creating a PR does not mean its contents are already in canon.

The current elevation queue is a specific ontology workflow, not a universal agent-control system. [Insight migration](docs/explanation/insight-migration-loop.md), [authority chain](docs/IDENTITY-authority-chain.md) and [data authority/erasure](docs/DATA-authority-erasure.md) explain how identity, policy and lifecycle constrain it.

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

Select `stratum-extensions` in Codescape to explore this project’s skills, providers, jobs, clients, scripts and sidecars. These directories are mounted read-only. Keep credentials, generated stores and job data outside them. If you override `CODESCAPE_REPO` or `CODESCAPE_PATH_MAP`, update both settings to match the new scene.

The direct client port is loopback-only in the recorded deployment; hook ingest stays on the private container network. Codescape's main-port authentication remains open in its current implementation and `--require-auth` refuses startup. The development proxy is not production authentication. Microphone capture needs a secure browser context. Read [the extraction decision](docs/adr/ADR-2143-codescape-section-separate-workspace-and-port.md) and Codescape's own README before enabling it.

## Optional Stratum extensions

**Local decisions.** Choose Laya for a shared option budget or [OpenJev](stratum/providers/system-one/openjev-engine/README.md) for independent option scoring. [Connect System One](stratum/providers/system-one/README.md#connect-project-services) to use the project’s private model for VisionClaw, Loom and Codescape. The launcher checks the provider before restart. Select Loom or Codescape independently in the development menu. Pod applications still need individual broker grants.

Developers can [inspect a host application](stratum/providers/preview/README.md) through an approved HTTPS origin in a private Stratum browser.

The [standalone catalogue](stratum/README.md#standalone-project-store) builds **117 workflows** without an Agentbox checkout. The [extension guide](stratum/README.md) covers fifteen optional sidecars and scheduled Dream and podcast reviews. Before approving a sidecar, [test it with the project catalogue](stratum/README.md#verify-a-release-on-a-disposable-node). The test checks access for two members and confirms that stopping or withdrawing the service leaves shared skills available. Install and approve each package separately from the normal project launch.

[Self-hosted credentials](stratum/providers/credential-broker/README.md) let members call approved chat and embedding services without putting a bearer token in the workspace. Managed calls require the local broker. For a [coding consultation](stratum/clients/companion/README.md#managed-consultation), review selected lines on the member’s client and approve a single signed request. Operators can [verify and rotate encrypted bindings offline](stratum/providers/credential-broker/README.md#check-grants-and-rotate-offline).

Operators can [serve Bonsai privately](stratum/providers/bonsai/README.md) for short coding replies through an existing model-tools installation. The optional GPU service has no published port.

[Shared team memory](stratum/sidecars/memory-tools/README.md) adds an optional vector notebook with public-key grants for readers, contributors and curators. Operators can [mask sensitive text locally](stratum/providers/privacy/README.md) before storage and embedding. Agentbox remains the default for recall. Team notes stay in a separate database until an explicit cutover decision. Operators can [check recall on isolated copies](stratum/scripts/recall-check/README.md) before any change to the existing service.

**Try the coding tools before rollout.** [Build a workspace with selected clients](stratum/README.md#check-a-coding-workspace-offline) and test session recovery, token accounting, cost estimates and schedule review in a disposable container. Include `--client diagrams --client web-guidance` to render diagrams and check local HTML offline. Add [private model and editorial tools](stratum/README.md#optional-model-tools) with `--weight-space DIR` and `--editorial DIR`. The probe leaves running member sessions alone.

**Blender, QGIS and ComfyUI start independently.** The [private session guide](stratum/providers/model-broker/sessions/README.md) covers software or NVIDIA rendering, private ComfyUI queues, offscreen map processing and access checks. Each installation needs an approved image and its own broker configuration. Existing shared GUI sessions stay running.

| Extension | What the member can do |
|---|---|
| [Print preparation](stratum/clients/slicer/README.md) | Add `--orca "$ORCA_RUNTIME"` to check profiles and generate a local slice for review |
| [Offline CAD](stratum/clients/cad/README.md) | Add `--cad "$WHEEL_DIRECTORY"` to a workspace build for modelling, drawings, load analysis, PCB checks, robotics and CPU rendering |
| [Architecture Studio](stratum/clients/aec/README.md) | Estimate workplace areas from seat counts and validate local furniture schedules |
| [Editorial review](stratum/skills/prose-sanitiser/SKILL.md) | Check drafts, invisible characters and metadata on a private copy |
| [Source review](stratum/skills/security-testing/SKILL.md) | Scan a local snapshot and report rule IDs and locations without printing matched secrets |
| [TerraCraft](stratum/skills/terracraft/SKILL.md) | Build a world archive from local map data and opt into online elevation |
| [Forum testnet services](stratum/providers/forum-games/README.md) | Import and verify producer state, publish mirrors, migrate rate-limited faucets and house seats, and run a private practice coach |
| [Forum backup](stratum/providers/credential-broker/forum.md) | Collect encrypted D1, R2 and KV snapshots with a separate offline recovery key |
| [TopRank](stratum/skills/toprank/SKILL.md) | Rotate through static pages for crawl, metadata and structured data checks, with optional private browser comparisons, mobile Lighthouse trends and broker-collected Search Console reports |
| [Reddit](stratum/skills/reddit/SKILL.md) | Look up terminology locally or read public threads through an approved member application |
| [RuVector catalogue](stratum/skills/ruvector-catalog/SKILL.md) | Find Rust and npm candidates in a local checkout, verify bindings and plan a reversible migration |
| [Model identity](stratum/skills/selvedge/SKILL.md) and [routing experiments](stratum/skills/weight-space-programming/SKILL.md) | Check model files, rehearse reversible edits and compare routing choices on labelled cases |
| [Compute estimates](stratum/clients/compute/README.md) | Calculate planned and metered costs from a local rate card and flag budget overruns |
| [UK document review](stratum/skills/uk-legal/SKILL.md) and [EU AI Act research](stratum/skills/eu-ai-act/SKILL.md) | Check quotations against local documents and request official sources for human review |
| [PDF signatures](stratum/skills/pdf-signing/SKILL.md) | Sign an approved revision with a member-provided identity and check the resulting signature |
| [Animation](stratum/skills/manim/SKILL.md) and [media](stratum/skills/ffmpeg-processing/SKILL.md) | Render explanatory scenes, export chapter clips and verify playback locally |
| [Artwork](stratum/skills/art/SKILL.md) and [books](stratum/skills/book-publishing/SKILL.md) | Prepare illustration proofs and typeset Unicode manuscripts with a checked bibliography |
| [Design search](stratum/clients/uiux/README.md) | Choose type, colours and components locally and save page overrides without replacing project decisions |
| [Web guidance and evidence](stratum/clients/web-guidance/README.md) | Find native browser features, scan frontend code and compare FAQ markup with page text offline |
| [Offline diagrams](stratum/clients/diagrams/README.md) | Render Mermaid locally and verify repository diagrams against the Git revision they describe |
| [Independent diagram review](stratum/clients/sealmap-review/README.md) | Queue changed diagrams and sources, rotate local reviews and preview optional critical and premortem reviews |
| [Planning and benchmarks](stratum/clients/evidence/README.md) | Check decisions against requirements, order dependent tasks and compare measured changes before review |
| [SPARC](stratum/skills/sparc-methodology/SKILL.md) | Follow a feature from specification through tested delivery in one session or across authorised handoffs |
| [Lessons from completed tasks](stratum/skills/expel-lesson-extractor/SKILL.md) | Review advice grounded in observed outcomes and retire it when later evidence conflicts |
| [Verified Python helpers](stratum/skills/voyager-skill-library/SKILL.md) | Keep tested functions in private member memory and retrieve a specific version for review |
| [Candidate comparison](stratum/clients/candidates/README.md) | Score reviewed Python solutions against the same local cases and limit optional model requests |
| [Skill tuning](stratum/clients/tuning/README.md) | Compare a patch and a rewrite on private tasks, then check the selected edit on unseen tasks before adopting it. |
| [Payment routing](stratum/providers/payment/README.md) | Inspect a payment challenge offline and reconcile reserved spending before retrying a paid GET. Settlement is disabled by default. |
| [Google Cloud](stratum/providers/gcloud/README.md) | Verify a private VM, derive a global IAP audience and review selected deployment metadata with an operator. |
| [Sequential workflows](stratum/clients/chain/README.md) | Pass complete results between tools or coding sessions and resume interrupted work from a private checkpoint. |
| [Parallel coordination](stratum/skills/swarm-advanced/SKILL.md) | Reserve independent tasks, review worker results and combine accepted evidence in a private pod |
| [Coding session recovery](stratum/skills/lazy-fetch/SKILL.md) | Resume an interrupted task and check whether earlier validation still covers the working tree |
| [Codex companion](stratum/clients/companion/README.md) | Review selected code excerpts, challenge a design or request a proposed fix through a member’s own Codex login. |
| [Scheduled work](stratum/clients/schedule-review/README.md) | Preview supervised calendars and check a private schedule export for missed work and timing changes before installing recurring or one-off jobs. One-off jobs need source builds of the CLI and controller. |
| [Dream Machine](stratum/skills/dream-machine/SKILL.md) | Nominate a repository on pause, [preapprove one night of source reviews](stratum/scripts/dream-inbox/README.md#preapprove-one-calendar-night) and trace improvements to paired measurements. |
| [Nightly Dream review](stratum/scripts/dream-evidence/README.md#renew-a-night) | The [default and cutover registers start empty](stratum/jobs/dream-roster/README.md#start-empty). Review nominations before enabling scheduling. |
| [Dream pull requests](stratum/scripts/dream-evidence/README.md#prepare-a-draft-pull-request) | Check the measured commit and protected paths, prepare a draft and recover a missing publication receipt. |
| [Dream inbox](stratum/scripts/dream-inbox/README.md) | Track source requests, run an optional [model review](stratum/scripts/dream-inbox/README.md#run-a-bounded-model-review), verify Git excerpts, reconcile signed decisions and [publish one reviewed case](stratum/scripts/dream-inbox/README.md#publish-one-reviewed-case) through the governance signer. |
| [Coding usage](stratum/clients/usage/README.md) | Audit Claude Code and Codex tokens, cache use and tool calls from selected local logs. Review repeated shell actions with session-weighted scores |
| [Workspace maintenance](stratum/clients/maintenance/README.md) | Review idle Cargo builds and quiet Claude teammates before acting on one selected item |
| [Unsloth](stratum/skills/unsloth/SKILL.md) | Train private LoRA or QLoRA adapters and record a GGUF export with Selvedge |
| [PyTorch and CUDA](stratum/providers/lab/README.md) | Prepare training and kernel jobs, then check returned files against the reviewed inputs and operator receipt |
| [CodeAct](stratum/skills/codeact/SKILL.md) | Run successive Python experiments with shared variables in a private kernel |
| [Notebooks](stratum/clients/notebooks/README.md) and [statistics](stratum/clients/statcraft/README.md) | Run a fresh Python kernel or add `--statcraft "$archive"` for offline SPSS analysis |
| [Research publishing](stratum/skills/provenance-tracking/SKILL.md) | Build articles and slides, then check the artefact, claims and retained source snapshots together |
| [Paper Orchestra](stratum/clients/papers/README.md) | Check manuscript evidence, compare drafts and inspect a submission package before handing it to the author |
| [Engineering](stratum/skills/visioncraft/SKILL.md) | Turn [requirements](stratum/skills/prd2build/SKILL.md) into decisions and tests, manage local changes with Jujutsu and check Rust or [WebAssembly graphics](stratum/skills/wasm-js/SKILL.md) |
| [Workspace tools](stratum/clients/workspace-tools/README.md) | Process images locally, summarise pages through the gateway or use a personal Gemini account |
| [Design review](stratum/clients/design-checks/README.md) | Check HTML locally and measure responsive layouts in a private preview |
| [Rune Notes](stratum/clients/notes/README.md) | Open a private VisionGraph journal, follow backlinks and return to today’s draft |
| [Browser coding](stratum/clients/editor/README.md) | Open a private editor for one member over SSH with a fresh password and profile per session |
| [SuperSplat editor](stratum/providers/preview/README.md#private-supersplat-editor) | Open one approved Gaussian splat in a private browser and check the scene before editing |
| [Typed decisions](stratum/skills/system-one/SKILL.md) | Route requests and score evidence using [local inference](stratum/providers/system-one/README.md) or a separate grant for public data |
| [Game development](stratum/skills/game-dev/SKILL.md) | Review game systems, run [Godot checks](stratum/clients/studio/README.md) and prepare a release build |
| [Transcript archive](stratum/skills/youtube-transcript-archiver/SKILL.md) | Resume a podcast backfill, preserve edited notes and review sources across episodes |
| [Podcast evidence](stratum/skills/podcast-knowledge-ingest/SKILL.md) | Check weekly assertions against transcripts and identify topics supported across episodes |
| [UK solar planning](stratum/clients/solar/README.md) | Size a ground-mounted array offline and check shadows, yield and feeder scenarios |
| [QGIS](stratum/skills/qgis/SKILL.md) | Inspect layers, analyse terrain and export maps in a [private QGIS session](stratum/providers/model-broker/qgis/README.md) |
| [Unreal Engine](stratum/providers/unreal/README.md) | Review one editor action at a time, inspect the result and keep a private execution record. |
| [Physics motion](stratum/skills/isaac-sim/SKILL.md) | Compare trajectories offline and bake them into Blender. [Isaac Sim jobs](stratum/providers/isaac-sim/README.md) require separate GPU verification. |
| [Ontology](stratum/clients/ontology/README.md) | Check local concepts and citations, stage changes and optionally [query a reasoned graph](stratum/sidecars/ontology-tools/README.md) |
| [Explainer](stratum/skills/explainer/SKILL.md) | Turn Markdown into an offline handbook and check its claims against source lines |
| [Anatomy](stratum/skills/anatomy/SKILL.md) | Build interactive technical figures and check their geometry, keyboard input and mobile layout |
| [Motion graphics](stratum/clients/motion/README.md) | Render HTML and preview figures through [browser-tools](stratum/providers/model-broker/browser/README.md#enable-rendering). Check for frozen frames and master sound in the workspace |
| [Video production](stratum/clients/video/README.md) | Turn local recordings into a [captioned walkthrough](stratum/skills/codebase-video/SKILL.md), check edits and review the finished cut |
| [Reports and strategy maps](stratum/clients/reports/README.md) | Create editable Wardley maps and verify a typeset report locally |
| [Diagram tools](stratum/clients/diagram-tools/README.md) | Import draw.io or Mermaid and check SVG and animation controls offline |
| [Chrome](stratum/providers/model-broker/browser/README.md) | Inspect pages, diagnose graphics and trace performance in a private profile |
| [Home Assistant](stratum/providers/home-assistant/README.md) | Serve private dashboards from reviewed, read-only tenant directories with optional sensor and model connections. |
| [Speech engines](voice-stack/README.md) | Use Pocket for CPU speech synthesis and Nemotron for GPU transcription. Enable either independently. Open the [Linux or Termux voice panel](stratum/clients/termux/README.md) with Ctrl-g. Existing providers stay external by default. |
| [Blender](stratum/providers/model-broker/blender/README.md) | Check frames and capture the viewport with Python execution disabled |
| [ComfyUI](stratum/sidecars/comfy-tools/README.md) | Inspect a private render queue and submit approved graphs |
| [Mail](stratum/sidecars/mail-tools/README.md) | Request summaries, raw messages or inbox refresh under separate grants |
| [Research](stratum/sidecars/research-tools/README.md) | Search public sources, [look up library documentation](stratum/skills/context7/SKILL.md) and check citations locally |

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

[VisionFlow](https://github.com/DreamLab-AI/VisionFlow) owns the ecosystem map and compatibility records. [Ontomark](https://github.com/DreamLab-AI/ontomark) owns shared compilation; [knowledgeGraph](https://github.com/DreamLab-AI/knowledgeGraph) distributes the public corpus; [Loom](https://github.com/DreamLab-AI/loom) serves grounding. [Agentbox](https://github.com/DreamLab-AI/agentbox) runs agents; [the forum kit](https://github.com/DreamLab-AI/nostr-rust-forum) supplies communication/review contracts; [solid-pod-rs](https://github.com/DreamLab-AI/solid-pod-rs) supplies tier-specific pod primitives. Shared identifiers do not make these one runtime or one licence scope.

## Documentation, contribution and licence

[Docs hub](docs/README.md) · [System overview](docs/explanation/system-overview.md) · [Vault contract](docs/VAULT-corpus-format.md) · [API](docs/reference/rest-api.md) · [Deployment](docs/how-to/deployment.md) · [Decision ledger](docs/adr/README.md)

Read [CONTRIBUTING](docs/CONTRIBUTING.md) and the relevant governing document before changing authority, storage or the frozen wire. Root application code is **AGPL-3.0-only** ([LICENSE](LICENSE)); extracted crates and submodules have their own terms. The in-tree MPL proposal is not the operative root licence. [MAINTAINERS.md](MAINTAINERS.md) records maintainers and upstream credit, including Melvin Carvalho's Solid/JSS lineage.
