#!/bin/bash
# VisionClaw Unified Launch Script - Simple, unified launcher for all environments
set -euo pipefail

# Colors for output
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
BLUE='\033[0;34m'
CYAN='\033[0;36m'
NC='\033[0m' # No Color

# Script configuration
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_ROOT="$(dirname "$SCRIPT_DIR")"
COMPOSE_FILE="$PROJECT_ROOT/docker-compose.unified.yml"
CONTAINER_NAME="visionclaw_container"
AGENT_CONTAINER="agentic-workstation"
AGENT_COMPOSE_FILE="$PROJECT_ROOT/multi-agent-docker/docker-compose.unified.yml"

# Default values
COMMAND="${1:-up}"
ENVIRONMENT="${2:-dev}"
WITH_AGENT=false
PROD_INGRESS="tunnel"   # resolved from .env.prod by resolve_prod_ingress (ADR-2119)

SIDECARS_FLAG=""        # --sidecars=a,b|none: choose without the menu and remember it
SIDECAR_PROMPT=true     # --no-prompt: reuse last time's choice without asking

# Check for flags in any position
for arg in "$@"; do
    case "$arg" in
        --with-agent) WITH_AGENT=true ;;
        --sidecars=*) SIDECARS_FLAG="${arg#--sidecars=}" ;;
        --no-prompt)  SIDECAR_PROMPT=false ;;
    esac
done

# A flag in the ENVIRONMENT position means the environment was omitted
if [[ "$ENVIRONMENT" == --* ]]; then
    ENVIRONMENT="dev"
fi

# Logging functions
log() {
    echo -e "${CYAN}[$(date '+%H:%M:%S')]${NC} $1"
}

error() {
    echo -e "${RED}[ERROR]${NC} $1" >&2
}

success() {
    echo -e "${GREEN}[SUCCESS]${NC} $1"
}

warning() {
    echo -e "${YELLOW}[WARNING]${NC} $1"
}

info() {
    echo -e "${BLUE}[INFO]${NC} $1"
}

# Show help
show_help() {
    cat << EOF
${GREEN}╔════════════════════════════════════════════════════════════╗
║         VisionClaw Unified Launch Script                   ║
╚════════════════════════════════════════════════════════════╝${NC}

${YELLOW}Usage:${NC}
    ./launch.sh [COMMAND] [ENVIRONMENT]

${YELLOW}Commands:${NC}
    ${GREEN}up${NC}             Start the environment (auto-detects changes, fast; recreates
                     a running container whose compose config changed)
    ${GREEN}redeploy${NC}       dev only: publish root build files, restart rust-backend
                     in place (no recreate). The code-deploy path after a merge.
    ${GREEN}down${NC}           Stop and remove containers
    ${GREEN}build${NC}          Build containers (with layer cache)
    ${GREEN}rebuild${NC}        Full rebuild (no cache, cleans all cargo volumes)
    ${GREEN}rebuild-agent${NC}  Rebuild agentic-workstation (full GPU/ComfyUI/CachyOS validation)
                     Options: --skip-comfyui, --comfyui-full, --skip-cachyos
    ${GREEN}logs${NC}           Show container logs (follow mode)
    ${GREEN}shell${NC}          Open interactive shell in container
    ${GREEN}restart${NC}        Restart the environment
    ${GREEN}restart-agent${NC}  Restart the agentic-workstation container
    ${GREEN}status${NC}         Show container status and URLs
    ${GREEN}clean${NC}          Clean all containers, volumes, and images

${YELLOW}Environments:${NC}
    ${GREEN}dev${NC}        Development environment (default)
                - BUILD_TARGET=development
                - Verbose logging enabled
                - Hot reload enabled
                - No restart policy

    ${GREEN}prod${NC}       Production environment
                - BUILD_TARGET=production
                - Minimal logging
                - Restart policy: unless-stopped
                - Optimized builds

${YELLOW}Flags:${NC}
    ${GREEN}--with-agent${NC}   Also restart the agentic-workstation container
    STRATUM_DECISIONS=local selects a running Stratum provider. External routing is the default.
    STRATUM_SPEECH=external (default), tts, asr or both controls local speech startup.
    ${GREEN}--sidecars=LIST${NC} Optional sidecars (codescape,blender,isaac-sim,qgis,loom or none); remembered
    ${GREEN}--no-prompt${NC}    Do not ask which sidecars; reuse last time's choice

${YELLOW}Examples:${NC}
    ./launch.sh                    ${CYAN}# Start dev environment${NC}
    ./launch.sh up dev             ${CYAN}# Start dev environment${NC}
    ./launch.sh up dev --with-agent ${CYAN}# Start dev + restart agent${NC}
    ./launch.sh build prod         ${CYAN}# Build production${NC}
    ./launch.sh rebuild prod       ${CYAN}# Rebuild production (no cache)${NC}
    ./launch.sh logs dev           ${CYAN}# View dev logs${NC}
    ./launch.sh shell prod         ${CYAN}# Open prod shell${NC}
    ./launch.sh restart dev        ${CYAN}# Restart dev${NC}
    ./launch.sh restart-agent      ${CYAN}# Restart agentic-workstation${NC}
    ./launch.sh rebuild-agent      ${CYAN}# Full rebuild with GPU/ComfyUI/CachyOS${NC}
    ./launch.sh rebuild-agent --skip-comfyui  ${CYAN}# Skip ComfyUI check${NC}
    ./launch.sh rebuild-agent --comfyui-full  ${CYAN}# Build full open3d (30-60 min)${NC}
    ./launch.sh clean              ${CYAN}# Clean everything${NC}

${YELLOW}Environment Files:${NC}
    .env.dev       Development configuration
    .env.prod      Production configuration

${YELLOW}GPU Support:${NC}
    Automatically detected via nvidia-smi
    Enabled in containers when GPU is available

EOF
}

# Validate command
validate_command() {
    case "$COMMAND" in
        up|down|build|rebuild|rebuild-agent|logs|shell|restart|restart-agent|redeploy|status|clean|help|-h|--help)
            if [[ "$COMMAND" == "help" ]] || [[ "$COMMAND" == "-h" ]] || [[ "$COMMAND" == "--help" ]]; then
                show_help
                exit 0
            fi
            ;;
        *)
            error "Invalid command: $COMMAND"
            echo ""
            show_help
            exit 1
            ;;
    esac
}

# Validate environment
validate_environment() {
    case "$ENVIRONMENT" in
        dev|prod)
            ;;
        *)
            error "Invalid environment: $ENVIRONMENT"
            echo "Valid environments: dev, prod"
            exit 1
            ;;
    esac
}

# Last value assigned to a setting in an env file, without sourcing it.
env_file_value() {
    sed -n "s/^[[:space:]]*${2}[[:space:]]*=[[:space:]]*//p" "$1" | tail -n 1
}

# Production ingress (ADR-2119): how clients reach a prod host.
#   tunnel  the Cloudflare tunnel; needs CLOUDFLARE_TUNNEL_TOKEN, starts cloudflared
#   lan     LAN only (the Trust residential); no token, cloudflared never starts
# An .env.prod that does not declare VISIONCLAW_INGRESS keeps the tunnel
# contract, so a forgotten token on a tunnelled host still fails loudly.
resolve_prod_ingress() {
    local declared
    declared=$(env_file_value "$1" VISIONCLAW_INGRESS)
    declared="${declared%\"}"; declared="${declared#\"}"
    case "${declared:-tunnel}" in
        lan|tunnel)
            PROD_INGRESS="${declared:-tunnel}"
            ;;
        *)
            error ".env.prod: VISIONCLAW_INGRESS must be 'lan' or 'tunnel', not '${declared}'"
            exit 1
            ;;
    esac
}

