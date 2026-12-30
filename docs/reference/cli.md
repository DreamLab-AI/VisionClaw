---
title: CLI Reference
description: Cargo, launcher, and Docker Compose commands for building, testing, and running VisionClaw.
---

# CLI Reference

> [VisionClaw Docs](../README.md) · [Reference](README.md)

Exhaustive command reference for the three tools you use to build and operate
VisionClaw: the Rust toolchain (`cargo`), the unified launcher
(`./scripts/launch.sh`), and Docker Compose
(`docker compose -f docker-compose.unified.yml`). The launcher is the canonical
entry point — it wraps Compose, detects the GPU and Docker-in-Docker host paths,
selects Cargo features, and chooses the fast incremental path over a full
rebuild. Reach for raw `cargo` and `docker compose` for development, debugging,
and CI.

The backend package is `visionclaw-server` (a `cdylib` + `rlib`). It sits at the
root of a Cargo workspace of 19 members: the root package and 18 crates. Touching one domain type recompiles only that crate plus the
linker, not the whole server.

---

## Cargo

### Build

```bash
# Default features: gpu, ontology, persistence-oxigraph, solid-pod-embed
cargo build

# Optimised release binary
cargo build --release

# Build a single workspace crate
cargo build -p visionclaw-gpu

# Build the independently-compilable contracts crate from a fresh checkout
cargo build --manifest-path crates/visionclaw-contracts/Cargo.toml
```

### Commands of the server binary

`visionclaw-server` starts the server unless its first argument is one of these. Any other first
argument that does not begin with `-` is refused, so a mistyped command starts nothing.

| Command | Does |
|---|---|
| `mint-nostr-key --out <path>` | Makes the service's own signing key |
| `fold-respelt-keys [--apply]` | Finds records kept under another spelling of their owner's key |
| `root-access-rule [--apply]` | Shows the access rule at the root of the pod store, and removes it |

The last two only print what they would do; `--apply` does it. **A server of an earlier release knows
neither them nor the refusal: it ignores the word and starts a server.** So never run them with the
program of a container that is already there; use the new image, as described below.

**`fold-respelt-keys`.** Earlier releases stored a public key as the caller had written it, capitals
included; the server now looks an owner up in lower case. The command prints what it would move
(`fold: …`) and what it leaves for a person to decide, with the reason (`left: …`). It moves

- settings and physics profiles, if the owner has no other row of that name;
- the owner's name in the access rules of a pod, if the pod's own `npub` is that key and the
  document does not name the owner properly already.

It changes nothing else. It reports, for correction by hand, other people named in capitals, an
owner written as `DID:NOSTR:…`, a settings owner written as an address (`did:nostr:…`, `npub…`) and
documents that hold no rule it can read. Read the dry run first: moving a rule gives the pod's owner
back what the rule grants.

**`root-access-rule`.** Earlier releases wrote an access rule at the root of the pod store
(`$SOLID_DATA_ROOT/.acl`) whenever a pod was made, naming whoever made it. Such a rule holds for
everything that has no nearer one. This release writes none, and logs an error at each start while
there is one that gives more than reading. The command prints what the rule gives and to whom
(`remove: …`, or `left: …` if it only lets people read), then every other rule in the store that
lets somebody who is not the owner of the pod it is in do more than read: Write, Append or Control,
whether it names a key, a class of people or a group (`check: …`). It also names a rule that holds
nothing it can read. Decide about those by hand: a folder may be shared on purpose. `--apply`
removes the root rule only, whoever wrote it.

#### Running them on a deployment

Do this for every pod store before the first start of the new release. Both commands read `DATA_DIR`
(default `./data`, from the current directory) and `SOLID_DATA_ROOT` (default `/data/solid`) as the
server does.

**The Docker commands in this section have not been run.** They were written from the compose file and
the Dockerfile; each is marked `# not run`. Read what a command does before you run it, and stop if it
answers otherwise than is said here. The commands of the program itself, and the search script, have
been tried on made-up stores outside Docker.