# Load environment-specific configuration
load_env_config() {
    local env_file="$PROJECT_ROOT/.env.$ENVIRONMENT"

    if [[ -f "$env_file" ]]; then
        success "Loading environment config: .env.$ENVIRONMENT"

        if [[ "$ENVIRONMENT" == "prod" ]]; then
            resolve_prod_ingress "$env_file"
        fi

        if [[ "$ENVIRONMENT" == "prod" ]] && [[ "$COMMAND" =~ ^(up|restart)$ ]]; then
            local forbidden_setting
            for forbidden_setting in SETTINGS_AUTH_BYPASS ALLOW_INSECURE_DEFAULTS VISIONCLAW_DEV_MODE DEV_AUTH_LOOPBACK; do
                if grep -Eq "^[[:space:]]*${forbidden_setting}[[:space:]]*=" "$env_file"; then
                    error ".env.prod must not define ${forbidden_setting} (even as false)"
                    exit 1
                fi
            done

            # ADR-2119: the tunnel token is required only when ingress is the
            # tunnel; a LAN host must instead name its own CORS origins, because
            # the compose default is the owner's public domain.
            local required_settings=(MANAGEMENT_API_KEY VISIONCLAW_AGENT_KEY SOLID_PROXY_SECRET_KEY)
            if [[ "$PROD_INGRESS" == "tunnel" ]]; then
                required_settings+=(CLOUDFLARE_TUNNEL_TOKEN)
            else
                required_settings+=(CORS_ALLOWED_ORIGINS)
                if [[ -n "$(env_file_value "$env_file" CLOUDFLARE_TUNNEL_TOKEN)" ]]; then
                    warning "VISIONCLAW_INGRESS=lan: CLOUDFLARE_TUNNEL_TOKEN is ignored and cloudflared will not start"
                fi
            fi

            local required_setting required_value
            for required_setting in "${required_settings[@]}"; do
                required_value=$(env_file_value "$env_file" "$required_setting")
                if [[ -z "$required_value" ]] || [[ "$required_value" == *'${'* ]]; then
                    error ".env.prod requires a concrete value for ${required_setting} (VISIONCLAW_INGRESS=${PROD_INGRESS})"
                    exit 1
                fi
            done
        fi

        set -a
        source "$env_file"
        set +a
        export ENV_FILE="$env_file"
    else
        warning "Environment file not found: $env_file"
        if [[ "$ENVIRONMENT" == "prod" ]] && [[ "$COMMAND" =~ ^(up|restart)$ ]]; then
            error "Production startup requires an explicit .env.prod file"
            info "Create it with: cp env.production.template .env.prod"
            exit 1
        fi
        if [[ -f "$PROJECT_ROOT/.env" ]]; then
            info "Using default .env file"
            set -a
            source "$PROJECT_ROOT/.env"
            set +a
            export ENV_FILE="$PROJECT_ROOT/.env"
        else
            error "No .env file found. Please create .env.$ENVIRONMENT or .env"
            exit 1
        fi
    fi
}

# Set environment-specific variables
set_environment_vars() {
    case "$ENVIRONMENT" in
        dev)
            export CONTAINER_NAME="visionclaw_container"
            export BUILD_TARGET="development"
            export COMPOSE_PROFILES="dev"
            # Codescape (ADR-2143) is an opt-in sidecar on its own port. It starts
            # only when chosen: select_sidecars (launch menu, --sidecars=, or last
            # time's saved choice) sets CODESCAPE for this process. The variable is
            # internal now; setting it in the environment or .env has no effect.
            if [[ "${CODESCAPE:-0}" == "1" && ! -f "$PROJECT_ROOT/codescape/Cargo.toml" ]]; then
                warning "  - Codescape is selected but the submodule is not initialised; run: git submodule update --init codescape"
                warning "  - Codescape is NOT started this time"
            elif [[ "${CODESCAPE:-0}" == "1" ]]; then
                export COMPOSE_PROFILES="dev,codescape"
                info "  - Codescape sidecar enabled on :${CODESCAPE_PORT:-4100}"
                # The ingest bearer token (ADR-2144) is a local secret; mint it
                # on first use so compose never fails on a missing file.
                local cs_token="${CODESCAPE_INGEST_TOKEN:-$PROJECT_ROOT/secrets/codescape-ingest-token}"
                if [[ ! -s "$cs_token" ]]; then
                    mkdir -p "$(dirname "$cs_token")"
                    (umask 077; head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n' > "$cs_token")
                    info "  - Minted Codescape ingest token at $cs_token"
                fi
            fi
            if [[ "${SIDECAR_ON[loom]:-0}" == 1 ]]; then
                export COMPOSE_PROFILES="$COMPOSE_PROFILES,loom"
                info "  - Loom profile selected"
            fi
            export LOG_LEVEL="debug"
            export RESTART_POLICY="no"
            info "Environment: Development"
            info "  - Verbose logging enabled"
            info "  - Hot reload enabled"
            info "  - No restart policy"
            ;;
        prod)
            export CONTAINER_NAME="visionclaw_prod_container"
            export BUILD_TARGET="production"
            # cloudflared lives in its own `tunnel` profile (ADR-2119).
            if [[ "$PROD_INGRESS" == "tunnel" ]]; then
                export COMPOSE_PROFILES="prod,tunnel"
            else
                export COMPOSE_PROFILES="prod"
            fi
            export LOG_LEVEL="info"
            export RESTART_POLICY="unless-stopped"
            info "Environment: Production"
            info "  - Ingress: ${PROD_INGRESS} (VISIONCLAW_INGRESS)"
            info "  - Minimal logging"
            info "  - Optimized builds"
            info "  - Restart policy: unless-stopped"
            ;;
    esac
}

# Check prerequisites
check_prerequisites() {
    log "Checking prerequisites..."

    # Check Docker
    if ! command -v docker &> /dev/null; then
        error "Docker is not installed. Please install Docker first."
        exit 1
    fi
    success "Docker: $(docker --version)"

    # Check Docker Compose
    if ! docker compose version &> /dev/null; then
        error "Docker Compose is not installed. Please install Docker Compose first."
        exit 1
    fi
    success "Docker Compose: $(docker compose version)"

    # Check compose file
    if [[ ! -f "$COMPOSE_FILE" ]]; then
        error "Docker Compose file not found: $COMPOSE_FILE"
        exit 1
    fi
    success "Compose file: docker-compose.unified.yml"

    success "Prerequisites check complete"
}

# Detect Docker-in-Docker and compute host paths for bind mounts
detect_dind() {
    if [ -f /.dockerenv ] || grep -qsm1 'docker\|containerd' /proc/1/cgroup 2>/dev/null; then
        info "Docker-in-Docker detected — resolving host paths for bind mounts"
        # Find our container's name by matching hostname or known container name
        local my_container="${HOSTNAME:-}"
        if [ -z "$my_container" ] || ! docker inspect "$my_container" &>/dev/null; then
            # Fallback: find container whose workspace mounts match our path
            my_container=$(docker ps --format '{{.Names}}' | while read -r name; do
                # A container that exits between ps and inspect must not end
                # the loop non-zero: under pipefail + set -e that killed the
                # launcher silently.
                docker inspect "$name" --format '{{range .Mounts}}{{if eq .Destination "/home/devuser/workspace"}}{{$.Name}}{{end}}{{end}}' 2>/dev/null || true
            done | head -1)
        fi
        if [ -n "$my_container" ]; then
            # Check if the project directory has its own separate mount (e.g. mldata)
            local host_project
            host_project=$(docker inspect "$my_container" --format '{{range .Mounts}}{{if eq .Destination "/home/devuser/workspace/project"}}{{.Source}}{{end}}{{end}}' 2>/dev/null)
            if [ -n "$host_project" ]; then
                export HOST_PROJECT_ROOT="$host_project"
                success "Host project root (dedicated mount): $HOST_PROJECT_ROOT"
                return 0
            fi
            # Fallback: project is inside the workspace volume
            local host_workspace
            host_workspace=$(docker inspect "$my_container" --format '{{range .Mounts}}{{if eq .Destination "/home/devuser/workspace"}}{{.Source}}{{end}}{{end}}' 2>/dev/null)
            if [ -n "$host_workspace" ]; then
                export HOST_PROJECT_ROOT="${host_workspace}/project"
                success "Host project root (workspace volume): $HOST_PROJECT_ROOT"
                return 0
            fi
        fi
        warning "Could not determine host path — bind mounts may fail"
    fi
    # Not DinD or detection failed: use relative paths (compose default)
    export HOST_PROJECT_ROOT="."
}

# Detect and validate GPU
detect_gpu() {
    log "Detecting GPU..."

    if command -v nvidia-smi &> /dev/null; then
        GPU_INFO=$(nvidia-smi --query-gpu=name --format=csv,noheader 2>/dev/null | head -n1 || true)
        if [[ -n "$GPU_INFO" ]]; then
            success "GPU detected: $GPU_INFO"
            export GPU_AVAILABLE="true"
            export NVIDIA_RUNTIME="nvidia"

            # Check NVIDIA Docker runtime
            if docker info 2>/dev/null | grep -q nvidia; then
                success "NVIDIA Docker runtime: Available"
            else
                warning "NVIDIA Docker runtime not found in Docker info"
                info "Install nvidia-container-toolkit for GPU passthrough"
            fi
        else
            warning "NVIDIA GPU not detected"
            export GPU_AVAILABLE="false"
        fi
    else
        warning "nvidia-smi not found - GPU support disabled"
        export GPU_AVAILABLE="false"
    fi
}

# Docker Compose wrapper: one --profile flag per entry in COMPOSE_PROFILES.
docker_compose() {
    local profile profiles profile_args=() files=(-f "$COMPOSE_FILE")
    case "${STRATUM_DECISIONS:-external}" in
        external) ;;
        local) files+=(-f "$PROJECT_ROOT/stratum/providers/system-one/consumers.yaml") ;;
        *) error "STRATUM_DECISIONS must be external or local"; return 1 ;;
    esac
    IFS=',' read -ra profiles <<< "$COMPOSE_PROFILES"
    for profile in "${profiles[@]}"; do
        profile_args+=(--profile "$profile")
    done
    cd "$PROJECT_ROOT"
    docker compose "${files[@]}" "${profile_args[@]}" "$@"
}

# Clean up conflicting containers and resources
cleanup_conflicts() {
    log "Checking for conflicting containers and resources..."

    # Stop and remove any containers with conflicting names
    local conflicting_containers=(
        "visionclaw_container"
        "visionclaw_prod_container"
        "visionclaw-backend"
        "visionclaw-frontend"
        "visionclaw-cloudflared"
    )

    for container in "${conflicting_containers[@]}"; do
        if docker ps -a --format '{{.Names}}' | grep -q "^${container}$"; then
            warning "Removing conflicting container: $container"
            docker rm -f "$container" 2>/dev/null || true
        fi
    done

    # Do not tear down the project here. Renamed recovery containers still have
    # compose labels, so down --remove-orphans would destroy their writable
    # layers. Normal compose up reconciles selected services below; unrelated
    # sidecars and retained recovery containers are outside this cleanup.

    success "Conflict cleanup complete"
}

# Build containers
build_containers() {
    log "Building containers for $ENVIRONMENT environment..."
    sync_dev_inputs

    local build_args=()

    if [[ "$COMMAND" == "rebuild" ]]; then
        info "Rebuild mode: Using --no-cache"
        build_args+=("--no-cache")
    fi

    # Only bust cache on explicit rebuild. Normal builds rely on Docker's content-
    # addressable layer cache. Without this guard, CACHE_BUST invalidates the
    # runtime stage's pacman/CUDA layers (~2.2 GB download) on every single build.
    if [[ "$COMMAND" == "rebuild" ]]; then
        build_args+=("--build-arg" "CACHE_BUST=$(date +%s)")
    fi

    # Enable GPU and ontology features by default for both dev and prod
    # These are the core VisionClaw features required for full functionality.
    #
    # ADR-06 §D1 + resolution T2: `dev-auth` Cargo feature is added ONLY for
    # dev environment. Release/production builds MUST NOT include it — the
    # presence of `dev-auth` causes auth-bypass code to be compiled into the
    # binary (Bearer dev-session-token acceptance, ALLOW_INSECURE_DEFAULTS
    # honour, --allow-skip-auth argv flag).
    local feature_list=""
    if [[ "${GPU_AVAILABLE:-false}" == "true" ]]; then
        feature_list="gpu,ontology"
    else
        feature_list="ontology"
    fi
    if [[ "$ENVIRONMENT" == "dev" ]]; then
        feature_list="${feature_list},dev-auth"
        info "Building with features: ${feature_list} (dev-auth ENABLED — bypass code present)"
    else
        info "Building with features: ${feature_list} (dev-auth DISABLED — bypass code absent from binary)"
    fi
    build_args+=("--build-arg" "FEATURES=${feature_list}")

    docker_compose build "${build_args[@]}"
    success "Build complete for $ENVIRONMENT environment"
}

# Cleanup handler for dev environment
cleanup_dev() {
    echo ""
    warning "Caught interrupt signal - cleaning up dev environment..."
    log "Stopping and removing dev containers..."
    docker_compose down --remove-orphans
    success "Dev environment cleaned up"
    exit 0
}

# Derive the Docker Compose image name for the visionclaw service
get_image_name() {
    # Docker Compose names images as <project>-<service>
    # Project name defaults to the directory name of the compose file
    local project_dir
    project_dir="$(basename "$PROJECT_ROOT")"
    # Also check COMPOSE_PROJECT_NAME override
    local project_name="${COMPOSE_PROJECT_NAME:-$project_dir}"
    echo "${project_name}-visionclaw"
}

# Remove stale cargo TARGET cache only — preserves registry/git downloads
clean_cargo_target() {
    log "Removing stale cargo target cache volume..."
    docker volume rm "${CARGO_TARGET_CACHE_VOLUME:-visionclaw-cargo-target-cache}" 2>/dev/null || true
    success "Cargo target cache cleaned (registry/git downloads preserved)"
}

# Remove ALL cargo cache volumes (for full rebuild only)
clean_cargo_volumes() {
    log "Removing all cargo cache volumes..."
    docker volume rm "${CARGO_TARGET_CACHE_VOLUME:-visionclaw-cargo-target-cache}" 2>/dev/null || true
    docker volume rm "${CARGO_CACHE_VOLUME:-visionclaw-cargo-cache}" 2>/dev/null || true
    docker volume rm "${CARGO_GIT_CACHE_VOLUME:-visionclaw-cargo-git-cache}" 2>/dev/null || true
    success "All cargo cache volumes cleaned"
}

# Check if Docker IMAGE rebuild is needed (Dockerfile/dependency changes)
# Source-only changes DON'T need image rebuild — source is volume-mounted in dev
#
# Two tiers of image-level files:
#   CRITICAL: Dockerfile, package.json/lock — these change the image layers.
#             A rebuild is mandatory (though Docker layer cache makes it fast).
#   CONFIG:   supervisord, nginx, entrypoint, wrapper scripts — these ARE baked
#             into the image but are cheap to hot-patch via docker cp + restart.
#             In dev mode we skip the full image rebuild for config-only changes.
needs_image_rebuild() {
    local image_name
    image_name="$(get_image_name)"

    # No image at all — must build
    if ! docker images --format "{{.Repository}}" | grep -q "^${image_name}$"; then
        echo "critical"
        return 0
    fi

    # Get image creation time
    local image_created=$(docker images --format "{{.CreatedAt}}" "$image_name" 2>/dev/null | head -1)
    if [[ -z "$image_created" ]]; then
        echo "critical"
        return 0
    fi

    local image_epoch=$(date -d "$image_created" +%s 2>/dev/null || echo 0)

    # CRITICAL files — changing these means layers must be rebuilt
    local critical_files=(
        "$PROJECT_ROOT/Dockerfile.unified"
        "$PROJECT_ROOT/Dockerfile.production"
        "$PROJECT_ROOT/client/package.json"
        "$PROJECT_ROOT/client/package-lock.json"
    )

    for file in "${critical_files[@]}"; do
        if [[ -f "$file" ]]; then
            local file_epoch=$(stat -c %Y "$file" 2>/dev/null || echo 0)
            if [[ $file_epoch -gt $image_epoch ]]; then
                echo "critical"
                return 0
            fi
        fi
    done

    # CONFIG files — baked in but can be hot-patched in dev mode
    local config_files=(
        "$PROJECT_ROOT/supervisord.dev.conf"
        "$PROJECT_ROOT/nginx.dev.conf"
        "$PROJECT_ROOT/nginx.production.conf"
        "$PROJECT_ROOT/scripts/dev-entrypoint.sh"
        "$PROJECT_ROOT/scripts/rust-backend-wrapper.sh"
        "$PROJECT_ROOT/scripts/lib/build-inputs.sh"
        "$PROJECT_ROOT/scripts/lib/dev-inputs.sh"
        "$PROJECT_ROOT/scripts/production-startup.sh"
    )

    for file in "${config_files[@]}"; do
        if [[ -f "$file" ]]; then
            local file_epoch=$(stat -c %Y "$file" 2>/dev/null || echo 0)
            if [[ $file_epoch -gt $image_epoch ]]; then
                echo "config"
                return 0
            fi
        fi
    done

    echo "false"
    return 1
}

# Hot-patch config files into a running container without full image rebuild
hotpatch_config() {
    local container_name="$1"
    info "Hot-patching config files into $container_name (skipping full image rebuild)..."

    local patches=0
    # Destinations must match where the image actually puts these files and where
    # the running process actually reads them, or the patch silently no-ops and we
    # restart the container claiming a change that never landed:
    #   * dev-entrypoint.sh execs `supervisord -c /app/supervisord.dev.conf`, so
    #     the old /app/supervisord.conf destination was never read;
    #   * supervisord runs /app/scripts/rust-backend-wrapper.sh (Dockerfile copies
    #     it to ./scripts/), so the old /app/rust-backend-wrapper.sh was a stray
    #     file nothing executed.
    local config_map=(
        "supervisord.dev.conf:/app/supervisord.dev.conf"
        "nginx.dev.conf:/etc/nginx/nginx.conf"
        "scripts/dev-entrypoint.sh:/app/dev-entrypoint.sh"
        "scripts/rust-backend-wrapper.sh:/app/scripts/rust-backend-wrapper.sh"
        # ADR-2008: the wrapper sources this; patch the pair or the wrapper runs
        # against a stale inventory.
        "scripts/lib/build-inputs.sh:/app/scripts/lib/build-inputs.sh"
        # ADR-2008 (2026-10-07): the entrypoint, wrapper and dev-inputs-sync
        # program all run this; patch it with them.
        "scripts/lib/dev-inputs.sh:/app/scripts/lib/dev-inputs.sh"
    )

    for mapping in "${config_map[@]}"; do
        local src="${PROJECT_ROOT}/${mapping%%:*}"
        local dst="${mapping##*:}"
        if [[ -f "$src" ]]; then
            docker cp "$src" "${container_name}:${dst}" 2>/dev/null && ((patches++)) || true
        fi
    done

    if [[ $patches -gt 0 ]]; then
        success "Patched $patches config files — restarting container..."
        docker restart "$container_name"
    fi
}