**Where full public keys end up.** Both commands print them, with setting names and pod paths, on
standard output; so does the copy `--apply` keeps under `DATA_DIR`. While a root rule is in place, the
server also names everyone in it in its log at each start. Keep these out of shared logs.

1. **Find the stores of the running container.** `printenv` and `inspect` change nothing.

   ```bash
   # not run
   docker exec <container> printenv DATA_DIR SOLID_DATA_ROOT
   # not run
   docker inspect -f '{{range .Mounts}}{{.Name}}{{.Source}} at {{.Destination}}{{println}}{{end}}' <container>
   ```

   The compose file gives production one volume, `visionclaw-data`, with the pods in
   `/app/data/solid`, and development two: `visionclaw-data` at `/app/data` and `visionclaw-solid` at
   `/data/solid`. Use the names you find: Docker makes an empty volume for a name it does not know,
   and an empty store looks fine.

2. **Build the new image** from the new checkout, under a name of its own. It serves for the stores of
   either profile. The second command must print a number above 0; if it prints 0, this is an old
   program: stop here.

   ```bash
   # not run
   docker build -f Dockerfile.production -t visionclaw-check .
   # not run
   docker run --rm --entrypoint grep visionclaw-check -c root-access-rule /app/visionclaw-server
   ```

3. **Dry run of `root-access-rule`**, in a one-off container with no network and the data mounted read
   only. It is safe beside the running server. `--runtime nvidia` is there because the program does not
   load without the driver's library.

   ```bash
   # production (not run)
   docker run --rm --network none --runtime nvidia \
     -e DATA_DIR=/app/data -e SOLID_DATA_ROOT=/app/data/solid \
     -v visionclaw-data:/app/data:ro \
     --entrypoint /app/visionclaw-server visionclaw-check root-access-rule

   # development, whose files belong to root (not run)
   docker run --rm --network none --runtime nvidia --user 0:0 \
     -e DATA_DIR=/app/data -e SOLID_DATA_ROOT=/data/solid \
     -v visionclaw-data:/app/data:ro -v visionclaw-solid:/data/solid:ro \
     --entrypoint /app/visionclaw-server visionclaw-check root-access-rule
   ```

   You want `fine: /.acl is not there`, and every `check:` line to be a sharing its owner meant.
   `no pods at …` means the wrong directory. `left: …` means that whatever has no nearer rule is open
   to those it names. If the command stops with `Permission denied`, there is a rule file that the
   user it runs as may not open. It does not say which; the search of step 4 does, and so does the
   server's log when somebody asks for what the rule covers. Put it right before the new release
   starts, or [its owner is shut out](#an-owner-who-is-locked-out).

4. **[Search for outsiders who may write](#who-else-may-write).**

5. **Stop the server and make sure of it yourself.** `--apply` refuses while a server holds the locks
   on these directories, but a server of a release before the locks holds none, and **`--apply` cannot
   see it**. This must list no container, for each volume:

   ```bash
   # not run
   docker ps --filter volume=visionclaw-data
   # not run
   docker ps --filter volume=visionclaw-solid
   ```

   Look for a server started outside Docker on the same directories as well.

6. **Back up `DATA_DIR` and `SOLID_DATA_ROOT` whole.** The
   [store backup tool](../how-to/store-backup-restore.md) does not cover the pods, so copy those files
   too.

7. **Dry run of `fold-respelt-keys`**, now that the server is stopped: the commands of step 3 with that
   word and without `:ro`. It changes no record, but SQLite may leave `settings.sqlite3-shm` and an
   empty `settings.sqlite3-wal` beside the database. They do no harm and the server uses them again.

8. **Apply**: the commands of step 3 without `:ro` and with `--apply` at the end, for each of the two
   that has something to do. Keep `--user` as it is there: a file made by the wrong user is one the
   server cannot open. `--apply` refuses a `DATA_DIR` without `settings.sqlite3`. Run
   `root-access-rule` once more without `--apply`: it should say `fine: /.acl is not there`.

9. **Start the new server** and look for `root-access-rule` in its log: it should not be there.

To undo a run, stop the server and copy back what the command kept: rules from
`$DATA_DIR/respelt-keys-archive/` (to the same path under `SOLID_DATA_ROOT`) or
`$DATA_DIR/root-access-rule-archive/` (to `$SOLID_DATA_ROOT/.acl`), and rows from the table
`settings_archive`, whose `key` is `<table>:<name>` and whose `owner_pubkey` is the former spelling.
Or restore the backup.

#### Who else may write

This prints, for every rule in the store that gives Write or Append, the key its pod names as its own,
and then on one line, in the order of the file, each `Authorization` with its keys, classes of people and
modes. It names each rule it cannot open. It reads only.

```bash
# not run: the docker part; the script has been
docker run --rm -i --network none -v visionclaw-data:/app/data:ro --entrypoint sh \
  visionclaw-check -s /app/data/solid <<'SEARCH'
cd "$1" || exit 1
find . -iname '*.acl' ! -type d | sort | while IFS= read -r rule; do
  [ -r "$rule" ] || { echo "== $rule  CANNOT BE OPENED"; continue; }
  grep -qE 'Write|Append' "$rule" || continue
  pod=$(printf '%s' "$rule" | cut -d/ -f2)
  own=$(grep -oE 'nostr:pubkey "[0-9a-f]{64}"' "$pod/profile/card" 2>/dev/null | head -n 1)
  echo "== $rule  (pod of ${own:-unknown})"
  grep -oE 'Authorization|did:nostr:[0-9A-Za-z]+|foaf:Agent|foaf/0\.1/Agent|AuthenticatedAgent|agentGroup|Read|Write|Append|Control' \
    "$rule" | tr '\n' ' '
  echo
done
SEARCH
```

For development add `--user 0:0`, mount `visionclaw-solid:/data/solid:ro` and give `/data/solid`. The
rule the server writes for a pod prints exactly this, with the pod's own key:

```text
Authorization did:nostr:<key> Read Write Control Authorization foaf:Agent Read
```

**Open and read every rule that prints anything else**, even one that names no other key: in
`Authorization did:nostr:<key> Read Control Authorization foaf:Agent Read Write` everybody may write.
`foaf:Agent` is everybody, `AuthenticatedAgent` everybody who signs in. The line follows the order of the
file, and somebody who writes a rule by hand may put the modes before the people; so open a rule that
prints the line above, too, if the server did not write it. The server's is a single line of JSON that begins
`{"@graph":[{"@id":"#owner"`. A profile card is its owner's to edit; where it matters, compare the pod's
`npub` instead. To withdraw a right, the owner stores a corrected rule.

#### An owner who is locked out

Only the operator can let them back in; no Admin can do it through the server. There are two causes.

**The server cannot open the rule file**, because it belongs to another user or its mode forbids it (for
example after `--apply` was run as the wrong user). The rule above it does not take its place, so the
owner gets `403` for everything the rule covers: for a pod's own `.acl` the whole pod, the rule itself
included. Opening the pod (`POST /api/solid/pods/init-nip98`) answers `200` and repairs nothing. The
server's log names the file: `The access rule … cannot be read, so it lets nobody in`. Give the file the
owner and mode of the files beside it, and access is back at the next request. If that is not possible,
move it away as described below. A file that opens but holds no rule the server understands has the same
effect, and `root-access-rule` lists it (`check: … holds no rule that can be read`); move that one away.

**A valid rule leaves its owner out.** Move it away.

To move a rule away, stop the server and move `$SOLID_DATA_ROOT/<npub>/.acl` out of the pod store (not to
another name inside it, where it would be served as a document), then start the server. The pod is closed
to everyone, unless there is a root rule, until its owner opens it: signing in and opening the pod
(`POST /api/solid/pods/init-nip98`) writes a new rule that gives it to them. What they had shared at the
top of the pod must be shared again. For a rule further down, such as `<npub>/box/.acl`, moving it away
is enough: the rule above it then holds.

### Feature flags

These are the real features declared in the root `Cargo.toml`. The default set
covers full functionality; the launcher adds `dev-auth` only for the `dev`
environment.

| Feature | Default | Effect |
|---------|---------|--------|
| `gpu` | yes | CUDA GPU physics kernels (82 `__global__` kernels, 9 `.cu` files) |
| `ontology` | yes | OWL 2 EL reasoning, SHACL-lite + JSON-LD validation, PROV-O |
| `persistence-oxigraph` | yes | Oxigraph SPARQL store + SQLite (ADR-2004). Always-on; flag gates compile guards |
| `solid-pod-embed` | yes | Embedded Solid pod (served at `/api/solid`) |
| `redis` | no | Optional Redis distributed caching |
| `physics-v2` | no | Phase 5 GPU buffer/`LayoutEngine` rewrite (ADR-01); legacy path is production |
| `dev-auth` | no | Compile-time auth-bypass surface — see warning below |

```bash
# GPU + ontology, the production feature set used by the launcher
cargo build --release --features "gpu,ontology"
```

Every build of the server needs the CUDA toolkit, with `nvcc` on `PATH`, whatever features it names:
the CUDA crates it links are not optional. A GPU is needed to run the physics, not to build. A host
without the toolkit can build the CUDA-free workspace crates only (the `rust-cpu` job of
`.github/workflows/ci.yml` lists them).

> [!WARNING]
> `dev-auth` is a compile-time gate (ADR-011). Every auth-bypass branch is
> wrapped in `#[cfg(any(debug_assertions, feature = "dev-auth"))]`, so a release
> binary built *without* it physically cannot honour `SETTINGS_AUTH_BYPASS`,
> `ALLOW_INSECURE_DEFAULTS`, `--allow-skip-auth`, or `Bearer dev-session-token`.
> `./scripts/launch.sh up dev` enables it; `up prod` and `cargo build --release`
> do not. Never ship `dev-auth` to production.

### Run

```bash
cargo run                                   # debug build, default features
cargo run --release --features gpu          # optimised, GPU on
RUST_LOG=visionclaw=debug cargo run         # scoped debug logging
cargo run -- --config config.yaml           # pass server arguments
```

### Test

```bash
cargo test                                  # all unit + integration tests
cargo test -p visionclaw-protocol           # one crate
cargo test test_binary_v3 -- --nocapture    # single test, show stdout
cargo test --test '*'                       # integration tests only
cargo test --doc                            # documentation tests
cargo test --features gpu                   # include GPU-gated tests
```

| Option | Effect |
|--------|--------|
| `-- --nocapture` | Show `stdout`/`stderr` |
| `-- --ignored` | Run `#[ignore]`d tests |
| `-- --test-threads=1` | Run serially (GPU tests, shared state) |
| `-- --exact` | Match the test name exactly |

### Code quality

```bash
cargo fmt                   # apply formatting
cargo fmt --check           # verify only (CI)
cargo clippy --all-features # lint with every feature compiled
cargo clippy -- -D warnings # fail on any warning
cargo doc --open            # build and open API docs
```

### Benchmarks and dependencies

```bash
cargo bench -p visionclaw-xr-presence --bench wire  # XR wire benchmark (see performance-benchmarks.md)
cargo tree                  # dependency graph
cargo update -p oxigraph    # update one dependency
cargo audit                 # security advisory scan
```

### Cargo environment variables

| Variable | Purpose | Example |
|----------|---------|---------|
| `RUST_LOG` | Log level / target filter | `info`, `visionclaw=debug` |
| `RUST_BACKTRACE` | Backtrace on panic | `1`, `full` |
| `CARGO_INCREMENTAL` | Incremental compilation | `1`, `0` |
| `RUSTFLAGS` | Compiler flags | `-C target-cpu=native` |

```bash
RUST_LOG=visionclaw=debug RUST_BACKTRACE=1 cargo run --features gpu
```

---

## Launcher — `./scripts/launch.sh`

The unified launcher is the recommended way to build and run the full stack. It
wraps `docker compose -f docker-compose.unified.yml`, loads `.env.<env>`,
detects the GPU via `nvidia-smi`, resolves host bind-mount paths under
Docker-in-Docker, and picks the Cargo feature set (`gpu,ontology`, plus
`dev-auth` for `dev`).

```bash
./scripts/launch.sh [COMMAND] [ENVIRONMENT] [--with-workspace]
```
Workspace commands bypass deployment configuration. For [member access](../../README.md#code-from-a-laptop), set `STRATUM_ORIGIN` and `STRATUM_KEY_FILE` in your shell. For [worker builds](../../stratum/README.md#prepare-a-workspace-release), pass the SDK and toolchain inputs separately. The old `restart-agent`, `rebuild-agent` and `--with-agent` paths have been retired.

`STRATUM_EXTENSIONS_DIR` names your checkout of the Stratum extensions, which is not part of this repository. Without it the launcher looks in `stratum/` in the project root. A relative path counts from the project root. These read from it:

| Used for | File in the checkout |
|----------|----------------------|
| `STRATUM_DECISIONS=local` or `openjev` | `providers/system-one/consumers.yaml` |
| `STRATUM_SPEECH=tts`, `asr` or `both` | `providers/speech/compose.yaml` and `visionclaw.yaml` |
| the sidecars `blender`, `qgis` and `comfy` | `providers/model-broker/sessions/start.sh` |
| `workspace-stage` and `workspace-build` | `scripts/workspace.sh` |

Set it in your shell or in `.env.<env>`, where it wins over the shell: a line with an empty value there wins too, and gives `stratum/`. The two workspace commands read only the shell. The `stratum-extensions` scene of Codescape does not follow it: `docker-compose.unified.yml` mounts `stratum/`.


### Commands

| Command | Action |
|---------|--------|
| `up` | Start the environment. Auto-detects source/config changes and takes the fast path (see below); recreates a running container whose compose config changed |
| `redeploy` | `dev` only, the code-deploy path: publish the root build files into `.dev-inputs/`, then restart only `rust-backend` in the running container (no recreate). Refuses, naming `up dev`, when the compose config changed |
| `down` | Stop and remove containers (`--remove-orphans`) |
| `build` | Build images using the Docker layer cache |
| `rebuild` | Full rebuild: `--no-cache` image build + clears all cargo cache volumes |
| `logs` | Follow container logs |
| `shell` | Open an interactive shell in the running container |
| `restart` | `down` then `up` |
| `status` | Show container status and service URLs |
| `clean` | Remove all containers, volumes, and images |
| `workspace [NAME]` | Open or resume a member’s private tmux session through `stratum attach` |
| `workspace-status` | List installed services through `stratum app capabilities` |
| `workspace-stage NEW_DIR` | Prepare the worker context and a separate skill store |
| `workspace-build NEW_DIR` | Stage and load an untagged local worker image with Docker Buildx |

### Environments

| Environment | `BUILD_TARGET` | Profile | Logging | Restart policy | `dev-auth` |
|-------------|----------------|---------|---------|----------------|------------|
| `dev` (default) | `development` | `dev` | debug, hot reload | `no` | enabled |
| `prod` | `production` | `prod` | info | `unless-stopped` | disabled |

`prod` starts the `cloudflared` tunnel only when `.env.prod` declares
`VISIONCLAW_INGRESS=tunnel` (the default when the setting is absent), which
also requires `CLOUDFLARE_TUNNEL_TOKEN`. `VISIONCLAW_INGRESS=lan` runs prod
LAN-only: no token, no `cloudflared`, and an explicit `CORS_ALLOWED_ORIGINS`
instead (ADR-2119). `dev` never starts the tunnel.

### Flags

| Flag | Effect |
|------|--------|
| `--with-workspace` | After `up` or `restart`, attach to `STRATUM_WORKSPACE_SESSION` (default `main`) instead of following logs |

### Examples

```bash
./scripts/launch.sh                       # start dev (default command + env)
./scripts/launch.sh up dev                # start dev explicitly
./scripts/launch.sh up dev --with-workspace   # attach on success
./scripts/launch.sh redeploy dev          # after a merge/pull: rebuild + restart the backend in place
./scripts/launch.sh build prod            # build prod images (layer cache)
./scripts/launch.sh rebuild prod          # prod rebuild, no cache
./scripts/launch.sh logs dev              # follow dev logs
./scripts/launch.sh shell prod            # shell into the prod container
./scripts/launch.sh status dev            # status + URLs
./scripts/launch.sh clean                 # remove everything
```

### The `up` fast path

In `dev`, the Rust and client source trees are volume-mounted, so source-only
edits never require an image rebuild — the in-container wrapper recompiles the
touched crates on restart (~2 min incremental). `up` first publishes the root
build files and hashes the app service's resolved compose config, then inspects
the container label and file modification times to decide what to do:

```mermaid
flowchart TD
    Start["./scripts/launch.sh up dev"] --> Publish["Publish .dev-inputs/<br/>hash compose config"]
    Publish --> Running{"Container<br/>running and<br/>healthy?"}
    Running -->|no| ImgCheck{"Dockerfile or<br/>deps changed?"}
    Running -->|yes| Drift{"compose-hash label<br/>matches?"}
    Drift -->|"no (mounts/env/image changed)"| ImgCheck
    Drift -->|yes| SrcCheck{"Build inputs newer than<br/>start or last redeploy?"}
    SrcCheck -->|no| Tail["Attach to logs<br/>(no work)"]
    SrcCheck -->|yes| Restart["redeploy: restart rust-backend<br/>wrapper recompiles"]
    ImgCheck -->|"critical (Dockerfile/deps)"| Rebuild["Rebuild image"]
    ImgCheck -->|"config only (dev)"| Hotpatch["docker cp config<br/>then restart"]
    ImgCheck -->|no| Reuse["Reuse image<br/>(source is mounted)"]
    Rebuild --> Tail
    Hotpatch --> Tail
    Reuse --> Restart
    Restart --> Tail
```

### Root build files: `.dev-inputs/`

The dev container never bind-mounts a single host file (a single-file mount pins
the inode, and git replaces files with new inodes, so after a merge the container
kept a stale `Cargo.toml`) and never mounts the checkout root (it holds `.env`,
`.env.prod` and other untracked secrets). Instead the launcher publishes the
seven root files the container needs — `Cargo.toml`, `Cargo.lock`, `build.rs`,
`client/index.html`, `client/vite.config.ts`, `client/tsconfig.json`,
`client/postcss.config.cjs` — into the gitignored `.dev-inputs/`, with a
`.stamp` naming the source commit. Compose mounts only that directory, read-only,
at `/app/.dev-inputs`; `scripts/lib/dev-inputs.sh` copies the files into `/app`
when the stamp verifies (at boot, before every Rust build, and every 2 s for
Vite) and the wrapper logs `Building from published inputs: source_sha=…`.
Cargo builds `--locked` against the committed lock.

Publishing happens on `up`, `restart`, `build` and `redeploy`, and from the
`post-checkout`, `post-merge` and `post-rewrite` git hooks
(`./scripts/install-hooks.sh`). `git reset` and `git stash pop` run no hook:
follow them with `redeploy dev`. A missing `.dev-inputs/` fails the container
start (`create_host_path: false`) and a missing or mismatched stamp makes the
wrapper refuse to build, rather than either running against stale files.

`rebuild` forces a clean image build with `--no-cache` and removes the
`visionclaw-cargo-target-cache`, `-cargo-cache`, and `-cargo-git-cache` volumes —
use it only after a Dockerfile or dependency change, or when the incremental
build is wedged.

### Service URLs

After `up`, the launcher prints the live endpoints:

| Service | Dev URL | Notes |
|---------|---------|-------|
| Web UI (nginx) | `http://localhost:3001` | Frontend; reverse-proxies the API |
| Backend API | `http://localhost:4000` | Actix server (proxied to `:3001` in dev) |
| WebSocket | `ws://localhost:4000/wss` | Full-snapshot position stream: V3 records (52 bytes) in V5 envelopes |
| Vite dev server | `http://localhost:5173` | Hot-module reload (HMR on `:24678`) |
| Solid pod | `http://localhost:3001/solid/` | Embedded pod (`solid-pod-embed`); no separate port |

In `prod` with `VISIONCLAW_INGRESS=tunnel` the public URL is served through
the `cloudflared` tunnel at `https://www.visionclaw.info`. With
`VISIONCLAW_INGRESS=lan` there is no public URL; clients use
`http://<host>:3001` and headsets `ws://<host>:3001`.

---

## Docker Compose — `docker-compose.unified.yml`

The launcher calls Compose for you with the right profile and feature build
args. These commands are for when you need direct control — debugging, CI, or
one-off operations. Always pass the unified file and a profile (`dev` or
`prod`).

### Lifecycle

```bash
# Start dev (foreground build args handled by launcher; here we replicate them)
docker compose -f docker-compose.unified.yml --profile dev up -d --remove-orphans

# Start dev with a feature build arg
docker compose -f docker-compose.unified.yml --profile dev build \
  --build-arg FEATURES=gpu,ontology,dev-auth
docker compose -f docker-compose.unified.yml --profile dev up -d

# Stop and remove (keep volumes)
docker compose -f docker-compose.unified.yml --profile dev down --remove-orphans

# Stop and remove including named volumes
docker compose -f docker-compose.unified.yml --profile dev down -v
```

The dev service is `visionclaw` (container `visionclaw_container`); the prod
service is the profile-`prod` variant (container `visionclaw_prod_container`).
Compose maps `${DEV_NGINX_PORT:-3001}:3001` and `${API_PORT:-4000}:4000`.

### Logs and status

```bash
docker compose -f docker-compose.unified.yml --profile dev ps
docker compose -f docker-compose.unified.yml --profile dev logs -f --tail=100 visionclaw
docker compose -f docker-compose.unified.yml --profile dev logs --since 1h
```

### Exec and one-off runs

```bash
# Shell into the running dev container
docker compose -f docker-compose.unified.yml --profile dev exec visionclaw /bin/bash

# Run the test suite once in a throwaway container
docker compose -f docker-compose.unified.yml --profile dev run --rm visionclaw cargo test

# Hit the in-container health endpoint
docker compose -f docker-compose.unified.yml --profile dev exec visionclaw \
  curl -f http://localhost:4000/api/health
```

### Build

```bash
# Layer-cached build of the dev image
docker compose -f docker-compose.unified.yml --profile dev build

# Clean rebuild (no cache) — equivalent to `launch.sh rebuild`
docker compose -f docker-compose.unified.yml --profile dev build --no-cache \
  --build-arg CACHE_BUST=$(date +%s)
```

### Health checks

The dev service checks `http://localhost:4000/api/health`. Production checks
`http://localhost:3001/readyz`, which nginx proxies to the Rust backend so a
failed or unready graph store cannot be masked by a healthy nginx process.
Inspect status directly:

```bash
docker inspect --format='{{.State.Health.Status}}' visionclaw_container
docker inspect --format='{{json .State.Health}}' visionclaw_container | jq
```

### Volumes and networks

```bash
docker volume ls | grep visionclaw          # cargo + data volumes
docker volume rm visionclaw-cargo-target-cache   # nuke incremental cache (see rebuild)
docker network inspect visionclaw_network   # shared external network
```

> [!NOTE]
> Under Docker-in-Docker, bind-mount paths resolve against the *host*
> filesystem, not the calling container's. Run builds through the launcher (which
> resolves `HOST_PROJECT_ROOT` automatically) or from a host shell — a raw
> `docker compose up --build` from inside a nested container bakes stale image
> code instead of mounting live source. See
> [Development](../how-to/development.md) for the host-shell workflow.

---

## See also

- [Development](../how-to/development.md) — local build loop, incremental recompile, host-shell rebuilds
- [Deployment](../how-to/deployment.md) — dev/prod launch, environments, cloudflared tunnel
- [Configuration](configuration.md) — environment variables and `.env.<env>` reference
- [Performance Benchmarks](performance-benchmarks.md) — measured figures and benchmark harnesses
- [Reference index](README.md)
- ADR-090 — [Hexagonal crate modularisation](../archive/adr/ADR-090-hexagonal-crate-modularisation.md) (workspace crate split)
- ADR-011 — [Auth enforcement](../archive/adr/ADR-011-auth-enforcement.md) (`dev-auth` compile-time gate)