# ADR-2008 (2026-10-07): publish the root build files (Cargo.toml, Cargo.lock,
# build.rs, Vite root files) into the gitignored .dev-inputs/, the only path of
# the checkout root the dev container mounts. Content-compared, copy-then-rename,
# stamped with the source commit. Must run before compose starts the dev service:
# the mount uses create_host_path: false.
sync_dev_inputs() {
    [[ "$ENVIRONMENT" == "dev" ]] || return 0
    if ! bash "$SCRIPT_DIR/lib/dev-inputs.sh" --publish "$PROJECT_ROOT"; then
        error "Could not publish root build files into $PROJECT_ROOT/.dev-inputs"
        exit 1
    fi
}

# The compose service behind $CONTAINER_NAME.
compose_service() {
    if [[ "$ENVIRONMENT" == "prod" ]]; then echo visionclaw-production; else echo visionclaw; fi
}

# sha256 of the app service's fully resolved compose config (mounts, env after
# .env interpolation, image, labels), computed with the hash label itself empty
# so the value does not depend on itself. Only the hash leaves this function:
# the resolved config contains secrets from .env.
compose_config_hash() {
    local config
    if ! config="$(VISIONCLAW_COMPOSE_HASH='' docker_compose config "$(compose_service)" 2>/dev/null)"; then
        error "docker compose config failed for $(compose_service); fix the compose file or env file first"
        return 1
    fi
    printf '%s\n' "$config" | sha256sum | cut -d' ' -f1
}

# The compose-hash label the running container was created with ('' if none).
container_compose_hash() {
    docker inspect --format '{{index .Config.Labels "visionclaw.compose-hash"}}' "$1" 2>/dev/null || true
}

# Restart only rust-backend in the running dev container after publishing the
# root files. The wrapper installs them, verifies the stamp, and rebuilds when a
# build input changed. The marker tells needs_recompile this deploy happened.
redeploy_backend() {
    sync_dev_inputs
    info "Restarting rust-backend in $CONTAINER_NAME (rebuilds if any build input changed)..."
    docker exec "$CONTAINER_NAME" supervisorctl -c /app/supervisord.dev.conf restart rust-backend
    touch "$PROJECT_ROOT/.dev-inputs/.redeployed"
    success "rust-backend restarted; follow the build with: tail -f /app/logs/rust.log (in the container) or ./scripts/launch.sh logs dev"
}

# `launch.sh redeploy dev`: the code-deploy path. No recreate, no container
# restart. Refuses when the compose config changed, since only a recreate (up)
# applies that.
redeploy_environment() {
    if [[ "$ENVIRONMENT" != "dev" ]]; then
        error "redeploy is dev-only: production runs a baked binary (use: ./scripts/launch.sh rebuild prod)"
        exit 1
    fi
    if ! is_container_running "$CONTAINER_NAME"; then
        error "$CONTAINER_NAME is not running: use ./scripts/launch.sh up dev"
        exit 1
    fi
    local hash
    hash="$(compose_config_hash)" || exit 1
    if [[ "$(container_compose_hash "$CONTAINER_NAME")" != "$hash" ]]; then
        error "The compose configuration changed since $CONTAINER_NAME was created; redeploy cannot apply mounts or environment."
        info "Run ./scripts/launch.sh up dev, which recreates it."
        exit 1
    fi
    redeploy_backend
}

# Check if source code changed (needs container restart to trigger recompile)
needs_recompile() {
    local container_name="$1"

    # If container isn't running, recompile is implicit on startup
    if ! docker ps --format '{{.Names}}' | grep -q "^${container_name}$"; then
        echo "false"
        return 1
    fi

    # Get container start time
    local container_started container_epoch
    container_started=$(docker inspect --format='{{.State.StartedAt}}' "$container_name" 2>/dev/null)
    if [[ -z "$container_started" ]]; then
        echo "true"
        return 0
    fi
    container_epoch=$(date -d "$container_started" +%s 2>/dev/null || echo 0)
    # A redeploy (rust-backend restart) since the container started counts too.
    local redeployed_epoch
    redeployed_epoch=$(stat -c %Y "$PROJECT_ROOT/.dev-inputs/.redeployed" 2>/dev/null || echo 0)
    [[ $redeployed_epoch -gt $container_epoch ]] && container_epoch=$redeployed_epoch

    # Rust build inputs come from the authoritative inventory (ADR-2008):
    # every *.rs, CUDA source, crate and root manifest, Cargo.lock and toolchain
    # file under src/ and crates/. The old inline globs saw src/*.rs and build.rs
    # only, so a merge that changed Cargo.toml, Cargo.lock or a crate left the
    # running binary in place.
    # shellcheck source=lib/build-inputs.sh
    . "$SCRIPT_DIR/lib/build-inputs.sh"
    local latest_source=0 candidate root_file
    for candidate in "$PROJECT_ROOT/src" "$PROJECT_ROOT/crates"; do
        local tree_latest
        tree_latest=$(latest_build_input_mtime "$candidate")
        [[ $tree_latest -gt $latest_source ]] && latest_source=$tree_latest
    done
    for root_file in Cargo.toml Cargo.lock build.rs; do
        candidate=$(stat -c %Y "$PROJECT_ROOT/$root_file" 2>/dev/null || echo 0)
        [[ $candidate -gt $latest_source ]] && latest_source=$candidate
    done

    # Client sources, as before. Vite root files (index.html, vite.config.ts,
    # tsconfig.json) need no restart: host-file-sync copies them in live.
    local latest_ts
    latest_ts=$(find "$PROJECT_ROOT/client/src" \( -name "*.ts" -o -name "*.tsx" \) -printf '%T@\n' 2>/dev/null | sort -n | tail -1 | cut -d. -f1)
    latest_ts=${latest_ts:-0}
    [[ $latest_ts -gt $latest_source ]] && latest_source=$latest_ts

    if [[ $latest_source -gt $container_epoch ]]; then
        echo "true"
        return 0
    fi

    echo "false"
    return 1
}

# Check if container is already running and healthy
is_container_running() {
    local container_name="$1"
    if docker ps --format '{{.Names}}' | grep -q "^${container_name}$"; then
        # Accept healthy, starting (healthcheck in progress = compiling), or no healthcheck
        local health=$(docker inspect --format='{{.State.Health.Status}}' "$container_name" 2>/dev/null || echo "none")
        if [[ "$health" == "healthy" ]] || [[ "$health" == "starting" ]] || [[ "$health" == "none" ]]; then
            return 0
        fi
    fi
    return 1
}

# Speech engines outlive individual app sessions. No implicit takeover of
# containers owned by another project, even when the caller requests both.
start_speech_engines() {
    local root="$PROJECT_ROOT/stratum/providers/speech" name service owner
    local -a services
    case "${STRATUM_SPEECH:-external}" in
        external) info "Speech engines managed externally" ; return 0 ;;
        tts) services=(pocket-tts) ;;
        asr) services=(speech-to-text) ;;
        both) services=(pocket-tts speech-to-text) ;;
        *) error "STRATUM_SPEECH must be external, tts, asr or both"; return 1 ;;
    esac
    local names
    names=$(docker ps -a --format '{{.Names}}') || return 1
    for service in "${services[@]}"; do
        name="$service"
        if [[ "$service" == speech-to-text ]]; then name=nemotron-asr; fi
        if grep -Fxq "$name" <<< "$names"; then
            owner=$(docker inspect --format '{{index .Config.Labels "com.docker.compose.project"}}/{{index .Config.Labels "com.docker.compose.service"}}' "$name") || return 1
            if [[ "$owner" != "stratum-speech/$service" ]]; then
                error "Another service owns $name. Use STRATUM_SPEECH=external until its planned cutover."
                return 1
            fi
        fi
    done
    docker compose -p stratum-speech -f "$root/compose.yaml" -f "$root/visionclaw.yaml" \
        up -d --wait --no-recreate "${services[@]}"
}

# Check before stopping or recreating anything. Never launch a provider with
# guessed weights or silently fall back to an external endpoint.
check_decision_route() {
    case "${STRATUM_DECISIONS:-external}" in
        external) return 0 ;;
        local) ;;
        *) error "STRATUM_DECISIONS must be external or local"; return 1 ;;
    esac
    local network=stratum-decisions_decisions engine facade
    if ! docker network inspect "$network" | jq -e '
        .[0] | .Internal == true and .Labels["com.docker.compose.project"] == "stratum-decisions"
        and .Labels["com.docker.compose.network"] == "decisions"' >/dev/null; then
        error "Local decisions require the private stratum-decisions network"
        return 1
    fi
    engine=$(docker ps -q --no-trunc --filter label=com.docker.compose.project=stratum-decisions \
        --filter label=com.docker.compose.service=engine --filter health=healthy) || return 1
    facade=$(docker ps -q --no-trunc --filter label=com.docker.compose.project=stratum-decisions \
        --filter label=com.docker.compose.service=facade --filter health=healthy) || return 1
    if [[ ! $engine =~ ^[a-f0-9]{64}$ || ! $facade =~ ^[a-f0-9]{64}$ ]] ||
        ! docker inspect "$engine" "$facade" | jq -e --arg net "$network" '
            .[0] as $engine | .[1] as $facade |
            ($engine.NetworkSettings.Networks | keys) == [$net] and
            ($engine.NetworkSettings.Networks[$net].Aliases | index("stratum-decision-facade") != null) and
            $facade.HostConfig.NetworkMode == ("container:" + $engine.Id)' >/dev/null; then
        error "Expected a healthy Stratum engine and facade sharing the private decision network"
        return 1
    fi
}

# Start environment
start_environment() {
    log "Starting $ENVIRONMENT environment..."
    start_speech_engines || return 1

    # ADR-2008 (2026-10-07): publish root build files before compose can start
    # the dev service, and label the service with its resolved config hash.
    sync_dev_inputs
    VISIONCLAW_COMPOSE_HASH="$(compose_config_hash)" || exit 1
    export VISIONCLAW_COMPOSE_HASH

    # A running container created from a different compose config (mounts,
    # environment, image) is recreated below; skipping it would leave the change
    # silently unapplied, which is what `up` used to do.
    local running=false
    if is_container_running "$CONTAINER_NAME"; then
        if [[ "$(container_compose_hash "$CONTAINER_NAME")" == "$VISIONCLAW_COMPOSE_HASH" ]]; then
            running=true
        else
            warning "Compose configuration changed since $CONTAINER_NAME was created — recreating it..."
        fi
    fi

    if [[ "$running" == true ]]; then
        local source_changed
        source_changed=$(needs_recompile "$CONTAINER_NAME") || true
        if [[ "$source_changed" == "true" ]] && [[ "$ENVIRONMENT" == "dev" ]]; then
            warning "Source code changes detected — redeploying rust-backend (no container restart)..."
            redeploy_backend
        elif [[ "$source_changed" == "true" ]]; then
            warning "Source code changes detected — restarting container to recompile..."
            docker_compose stop "$(compose_service)"
            docker_compose start "$(compose_service)"
            sleep 3
        else
            success "Container $CONTAINER_NAME is already running and healthy (no source changes)"
        fi

        echo ""
        show_service_urls
        echo ""
        info "Following logs... (Press Ctrl+C to exit)"
        echo ""

        # Set up cleanup trap for dev environment
        if [[ "$ENVIRONMENT" == "dev" ]]; then
            trap cleanup_dev INT TERM
        fi

        # Changing an optional profile does not change the app's config hash.
        local -a selected=()
        local profile
        for profile in codescape loom; do
            if [[ ",$COMPOSE_PROFILES," == *",$profile,"* ]]; then selected+=("$profile"); fi
        done
        if (( ${#selected[@]} )); then
            docker_compose up -d --no-deps "${selected[@]}" || return 1
        fi
        start_optional_sessions
        docker_compose logs -f
        return 0
    fi

    # Clean up any conflicting containers first
    cleanup_conflicts

    # Check if IMAGE rebuild is needed (Dockerfile/deps changed)
    local image_rebuild=$(needs_image_rebuild)

    if [[ "$image_rebuild" == "critical" ]]; then
        warning "Image-level changes detected (Dockerfile/deps) — rebuilding image..."
        build_containers
    elif [[ "$image_rebuild" == "config" ]] && [[ "$ENVIRONMENT" == "dev" ]]; then
        success "Config-only changes detected — will hot-patch after start (no image rebuild)"
    elif [[ "$image_rebuild" == "config" ]]; then
        warning "Config changes detected (prod) — rebuilding image..."
        build_containers
    elif ! docker images | grep -q "visionclaw"; then
        info "Container images not found. Building first..."
        build_containers
    else
        success "Using existing container image (source is volume-mounted, no image rebuild needed)"
    fi

    # Conditionally start cloudflared based on environment
    if [[ "$ENVIRONMENT" == "dev" ]]; then
        info "Development mode: Skipping cloudflared tunnel (local access only)"
        docker_compose up -d --remove-orphans

        # Wait for containers to be ready
        sleep 3

        # Hot-patch config files if they changed (avoids full image rebuild)
        if [[ "$image_rebuild" == "config" ]]; then
            hotpatch_config "$CONTAINER_NAME"
        fi

        success "Environment started in background"
        echo ""
        show_service_urls
        echo ""
        info "Following logs... (Press Ctrl+C to stop and cleanup)"
        echo ""

        # Set up cleanup trap for dev environment
        trap cleanup_dev INT TERM

        start_optional_sessions
        # Show logs and keep running
        docker_compose logs -f
    else
        if [[ "$PROD_INGRESS" == "tunnel" ]]; then
            info "Production mode: Starting cloudflared tunnel (VISIONCLAW_INGRESS=tunnel)"
        else
            info "Production mode: LAN-only ingress, no cloudflared (VISIONCLAW_INGRESS=lan)"
            # A tunnel left running from an earlier tunnel-mode start is not an
            # orphan to compose (the service is still defined), so remove it.
            COMPOSE_PROFILES="prod,tunnel" docker_compose rm --stop --force cloudflared >/dev/null 2>&1 || true
        fi
        docker_compose up -d --remove-orphans

        # Wait for containers to be ready
        sleep 3

        success "Environment started in background"
        echo ""
        show_service_urls
        echo ""
        start_optional_sessions
        info "View logs with: ${GREEN}./launch.sh logs $ENVIRONMENT${NC}"
        info "Stop with: ${GREEN}./launch.sh down $ENVIRONMENT${NC}"
    fi
}

# Stop environment
stop_environment() {
    log "Stopping $ENVIRONMENT environment..."
    if [[ "$ENVIRONMENT" == "prod" ]]; then
        # Include the tunnel profile whatever the ingress, so a host switched
        # from tunnel to LAN does not strand a running cloudflared (ADR-2119).
        COMPOSE_PROFILES="prod,tunnel" docker_compose down --remove-orphans
    else
        docker_compose down --remove-orphans
    fi
    success "Environment stopped"
}

# Restart environment
restart_environment() {
    log "Restarting $ENVIRONMENT environment..."
    stop_environment
    sleep 2
    start_environment
}

# Restart agent container (agentic-workstation)
restart_agent_container() {
    log "Restarting agentic-workstation container..."

    # Check if agent compose file exists
    if [[ ! -f "$AGENT_COMPOSE_FILE" ]]; then
        error "Agent compose file not found: $AGENT_COMPOSE_FILE"
        exit 1
    fi

    # Check if container is running
    if docker ps --format '{{.Names}}' | grep -q "^${AGENT_CONTAINER}$"; then
        info "Stopping $AGENT_CONTAINER..."
        docker stop "$AGENT_CONTAINER"
        docker rm "$AGENT_CONTAINER"
    else
        warning "Container $AGENT_CONTAINER is not running"
    fi

    # Ensure comfyui container is reachable from visionclaw_network network
    # (comfyui may live on a different network; connect it at runtime without build changes)
    local RAGFLOW_NET="${EXTERNAL_NETWORK:-visionclaw_network}"
    if docker ps --format '{{.Names}}' | grep -q "^comfyui$"; then
        if ! docker inspect comfyui --format '{{range $k,$v := .NetworkSettings.Networks}}{{$k}} {{end}}' 2>/dev/null | grep -q "$RAGFLOW_NET"; then
            info "Connecting comfyui to $RAGFLOW_NET for agentic-workstation access..."
            docker network connect "$RAGFLOW_NET" comfyui && \
                success "comfyui connected to $RAGFLOW_NET (reachable at comfyui:3000 enhanced API, comfyui:8188 standard)" || \
                warning "Could not connect comfyui to $RAGFLOW_NET (container will use host.docker.internal fallback)"
        else
            success "comfyui already on $RAGFLOW_NET"
        fi
    else
        warning "comfyui container not running - ComfyUI integration will be unavailable"
    fi

    # Start the agent container
    info "Starting $AGENT_CONTAINER..."
    cd "$PROJECT_ROOT/multi-agent-docker"

    # Load .env from multi-agent-docker
    if [[ -f ".env" ]]; then
        set -a
        source .env
        set +a
    fi

    docker compose -f docker-compose.unified.yml up -d

    # Wait for container to start
    sleep 3

    # Check if container started successfully
    if docker ps --format '{{.Names}}' | grep -q "^${AGENT_CONTAINER}$"; then
        success "Container $AGENT_CONTAINER restarted successfully"
        echo ""
        info "Services available:"
        echo "  ${GREEN}SSH:${NC}            ssh devuser@localhost -p 2222"
        echo "  ${GREEN}VNC:${NC}            localhost:5901"
        echo "  ${GREEN}code-server:${NC}    http://localhost:8080"
        echo "  ${GREEN}Management API:${NC} http://localhost:9090"
        echo "  ${GREEN}ComfyUI API:${NC}    http://comfyui:3000 (enhanced) | http://comfyui:8188 (standard)"
        echo ""
        info "View logs with: docker logs -f $AGENT_CONTAINER"
    else
        error "Failed to start $AGENT_CONTAINER"
        docker compose -f docker-compose.unified.yml logs --tail=50
        exit 1
    fi
}

# Rebuild agent container (agentic-workstation) with no cache
# Canonical build with GPU verification, ComfyUI, CachyOS builds, and skills validation
rebuild_agent_container() {
    local SKIP_COMFYUI=false
    local BUILD_COMFYUI_FULL=false
    local SKIP_CACHYOS=false

    # Parse additional flags
    for arg in "$@"; do
        case "$arg" in
            --skip-comfyui) SKIP_COMFYUI=true ;;
            --comfyui-full) BUILD_COMFYUI_FULL=true ;;
            --skip-cachyos) SKIP_CACHYOS=true ;;
        esac
    done

    echo -e "${GREEN}╔══════════════════════════════════════════════════════════════════╗${NC}"
    echo -e "${GREEN}║   AGENTIC WORKSTATION v3.0.0 - Canonical Build System            ║${NC}"
    echo -e "${GREEN}║   Claude Flow V3 | 62+ Skills | Multi-Agent Orchestration        ║${NC}"
    echo -e "${GREEN}╚══════════════════════════════════════════════════════════════════╝${NC}"
    echo ""

    # Check if agent compose file exists
    if [[ ! -f "$AGENT_COMPOSE_FILE" ]]; then
        error "Agent compose file not found: $AGENT_COMPOSE_FILE"
        exit 1
    fi

    # Change to multi-agent-docker directory
    cd "$PROJECT_ROOT/multi-agent-docker"

    # Check for .env file
    if [[ ! -f .env ]]; then
        warning ".env file not found"
        if [[ -f env.example ]]; then
            info "Creating from env.example..."
            cp env.example .env
            success "Created .env from template"
            warning "IMPORTANT: Edit .env and add your API keys before continuing!"
            read -p "Press Enter to continue (or Ctrl+C to exit and edit .env)..."
        else
            error "env.example not found"
            exit 1
        fi
    fi

    # Load .env
    set -a
    source .env
    set +a

    # Verify skills exist
    log "Verifying skills..."
    local skills_dir="skills"
    if [[ -d "$skills_dir/docker-manager" ]]; then
        success "Docker Manager skill found"
    else
        warning "Docker Manager skill not found"
    fi
    if [[ -d "$skills_dir/chrome-devtools" ]]; then
        success "Chrome DevTools skill found"
    else
        warning "Chrome DevTools skill not found"
    fi
    echo ""

    # Check/create ragflow network
    log "Checking visionclaw_network network..."
    if ! docker network inspect visionclaw_network >/dev/null 2>&1; then
        info "Creating visionclaw_network network..."
        docker network create visionclaw_network
        success "Network created"
    else
        success "Network exists"
    fi
    echo ""

    # Stop and remove existing container
    if docker ps -a --format '{{.Names}}' | grep -q "^${AGENT_CONTAINER}$"; then
        info "Stopping and removing $AGENT_CONTAINER..."
        docker stop "$AGENT_CONTAINER" 2>/dev/null || true
        docker rm "$AGENT_CONTAINER" 2>/dev/null || true
    fi

    # Build with no cache
    log "[1/4] Building Agentic Workstation Docker image..."
    export DOCKER_BUILDKIT=1
    export COMPOSE_DOCKER_CLI_BUILD=1
    docker compose -f docker-compose.unified.yml build --no-cache

    # Start the container
    log "[2/4] Launching Agentic Workstation..."
    docker compose -f docker-compose.unified.yml up -d

    log "[3/4] Waiting for services to start..."
    sleep 10

    # Check services
    echo ""
    log "Service Status:"
    docker exec "$AGENT_CONTAINER" /opt/venv/bin/supervisorctl status 2>/dev/null || warning "Could not get service status"

    echo ""
    echo "========================================"
    echo "  GPU VERIFICATION"
    echo "========================================"
    echo ""

    # Test GPU access
    log "Testing NVIDIA GPU access..."
    docker exec "$AGENT_CONTAINER" nvidia-smi --query-gpu=name,memory.total --format=csv,noheader 2>/dev/null || \
        warning "GPU not accessible - check NVIDIA runtime configuration"

    echo ""
    log "Testing PyTorch CUDA..."
    docker exec "$AGENT_CONTAINER" /opt/venv/bin/python3 -c "
import torch
print(f'PyTorch version: {torch.__version__}')
print(f'CUDA available: {torch.cuda.is_available()}')
if torch.cuda.is_available():
    print(f'CUDA version: {torch.version.cuda}')
    print(f'GPU count: {torch.cuda.device_count()}')
    for i in range(torch.cuda.device_count()):
        print(f'  GPU {i}: {torch.cuda.get_device_name(i)}')
else:
    print('WARNING: PyTorch cannot access CUDA')
    print('   Image generation will be CPU-only and very slow')
" 2>/dev/null || warning "PyTorch test failed"

    echo ""
    log "Testing ComfyUI installation..."
    if docker exec "$AGENT_CONTAINER" test -d /home/devuser/ComfyUI 2>/dev/null; then
        success "ComfyUI installed at /home/devuser/ComfyUI"
        if docker exec "$AGENT_CONTAINER" test -f /home/devuser/ComfyUI/models/checkpoints/flux1-schnell-fp8.safetensors 2>/dev/null; then
            success "FLUX model downloaded"
        else
            warning "FLUX model not found - will download on first use"
        fi
    else
        warning "ComfyUI not installed"
    fi

    # ComfyUI deployment
    echo ""
    echo "========================================"
    echo "  COMFYUI STANDALONE DEPLOYMENT"
    echo "========================================"
    echo ""

    if [[ "$SKIP_COMFYUI" == "true" ]]; then
        info "Skipping standalone ComfyUI deployment (--skip-comfyui flag)"
    elif [[ "$BUILD_COMFYUI_FULL" == "true" ]]; then
        log "[4/4] Building ComfyUI with full open3d support..."
        warning "This will take 30-60 minutes!"
        if [[ -f "comfyui/build-comfyui.sh" ]]; then
            cd comfyui && ./build-comfyui.sh && cd ..
        else
            warning "comfyui/build-comfyui.sh not found, skipping"
        fi
    else
        log "[4/4] Checking ComfyUI standalone container..."
        if docker ps -a | grep -q "^comfyui"; then
            if docker exec comfyui python3 -c "import open3d; print(open3d.__version__)" 2>/dev/null | grep -q "stub"; then
                success "ComfyUI already running with open3d stub"
                info "To rebuild with full open3d: ./scripts/launch.sh rebuild-agent --comfyui-full"
            else
                info "ComfyUI running (open3d status unknown)"
            fi
        else
            info "Standalone ComfyUI container not found"
            info "To deploy: cd multi-agent-docker/comfyui && ./build-comfyui.sh"
        fi
    fi

    # Build VisionClaw CachyOS containers
    if [[ "$SKIP_CACHYOS" != "true" ]]; then
        echo ""
        echo "========================================"
        echo "  VISIONCLAW CACHYOS BUILD"
        echo "========================================"
        echo ""
        log "Building CachyOS-aligned VisionClaw containers..."

        if [[ -f "comfyui/Dockerfile.cachyos" ]]; then
            log "[VF-1/2] Building ComfyUI (CachyOS aligned)..."
            docker build -f comfyui/Dockerfile.cachyos -t comfyui-cachyos:latest . 2>/dev/null || warning "ComfyUI CachyOS build failed"
        else
            warning "comfyui/Dockerfile.cachyos not found, skipping"
        fi

        if [[ -f "claude-zai/Dockerfile.cachyos" ]]; then
            log "[VF-2/2] Building Claude-ZAI (CachyOS aligned)..."
            docker build -f claude-zai/Dockerfile.cachyos -t claude-zai-cachyos:latest . 2>/dev/null || warning "Claude-ZAI CachyOS build failed"
        else
            warning "claude-zai/Dockerfile.cachyos not found, skipping"
        fi

        success "VisionClaw CachyOS builds complete"
        echo ""
        info "CUDA Compatibility (all containers):"
        echo "  - CUDA Path: /opt/cuda"
        echo "  - CUDA Version: 13.1"
        echo "  - PTX Binary: /opt/cuda/bin/ptxas"
        echo "  - Libraries: /opt/cuda/lib64"
    fi

    echo ""
    echo "========================================"
    echo "  DEPLOYMENT COMPLETE"
    echo "========================================"
    echo ""

    # Verify skills installation in container
    log "Verifying skills installation..."
    if docker exec "$AGENT_CONTAINER" test -f /home/devuser/.claude/skills/docker-manager/SKILL.md 2>/dev/null; then
        success "Docker Manager skill installed"
    else
        warning "Docker Manager skill not found in container"
    fi
    if docker exec "$AGENT_CONTAINER" test -f /home/devuser/.claude/skills/chrome-devtools/SKILL.md 2>/dev/null; then
        success "Chrome DevTools skill installed"
    else
        warning "Chrome DevTools skill not found in container"
    fi

    # Verify Docker socket
    if docker exec "$AGENT_CONTAINER" test -S /var/run/docker.sock 2>/dev/null; then
        success "Docker socket mounted"
    else
        warning "Docker socket not found - Docker Manager will not work"
    fi

    echo ""
    echo "========================================"
    echo "  ACCESS INFORMATION"
    echo "========================================"
    echo ""
    echo -e "${GREEN}Agentic Workstation:${NC}"
    echo "  SSH:         ssh -p 2222 devuser@localhost  (password: turboflow)"
    echo "  VNC:         vnc://localhost:5901           (password: turboflow)"
    echo "  code-server: http://localhost:8080"
    echo "  API:         http://localhost:9090/health"
    echo "  Swagger:     http://localhost:9090/documentation"
    echo ""

    # Check ComfyUI standalone status
    if docker ps | grep -q "comfyui"; then
        echo -e "${GREEN}ComfyUI Standalone:${NC}"
        echo "  Web UI:      http://localhost:8188"
        echo "  Container:   comfyui"
        local open3d_ver=$(docker exec comfyui python3 -c "import open3d; print(open3d.__version__)" 2>/dev/null || echo "not installed")
        echo "  open3d:      $open3d_ver"
        echo ""
    fi

    echo -e "${GREEN}Management Commands:${NC}"
    echo "  View logs:   docker compose -f multi-agent-docker/docker-compose.unified.yml logs -f"
    echo "  Stop:        docker compose -f multi-agent-docker/docker-compose.unified.yml down"
    echo "  Shell:       docker exec -it $AGENT_CONTAINER zsh"
    echo ""
    echo -e "${GREEN}Build Options:${NC}"
    echo "  ./scripts/launch.sh rebuild-agent              # Standard build"
    echo "  ./scripts/launch.sh rebuild-agent --skip-comfyui  # Skip ComfyUI check"
    echo "  ./scripts/launch.sh rebuild-agent --comfyui-full  # Full open3d (30-60 min)"
    echo "  ./scripts/launch.sh rebuild-agent --skip-cachyos  # Skip CachyOS builds"
    echo ""
    echo "All containers use CachyOS v3 base for binary compatibility"
    echo "  CUDA: /opt/cuda (v13.1) | PTX: /opt/cuda/bin/ptxas"
    echo ""
}

# Show logs
show_logs() {
    log "Showing logs for $ENVIRONMENT environment..."
    info "Press Ctrl+C to exit log view"
    echo ""
    docker_compose logs -f
}

# Open shell
open_shell() {
    log "Opening interactive shell in $ENVIRONMENT container..."

    if ! docker ps | grep -q "$CONTAINER_NAME"; then
        error "Container is not running. Start it first with: ./launch.sh up $ENVIRONMENT"
        exit 1
    fi

    info "Entering container shell..."
    docker exec -it "$CONTAINER_NAME" /bin/bash || docker exec -it "$CONTAINER_NAME" /bin/sh
}

# Show status
show_status() {
    log "Container status for $ENVIRONMENT environment:"
    echo ""
    docker_compose ps
    echo ""

    if docker ps -q -f name="$CONTAINER_NAME" &> /dev/null; then
        show_service_urls

        # Show resource usage
        echo ""
        log "Resource usage:"
        docker stats --no-stream --format "table {{.Name}}\t{{.CPUPerc}}\t{{.MemUsage}}" | grep "$CONTAINER_NAME" || true
    else
        warning "Container is not running"
        info "Start with: ${GREEN}./launch.sh up $ENVIRONMENT${NC}"
    fi
}

# Show service URLs
show_service_urls() {
    log "Service URLs:"

    if [[ "$ENVIRONMENT" == "dev" ]]; then
        echo "  ${GREEN}Web UI:${NC}        http://localhost:${DEV_NGINX_PORT:-3001}"
        echo "  ${GREEN}API (direct):${NC}  http://localhost:${API_PORT:-4000}"
    else
        echo "  ${GREEN}Web UI:${NC}        http://localhost:${PROD_API_PORT:-3001}"
        if [[ "$PROD_INGRESS" == "lan" ]]; then
            echo "  ${GREEN}Ingress:${NC}       LAN only; headsets use XR_BACKEND_WS=ws://<this-host>:${PROD_API_PORT:-3001}"
        fi
    fi

    if [[ "$ENVIRONMENT" == "dev" ]]; then
        echo "  ${GREEN}WebSocket:${NC}     ws://localhost:${API_PORT:-4000}/ws"
    else
        echo "  ${GREEN}WebSocket:${NC}     ws://localhost:${PROD_API_PORT:-3001}/ws"
    fi
    echo "  ${GREEN}Claude Flow:${NC}   tcp://localhost:9500"

    # Check for cloudflared tunnel
    if docker ps 2>/dev/null | grep -q cloudflared-tunnel; then
        echo ""
        success "Cloudflared tunnel: Active"
        echo "  ${GREEN}Public URL:${NC}    https://${PUBLIC_HOSTNAME:-junkiejarvis.com}"
    fi
}

# Clean everything
clean_all() {
    warning "This will remove ALL VisionClaw containers, volumes, and images"
    echo ""
    read -p "Are you sure you want to continue? (yes/no): " -r
    echo

    if [[ "$REPLY" == "yes" ]]; then
        log "Cleaning all VisionClaw resources..."

        # Stop and remove conflicting containers
        cleanup_conflicts

        # Stop all containers for both environments
        # prod,tunnel: reach cloudflared whatever the ingress (ADR-2119).
        for env in dev prod,tunnel; do
            export COMPOSE_PROFILES="$env"
            log "Stopping profiles: $env..."
            docker_compose down -v --remove-orphans 2>/dev/null || true
        done

        # Remove VisionClaw volumes (including those from different project names)
        log "Removing VisionClaw volumes..."
        docker volume ls --format '{{.Name}}' | grep -E '(visionclaw|ar-ai-knowledge-graph)' | xargs -r docker volume rm -f 2>/dev/null || true

        # Remove images
        log "Removing VisionClaw images..."
        docker images | grep -E '(visionclaw|ar-ai-knowledge-graph)' | awk '{print $3}' | xargs -r docker rmi -f || true

        # Clean build cache
        log "Cleaning build cache..."
        docker builder prune -f

        success "Cleanup complete - all VisionClaw resources removed"
    else
        info "Cleanup cancelled"
    fi
}

# Show banner
# ---------------------------------------------------------------------------
# Optional sidecars: chosen at launch, default = what was chosen last time.
# Codescape is a Compose profile. Blender and QGIS start per installation.
# ---------------------------------------------------------------------------
SIDECAR_IDS=(codescape blender isaac-sim qgis loom)
sidecar_label() {
    case "$1" in
        codescape) echo "Codescape     code-graph viewer, :${CODESCAPE_PORT:-4100}" ;;
        blender)   echo "Blender       private scene session" ;;
        qgis)      echo "QGIS          private map session" ;;
        isaac-sim) echo "Isaac Sim     check local image and GPU for finite jobs" ;;
    esac
}
declare -A SIDECAR_ON=()
SIDECAR_STATE_FILE="${LAUNCH_SIDECAR_STATE:-$PROJECT_ROOT/.launch-sidecars}"

sidecar_known() {
    local id
    for id in "${SIDECAR_IDS[@]}"; do [[ "$id" == "$1" ]] && return 0; done
    return 1
}

# Defaults: the saved choice, else everything off.
sidecar_state_load() {
    local id line key val
    for id in "${SIDECAR_IDS[@]}"; do SIDECAR_ON[$id]=0; done
    [[ -f "$SIDECAR_STATE_FILE" ]] || return 0
    # Parsed, never sourced: the file is data.
    while IFS= read -r line || [[ -n "$line" ]]; do
        key="${line%%=*}"; val="${line#*=}"
        if sidecar_known "$key" && [[ "$val" == "0" || "$val" == "1" ]]; then
            SIDECAR_ON[$key]="$val"
        fi
    done < "$SIDECAR_STATE_FILE"
}

sidecar_state_save() {
    local id tmp="$SIDECAR_STATE_FILE.tmp.$$"
    { for id in "${SIDECAR_IDS[@]}"; do echo "$id=${SIDECAR_ON[$id]}"; done; } > "$tmp" \
        && mv "$tmp" "$SIDECAR_STATE_FILE"
}

# "a,b" or "none" -> state. Unknown names are an error, not silently ignored.
sidecar_apply_list() {
    local list="$1" id item
    for id in "${SIDECAR_IDS[@]}"; do SIDECAR_ON[$id]=0; done
    [[ "$list" == "none" || -z "$list" ]] && return 0
    local IFS=','
    for item in $list; do
        if ! sidecar_known "$item"; then
            error "Unknown sidecar '$item' (known: ${SIDECAR_IDS[*]})"
            return 1
        fi
        SIDECAR_ON[$item]=1
    done
}

# Pure key handler so it can be tested: sets SIDECAR_CURSOR and toggles state.
# Keys: up/k, down/j, space/x toggle, a all, n none, enter/q done (returns 1).
SIDECAR_CURSOR=0
sidecar_menu_key() {
    local key="$1" count=${#SIDECAR_IDS[@]} id i
    case "$key" in
        UP|k)   SIDECAR_CURSOR=$(( (SIDECAR_CURSOR + count - 1) % count )) ;;
        DOWN|j) SIDECAR_CURSOR=$(( (SIDECAR_CURSOR + 1) % count )) ;;
        " "|x)  id="${SIDECAR_IDS[$SIDECAR_CURSOR]}"; SIDECAR_ON[$id]=$(( 1 - SIDECAR_ON[$id] )) ;;
        a)      for i in "${SIDECAR_IDS[@]}"; do SIDECAR_ON[$i]=1; done ;;
        n)      for i in "${SIDECAR_IDS[@]}"; do SIDECAR_ON[$i]=0; done ;;
        ENTER|q) return 1 ;;
    esac
    return 0
}

sidecar_menu_render() {
    local i id mark
    for i in "${!SIDECAR_IDS[@]}"; do
        id="${SIDECAR_IDS[$i]}"
        [[ "${SIDECAR_ON[$id]}" == "1" ]] && mark="(*)" || mark="( )"
        if [[ "$i" == "$SIDECAR_CURSOR" ]]; then
            printf '\r\033[K  %b>%b %s %s\n' "$GREEN" "$NC" "$mark" "$(sidecar_label "$id")"
        else
            printf '\r\033[K    %s %s\n' "$mark" "$(sidecar_label "$id")"
        fi
    done
}

# LAUNCH_SIDECAR_TIMEOUT seconds (default 15; 0 = wait forever) before the saved
# choice is applied. A tmux pane is a real pty, so without this an agent that
# sends './scripts/launch.sh up dev' would wait on the menu indefinitely. The
# first keypress cancels the countdown.
sidecar_menu() {
    local key rest rc lines=${#SIDECAR_IDS[@]} timeout="${LAUNCH_SIDECAR_TIMEOUT:-15}"
    local -a tflag=()
    [[ "$timeout" =~ ^[0-9]+$ ]] || timeout=15
    (( timeout > 0 )) && tflag=(-t "$timeout")
    echo -e "${CYAN}Optional sidecars${NC}  (default = last time)"
    if (( timeout > 0 )); then
        echo -e "  ${BLUE}continuing with these in ${timeout}s; press any key to choose${NC}"
    fi
    echo -e "  ${BLUE}up/down or j/k move, space toggles, a all, n none, enter confirms${NC}"
    sidecar_menu_render
    while true; do
        if IFS= read -rsn1 "${tflag[@]}" key < /dev/tty; then rc=0; else rc=$?; fi
        if (( rc > 128 )); then
            echo -e "  ${BLUE}no input: using the saved choice${NC}"
            break
        elif (( rc != 0 )); then
            break    # EOF on the terminal
        fi
        tflag=()     # someone is here: wait as long as they need
        if [[ "$key" == $'\e' ]]; then
            IFS= read -rsn2 -t 0.1 rest < /dev/tty || true
            case "$rest" in '[A') key=UP ;; '[B') key=DOWN ;; *) key="" ;; esac
        elif [[ -z "$key" ]]; then
            key=ENTER
        fi
        if sidecar_menu_key "$key"; then :; else break; fi
        printf '\033[%dA' "$lines"
        sidecar_menu_render
    done
}

# Decide the sidecar set for this launch, then project it into the environment.
select_sidecars() {
    sidecar_state_load
    if [[ -n "$SIDECARS_FLAG" ]]; then
        sidecar_apply_list "$SIDECARS_FLAG" || exit 1
        sidecar_state_save
    elif [[ "$SIDECAR_PROMPT" == "true" && -t 0 && -t 1 && -r /dev/tty ]]; then
        sidecar_menu
        sidecar_state_save
    else
        info "Sidecars (last time's choice): $(sidecar_summary)"
    fi
    # Internal hand-off to set_environment_vars; always overwritten, never an input.
    export CODESCAPE="${SIDECAR_ON[codescape]}"
}

sidecar_summary() {
    local id out=()
    for id in "${SIDECAR_IDS[@]}"; do [[ "${SIDECAR_ON[$id]}" == "1" ]] && out+=("$id"); done
    (( ${#out[@]} )) && echo "${out[*]}" || echo "none"
}

# Deselecting never stops a service. A session can hold unsaved work.
start_optional_sessions() {
    local id
    for id in blender qgis; do
        if [[ "${SIDECAR_ON[$id]:-0}" == 1 ]]; then
            "$PROJECT_ROOT/stratum/providers/model-broker/sessions/start.sh" "$id" ||
                warning "  - $id unavailable. Check the private session configuration. Main stack unaffected."
        fi
    done
    if [[ "${SIDECAR_ON[isaac-sim]:-0}" == 1 ]]; then
        stratum-isaac preflight ||
            warning "  - Isaac Sim preflight failed. Check the operator installation. Main stack unaffected."
    fi
}

show_banner() {
    echo -e "${GREEN}╔════════════════════════════════════════════════════════════╗${NC}"
    echo -e "${GREEN}║         VisionClaw Unified Launcher                        ║${NC}"
    echo -e "${GREEN}║  Command:     ${CYAN}$(printf '%-42s' "$COMMAND")${GREEN}║${NC}"
    echo -e "${GREEN}║  Environment: ${YELLOW}$(printf '%-42s' "$ENVIRONMENT")${GREEN}║${NC}"
    echo -e "${GREEN}╚════════════════════════════════════════════════════════════╝${NC}"
    echo ""
}

# Main execution
main() {
    # Validate inputs
    validate_command
    validate_environment

    # Show banner
    show_banner

    # Load configuration
    load_env_config
    # Sidecars are a dev-stack choice; codescape's compose profile is dev-only.
    if [[ "$ENVIRONMENT" == "dev" && "$COMMAND" =~ ^(up|restart)$ ]]; then
        select_sidecars
    fi
    set_environment_vars
    if [[ "$COMMAND" == up || "$COMMAND" == restart ]]; then
        check_decision_route || return 1
    fi

    # Execute command
    case "$COMMAND" in
        up)
            check_prerequisites
            detect_dind
            detect_gpu
            if [[ "$WITH_AGENT" == "true" ]]; then
                info "Starting with --with-agent flag"
                restart_agent_container
                echo ""
            fi
            start_environment
            ;;
        down)
            stop_environment
            ;;
        build)
            check_prerequisites
            detect_dind
            detect_gpu
            build_containers
            ;;
        rebuild)
            check_prerequisites
            detect_dind
            detect_gpu
            # Explicit rebuild: clean all cargo caches and --no-cache image build
            clean_cargo_volumes
            build_containers
            ;;
        logs)
            show_logs
            ;;
        shell)
            open_shell
            ;;
        restart)
            check_prerequisites
            detect_dind
            detect_gpu
            if [[ "$WITH_AGENT" == "true" ]]; then
                info "Restarting with --with-agent flag"
                restart_agent_container
                echo ""
            fi
            restart_environment
            ;;
        restart-agent)
            check_prerequisites
            restart_agent_container
            ;;
        redeploy)
            # Same env resolution as `up`, so the compose hash compares like
            # for like.
            check_prerequisites
            detect_dind
            detect_gpu
            redeploy_environment
            ;;
        rebuild-agent)
            check_prerequisites
            detect_gpu
            rebuild_agent_container "$@"
            ;;
        status)
            show_status
            ;;
        clean)
            clean_all
            ;;
    esac
}

# Run main function (tests source this file with LAUNCH_SH_NO_MAIN=1 to reach
# the helper functions without launching anything).
if [[ "${LAUNCH_SH_NO_MAIN:-0}" != "1" ]]; then
    main
fi
