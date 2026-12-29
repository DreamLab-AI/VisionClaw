---
title: Troubleshooting Guide
description: > [Guides](../README.md) > Troubleshooting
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


# Troubleshooting Guide

 > [Guides](../README.md) > Troubleshooting

Comprehensive troubleshooting guide for VisionClaw, covering installation, deployment, runtime issues, and system recovery. Start and rebuild the stack with `./scripts/launch.sh`; the Compose file is `docker-compose.unified.yml`.

The commands below are for the development stack: container `visionclaw_container`, service `visionclaw`, profile `dev`. For production use `visionclaw_prod_container`, `visionclaw-production` and `prod`. Run them in the repository root. `docker compose` by itself reads `.env`, not the `.env.dev` or `.env.prod` that the launcher loads: if your settings are there, add `--env-file .env.dev` or `--env-file .env.prod`.

## Quick Reference - Common Issues

| Symptom | Likely Cause | Quick Fix |
|---------|-------------|-----------|
| Container exits immediately | Port conflict or misconfiguration | Check logs: `docker logs <container>` |
| GPU not detected | NVIDIA toolkit missing | Install nvidia-container-toolkit |
| Connection refused | Service not started | `./scripts/launch.sh restart <env>` |
| Out of memory | Resource limits too low | Increase Docker memory limits |
| WebXR not working | HTTPS required | Enable SSL in configuration |
| Kokoro/Whisper unavailable | Network configuration | Run: `./scripts/fix-kokoro-network.sh` |

## Table of Contents

1. [Installation Issues](#installation-issues)
2. 
3. [Agent System Issues](#agent-system-issues)
4. [Performance Problems](#performance-problems)
5. 
6. 
7. [XR/VR Issues](#xrvr-issues)
8. [External Services](#external-services)
9. [Diagnostic Tools](#diagnostic-tools)
10. [Recovery Procedures](#recovery-procedures)

---

## Installation Issues

### Docker Installation Problems

**Problem**: Docker not found or not running

**Solution**:
```bash
# Ubuntu/Debian - Install Docker
sudo apt-get update
sudo apt-get install -y docker.io
# The launcher needs the Compose plugin ("docker compose"):
# https://docs.docker.com/compose/install/linux/
sudo systemctl start docker
sudo systemctl enable docker

# Add user to docker group
sudo usermod -aG docker $USER
newgrp docker

# Verify installation
docker --version
docker compose version
```

**Prevention**:
- Always verify Docker is running before starting VisionClaw
- Add Docker to system startup services
- Use Docker Desktop on macOS/Windows for easier management

---

**Problem**: Docker Compose version mismatch

**Solution**:
```bash
# The launcher uses the Compose plugin, not the old docker-compose program
docker compose version

# Missing or too old: install the plugin
# https://docs.docker.com/compose/install/linux/
```

**Prevention**: Pin Docker Compose version in CI/CD pipelines

---

### Permission Issues

**Problem**: Permission denied when accessing Docker socket

**Solution**:
```bash
# Temporary fix (session only)
sudo chmod 666 /var/run/docker.sock

# Permanent fix - add user to docker group
sudo usermod -aG docker $USER
newgrp docker

# Verify group membership
groups $USER
```

**Diagnostic**:
```bash
# Check socket permissions
ls -la /var/run/docker.sock

# Test Docker access without sudo
docker ps
```

**Prevention**: Always add users to docker group during initial setup

---

**Problem**: Volume mount permission errors

**Solution**:
```bash
# Fix ownership of mounted directories
sudo chown -R $USER:$USER ./workspace ./data ./logs

```

**Diagnostic**:
```bash
# Check directory permissions
ls -la ./workspace
stat ./workspace

```

**Prevention**: Use consistent UID/GID mapping in docker-compose.unified.yml

---

### Dependency Problems

**Problem**: Missing system dependencies

**Solution**:
```bash
# Ubuntu/Debian
sudo apt-get install -y \
    build-essential \
    curl \
    git \
    python3-pip \
    python3-venv \
    nodejs \
    npm \
    pkg-config \
    libssl-dev

# Install Rust (required for GPU kernels)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source $HOME/.cargo/env

# Verify installations
node --version
npm --version
cargo --version
python3 --version
```

**Diagnostic**:
```bash
# Check for missing libraries
ldd /path/to/binary

# Check Python packages
pip3 list
```

**Prevention**: Use Docker containers to ensure consistent dependencies

---

## Docker & Container Issues

### Container Won't Start

**Problem**: Container exits immediately after starting

**Solution**:
```bash
# Check container logs
docker logs visionclaw_container

# Check exit code
docker ps -a --format "table {{.Names}}\t{{.Status}}\t{{.Ports}}"

# Debug with interactive shell
docker compose -f docker-compose.unified.yml --profile dev run --rm --entrypoint /bin/bash visionclaw

# Check container configuration
docker inspect visionclaw_container
```

**Diagnostic Commands**:
```bash
# View last 100 log lines
docker logs --tail 100 visionclaw_container

# Follow logs in real-time
docker logs -f visionclaw_container

# Check container events
docker events --filter container=visionclaw_container
```

**Common Causes**:
- Port already in use → Change port in docker-compose.unified.yml
- Missing environment variables → Check .env file
- Volume mount errors → Verify paths exist and permissions are correct
- Entrypoint script errors → Check script syntax and permissions

**Prevention**:
- Use health checks in docker-compose.unified.yml
- Validate configuration before deployment
- Test with `docker compose -f docker-compose.unified.yml --profile dev config --quiet`

### Startup Failure Decision Tree

```mermaid
flowchart TD
    A[Container won't start] --> B{Check exit code\ndocker ps -a}
    B --> C[Exit 0 immediately] --> D{Check entrypoint\nscript}
    D --> E[Script syntax error] --> F[Fix script, rebuild image]
    D --> G[Missing CMD/ENTRYPOINT] --> H[Update Dockerfile]
    B --> I[Exit 1 - error] --> J{Read logs\ndocker logs}
    J --> K[Port already in use\nEADDRINUSE] --> L[Change port in\ndocker-compose.unified.yml]
    J --> M[Missing env var] --> N[Check .env file\nadd missing variable]
    J --> O[Volume mount error\nEACCES/ENOENT] --> P[Fix path & permissions\nchown -R 1000:1000]
    J --> Q[Image not found] --> R["./scripts/launch.sh build dev"]
    B --> S[Exit 137 - OOMKilled] --> T[Increase memory limits\nin docker-compose.unified.yml]
    B --> U[Restart loop] --> V{Inspect restart count\ndocker inspect}
    V --> W[Count > 3] --> X[docker stop → docker rm\nthen rebuild]
    V --> Y[Count = 1-2] --> Z[Wait 60s and\ncheck logs again]
```

---

**Problem**: Container stuck in restart loop

**Solution**:
```bash
# Check restart policy
docker inspect visionclaw_container | grep -A 5 RestartPolicy

# Stop and remove the containers (keeps volumes)
./scripts/launch.sh down dev

# Rebuild without a cache (also removes the cargo cache volumes), then start
./scripts/launch.sh rebuild dev
./scripts/launch.sh up dev
```

**Diagnostic**:
```bash
# Watch restart events
docker events --filter event=restart

# Check restart count
docker inspect --format='{{.RestartCount}}' visionclaw_container
```

**Prevention**: Set appropriate restart policies and fix underlying issues

---

### Build Failures

**Problem**: Docker build fails

**Solution**:
```bash
# Build with the layer cache
./scripts/launch.sh build dev

# Build with no cache (also removes the cargo cache volumes)
./scripts/launch.sh rebuild dev

# Build with verbose output
docker build -t debug . --progress=plain --no-cache

# Build with host network (for network issues)
docker build --network=host -t visionclaw .
```

**Common Issues & Fixes**:

```bash
# Network timeout during build
# Solution: Use --network=host or configure proxy
docker build --network=host -t visionclaw .

# Out of disk space
# Solution: Remove untagged images. Never add --volumes to a prune: it can delete data,
# here and in other projects on this host
docker system df
docker image prune

# BuildKit cache issues
# Solution: Clear unused BuildKit cache (every project on this host shares it and
# then builds more slowly once)
docker builder prune

# Multi-platform build issues
# Solution: Ensure QEMU is installed
docker run --privileged --rm tonistiigi/binfmt --install all
```

**Diagnostic**:
```bash
# Check disk space
df -h /var/lib/docker
docker system df

# Check Docker storage driver
docker info | grep "Storage Driver"

# Monitor build process
docker build . 2>&1 | tee build.log
```

**Prevention**:
- Regularly clean Docker resources
- Use .dockerignore to exclude unnecessary files
- Optimize Dockerfile layer caching

---

### Memory & Resource Issues

**Problem**: Container killed with OOMKilled status

**Solution**:
```bash
# Check current memory usage
docker stats --no-stream

# Increase memory limits in docker-compose.unified.yml
services:
  visionclaw:
    deploy:
      resources:
        limits:
          memory: 8G
        reservations:
          memory: 4G

# For Docker Desktop - increase in Settings > Resources
# Recommended: 8GB minimum, 16GB for GPU workloads

# Restart with new limits
./scripts/launch.sh restart dev
```

**Diagnostic**:
```bash
# Monitor memory usage over time
docker stats

# Check memory events
dmesg | grep -i "out of memory"

# Check container memory limit
docker inspect visionclaw_container | grep -i memory
```

**Prevention**:
- Set appropriate memory reservations and limits
- Monitor memory usage with `docker stats`
- Use memory profiling for Node.js/Rust processes

---

**Problem**: High CPU usage

**Solution**:
```bash
# Check CPU usage per container
docker stats --format "table {{.Name}}\t{{.CPUPerc}}\t{{.MemUsage}}"

# Limit CPU usage in docker-compose.unified.yml
services:
  visionclaw:
    cpus: "4.0"
    cpu-shares: 1024

# Find process consuming CPU inside container
docker exec visionclaw_container top
docker exec visionclaw_container ps aux --sort=-%cpu
```

**Diagnostic**:
```bash
# Profile Rust backend
docker exec visionclaw_container perf record -F 99 -p <PID>
docker exec visionclaw_container perf report

```

**Prevention**: Implement proper async patterns and avoid blocking operations

---

## Agent System Issues

Agents run outside this repository, so their containers and queues are not managed here. `GET /api/bots/status` says whether VisionClaw can reach an agent host and `GET /api/bots/agents` lists the agents it knows about. Check that `MCP_HOST` or `MANAGEMENT_API_HOST` names a reachable host, then use that host's own diagnostics.

---

## Performance Problems

### System Running Slowly

**Problem**: Overall system performance degradation

**Solution**:
```bash
# Check resource usage
docker stats --format "table {{.Name}}\t{{.CPUPerc}}\t{{.MemUsage}}\t{{.NetIO}}\t{{.BlockIO}}"

# Check disk I/O
docker exec visionclaw_container iostat -x 1

```

**Diagnostic Commands**:
```bash
# System bottleneck analysis
htop  # On host
docker exec visionclaw_container htop  # Inside container

# I/O monitoring
iotop -o  # On host

# Network monitoring
iftop  # On host
docker exec visionclaw_container nethogs
```

**Prevention**:
- Implement caching strategies
- Monitor and set resource limits

---

### Memory Leaks

**Problem**: Increasing memory usage over time

**Solution**:
```bash
# Monitor memory trend
while true; do
  docker stats --no-stream --format "{{.Container}}\t{{.MemUsage}}" | grep visionclaw
  sleep 60
done


# Profile Rust memory (in development)
RUSTFLAGS='-C instrument-memory=yes' cargo build

# Restart affected service
./scripts/launch.sh restart dev
```

**Diagnostic Tools**:
```bash

# Check for memory leaks in Rust
cargo install valgrind
valgrind --leak-check=full ./target/debug/visionclaw
```

**Prevention**:
- Implement proper cleanup in destructors
- Use weak references where appropriate
- Regular memory profiling in development
- Set maximum heap size limits

---

## Network & Connectivity

### Port Conflicts

**Problem**: Port already in use

**Solution**:
```bash
# Find process using port
sudo lsof -i :3001
sudo netstat -tulpn | grep 3001
sudo ss -tulpn | grep 3001

# Kill process (if safe)
sudo kill -9 $(sudo lsof -t -i:3001)

# Or change port in .env
echo "VITE-API-PORT=3002" >> .env
echo "HOST-PORT=3002" >> .env

# Restart services
./scripts/launch.sh restart dev
```

**Diagnostic**:
```bash
# List all listening ports
docker exec visionclaw_container netstat -tlnp

# Check port mapping
docker ps --format "table {{.Names}}\t{{.Ports}}"
```

**Prevention**: Document port assignments and check before deployment

---

### Container Communication Failures

**Problem**: Containers can't communicate with each other

**Solution**:
```bash
# The stack's network is external: Compose uses it but does not create it
docker network ls
docker network inspect visionclaw_network

# If it does not exist, create it. Do not remove one that does: other stacks use it
docker network create visionclaw_network

# Restart the stack
./scripts/launch.sh restart dev
```

**Prevention**:
- Use service names instead of IP addresses
- Ensure all services are on the same network
- Use network aliases in docker-compose.unified.yml

---

### WebSocket / Connection Failure Decision Tree

```mermaid
flowchart TD
    A[Connection refused\nor WebSocket error] --> B{Which endpoint\nfails?}
    B --> C[Main API :4000\nor nginx :3001] --> D{Container running?\ndocker ps}
    D --> N1[No] --> E["./scripts/launch.sh up dev"]
    D --> Y1[Yes] --> F{Port mapped?\ndocker port}
    F --> N2[No] --> G[Fix ports in\ndocker-compose.unified.yml]
    F --> Y2[Yes] --> H{Firewall blocking?\nufw status}
    H --> Y3[Yes] --> I[sudo ufw allow\n3001/tcp 4000/tcp]
    H --> N3[No] --> J[Check nginx config\nnginx -t inside container]
    B --> X[External browser\nto server] --> AA{HTTPS enabled?\ncurl -I https://host}
    AA --> N8[No] --> AB[Enable SSL — WebXR\nrequires HTTPS]
    AA --> Y8[Yes] --> AC[Check host firewall\nand port forwarding]
```

---

### External Access Issues

**Problem**: Can't access services from browser

**Solution**:
```bash
# Check firewall
sudo ufw status
sudo ufw allow 3001/tcp

# Check Docker port mapping
docker ps --format "table {{.Names}}\t{{.Ports}}"

# Test locally first
curl http://localhost:3001/

# Check if service is listening on correct interface
docker exec visionclaw_container netstat -tlnp | grep 3001

# For remote access, check host firewall
sudo iptables -L -n | grep 3001
```

**Diagnostic**:
```bash
# Test from different locations
# Local machine
curl http://localhost:3001

# From container
docker exec visionclaw_container curl http://localhost:3001

# From another machine on network
curl http://<host-ip>:3001

# Check nginx configuration
docker exec visionclaw_container cat /etc/nginx/nginx.conf
docker exec visionclaw_container nginx -t
```

**Prevention**:
- Use reverse proxy for production
- Configure firewall rules during deployment
- Document all exposed ports

---

## GPU & CUDA Issues

### GPU Not Detected

**Problem**: NVIDIA GPU not available in container

**Solution**:
```bash
# Check GPU on host
nvidia-smi

# Test GPU access in Docker
docker run --rm --gpus all nvidia/cuda:11.8.0-base-ubuntu20.04 nvidia-smi

# Install NVIDIA Container Toolkit (Ubuntu/Debian)
distribution=$(. /etc/os-release;echo $ID$VERSION-ID)
curl -s -L https://nvidia.github.io/nvidia-docker/gpgkey | sudo apt-key add -
curl -s -L https://nvidia.github.io/nvidia-docker/$distribution/nvidia-docker.list | \
  sudo tee /etc/apt/sources.list.d/nvidia-docker.list

sudo apt-get update
sudo apt-get install -y nvidia-container-toolkit
sudo systemctl restart docker

# Verify toolkit installation
sudo nvidia-ctk --version

# Update docker-compose.unified.yml
services:
  visionclaw:
    deploy:
      resources:
        reservations:
          devices:
            - driver: nvidia
              count: 1
              capabilities: [gpu, compute, utility]
    runtime: nvidia
    environment:
      - NVIDIA-VISIBLE-DEVICES=0
      - NVIDIA-DRIVER-CAPABILITIES=compute,utility
```

**Diagnostic**:
```bash
# Check NVIDIA driver version
nvidia-smi --query-gpu=driver-version --format=csv,noheader

# Check CUDA version
nvcc --version

# Test in container
docker exec visionclaw_container nvidia-smi

# Check GPU allocation
docker exec visionclaw_container echo $NVIDIA-VISIBLE-DEVICES
```

**Prevention**:
- Verify NVIDIA drivers before installation
- Use official CUDA base images
- Test GPU access before deploying workloads

---

**Problem**: CUDA out of memory errors

**Solution**:
```bash
# Check GPU memory usage
nvidia-smi --query-gpu=memory.used,memory.total --format=csv

# Inside container
docker exec visionclaw_container nvidia-smi

# Reduce batch size or grid dimensions in GPU kernels
# Edit .env file
echo "HASH-GRID-SIZE=64" >> .env  # Reduce from default 128
echo "GPU-MEMORY-LIMIT=2048" >> .env  # Limit to 2GB

# Clear GPU memory
docker restart visionclaw_container
```

**Diagnostic**:
```bash
# Monitor GPU memory over time
watch -n 1 nvidia-smi

# Profile GPU kernels
docker exec visionclaw_container nvprof ./target/release/visionclaw

# Check kernel launch configuration
docker logs visionclaw_container | grep -i "gpu\|cuda\|kernel"
```

**Prevention**:
- Set appropriate GPU memory limits
- Implement memory pooling for GPU allocations
- Use streaming/batching for large datasets

---

**Problem**: PTX compilation failures

**Solution**:
```bash
# Verify PTX kernels
./scripts/verify-ptx-compilation.sh

# Rebuild PTX kernels
./scripts/build-ptx.sh

# Check CUDA architecture compatibility
# For RTX 4080 (compute capability 8.9)
export CUDA_ARCH=89

# For RTX 3080 (compute capability 8.6)
export CUDA_ARCH=86

# Rebuild with correct architecture
CUDA_ARCH=86 ./scripts/launch.sh rebuild dev

# Test compilation
./scripts/test-compile.sh
```

**Diagnostic**:
```bash
# Check compiled PTX files
find . -name "*.ptx" -exec ls -lh {} \;

# Verify GPU compute capability
nvidia-smi --query-gpu=compute-cap --format=csv,noheader

# Check build logs
./scripts/launch.sh build dev 2>&1 | grep -i "ptx\|cuda\|nvcc"
```

**Prevention**:
- Set CUDA_ARCH in .env file
- Use multi-architecture PTX builds for compatibility
- Test on target hardware before deployment

---

## XR/VR Issues

### WebXR / Quest Browser — SUPERSEDED

> **Correction (2026-07-22 doc-drift audit, superseding the 2026-06-12 banner
> below).** As of the 2026-07-22 doc-drift audit sweep, the 2026-06-12
> "removed" claim below was found to be **premature** — `client/src/immersive/`
> (`VRGraphCanvas.tsx`, `ImmersiveApp`, etc.) and its `App.tsx` wiring were
> still present and still mounting. **Same day (2026-07-22), Phase A code work
> landed the deletion**: the `client/src/immersive/` tree has now actually
> been removed and `App.tsx` wiring stripped (`tsc` clean) per ADR-071 Phase
> 3 — but only **partially**. Remaining live XR surface not yet deleted:
> `quest3AutoDetector.ts` (still calls `setXRMode` via a live
> `navigator.xr`-based `immersive-ar` detector), the Vircadia services, and
> XR settings-schema entries. Deletion of those is deferred to the
> final-mile sprint. **Line 33's "WebXR not working / HTTPS required" row
> below is therefore still live** — `quest3AutoDetector.ts` still depends on
> `navigator.xr`, which still requires HTTPS — do not remove that row.

> **SUPERSEDED 2026-06-12.** The browser-hosted WebXR client (HTTPS +
> `navigator.xr`, `?immersive=true` / `?force=quest3` URL parameters) was
> **removed** per ADR-071/ADR-102. The XR client is now a **native Godot 4
> APK** (`visionclaw-xr.apk`) side-loaded onto the Quest 3 — there is no
> browser entry point and no WebXR/HTTPS requirement for XR. For XR setup
> and troubleshooting see [XR Setup (Quest 3)](../xr-quest3-setup.md) and
> [XR Architecture](../../explanation/xr-architecture.md).

## External Services

### RAGFlow Integration

**Problem**: Cannot connect to RAGFlow service

**Solution**:
```bash
# Check if RAGFlow container is running
docker ps | grep ragflow

# Verify RAGFlow is on docker-ragflow network
docker network inspect docker-ragflow | grep ragflow

# Test connectivity
docker exec visionclaw_container curl http://ragflow:9380/health

# Check RAGFlow configuration in .env
grep RAGFLOW .env

# Update RAGFlow URL if needed
echo "RAGFLOW-URL=http://ragflow:9380" >> .env
./scripts/launch.sh restart dev
```

**Diagnostic**:
```bash
# Check RAGFlow logs
docker logs ragflow-server

# Test RAGFlow API
curl http://localhost:9380/api/v1/status

# Verify API key
docker exec visionclaw_container env | grep RAGFLOW
```

**Prevention**: Document RAGFlow setup and maintain version compatibility

---

### Whisper STT Service

**Problem**: Speech-to-text not working

**Solution**:
```bash
# Check Whisper service status
docker ps | grep whisper

# Test Whisper endpoint
./scripts/test-whisper-stt.sh

# Verify Whisper is accessible
docker exec visionclaw_container curl http://whisper-service:8000/health

# Check audio input format
# Whisper expects: 16kHz, mono, WAV or MP3

# Restart Whisper service (not part of this Compose file)
docker restart whisper-service
```

**Diagnostic**:
```bash
# Check Whisper model loading
docker logs whisper-service | grep -i "model\|loading"

# Test with sample audio
curl -X POST -F "audio=@test.wav" http://localhost:8000/transcribe

# Check GPU usage for Whisper
nvidia-smi | grep whisper
```

**Prevention**: Ensure sufficient GPU memory for Whisper models

---

### Kokoro TTS Service

**Problem**: Text-to-speech not generating audio

**Solution**:
```bash
# Check Kokoro container status
docker ps | grep kokoro

# Fix network configuration (if Kokoro is external)
./scripts/fix-kokoro-network.sh

# Add Kokoro to docker-ragflow network manually
docker network connect docker-ragflow <kokoro-container-name>

# Test Kokoro endpoint
./scripts/test-kokoro-tts.sh

# Verify Kokoro configuration
grep KOKORO data/settings.yaml

# Update Kokoro URL in settings
# Edit data/settings.yaml
apiUrl: http://<kokoro-ip>:8880
```

**Diagnostic**:
```bash
# Check Kokoro logs
docker logs <kokoro-container-name>

# Test Kokoro API directly
curl http://localhost:8880/health

# Check network connectivity
docker exec visionclaw_container ping <kokoro-container-name>

# Verify audio output format
curl -X POST -d '{"text":"test"}' http://localhost:8880/synthesize \
  -o test.wav && file test.wav
```

**Prevention**:
- Document external service dependencies
- Use service discovery for dynamic endpoints
- Implement health checks for TTS/STT services

---

## Diagnostic Tools

### System Health Check

**Quick Health Check**:
```bash
#!/bin/bash
# Save as health-check.sh

echo "=== VisionClaw Health Check ==="
echo "Date: $(date)"
echo

# Docker status
echo "1. Docker Status:"
docker --version
docker compose version
systemctl is-active docker
echo

# Container status
echo "2. Container Status:"
docker ps --format "table {{.Names}}\t{{.Status}}\t{{.Ports}}"
echo

# Resource usage
echo "3. Resource Usage:"
docker stats --no-stream --format "table {{.Container}}\t{{.CPUPerc}}\t{{.MemUsage}}"
echo

# Network connectivity
echo "4. Network Test:"
docker exec visionclaw_container curl -sf http://localhost:4000/ > /dev/null && \
  echo "✓ Main API: OK" || echo "✗ Main API: FAIL"

echo

# GPU status (if available)
echo "5. GPU Status:"
if command -v nvidia-smi &> /dev/null; then
  nvidia-smi --query-gpu=name,memory.used,memory.total --format=csv,noheader
else
  echo "No GPU detected"
fi
echo

# Disk space
echo "6. Disk Space:"
df -h | grep -E "Filesystem|docker|/$"
echo

# Recent errors
echo "7. Recent Errors (last 10):"
docker compose -f docker-compose.unified.yml --profile dev logs --tail=50 2>&1 | \
  grep -i "error\|fail\|exception" | tail -10
echo

echo "=== Health Check Complete ==="
```

**Usage**:
```bash
chmod +x health-check.sh
./health-check.sh
```

---

### Log Analysis

**Centralised logging**:
```bash
# View all logs
docker compose -f docker-compose.unified.yml --profile dev logs

# Follow
./scripts/launch.sh logs dev

# Filter by time
docker compose -f docker-compose.unified.yml --profile dev logs --since 1h
docker compose -f docker-compose.unified.yml --profile dev logs --since "2025-10-03T10:00:00"

# Search for patterns
docker compose -f docker-compose.unified.yml --profile dev logs | grep -i "error\|warn\|fail" | less

# Export logs with timestamps
docker compose -f docker-compose.unified.yml --profile dev logs -t > visionclaw-logs-$(date +%Y%m%d-%H%M%S).log
```

**Structured log search**:
```bash
# Memory issues
docker compose -f docker-compose.unified.yml --profile dev logs | grep -E "OOM|OutOfMemory|heap|memory leak"

# Network issues
docker compose -f docker-compose.unified.yml --profile dev logs | grep -E "timeout|refused|unreachable|disconnect|ECONNREFUSED"

# Database issues
docker compose -f docker-compose.unified.yml --profile dev logs | grep -iE "oxigraph|rocksdb|sqlite|database is locked"

# GPU issues
docker compose -f docker-compose.unified.yml --profile dev logs | grep -E "cuda|gpu|nvidia|ptx"

# Agent issues
docker compose -f docker-compose.unified.yml --profile dev logs | grep -E "agent.*fail|spawn.*error|mcp.*timeout"
```

---

### Performance Profiling

**GPU profiling**:
```bash
# Run the GPU gate (see its header for card selection)
./scripts/gpu-physics-gate.sh

# Profile GPU kernels
docker exec visionclaw_container nvprof ./target/release/visionclaw

# Monitor GPU utilisation
watch -n 1 nvidia-smi
```

**CPU profiling**:
```bash
# Rust profiling (development)
cargo install flamegraph
cargo flamegraph --bin visionclaw

```

**Network profiling**:
```bash
# Monitor network I/O
docker stats --format "table {{.Name}}\t{{.NetIO}}"

# Capture traffic
docker exec visionclaw_container tcpdump -i any -w /tmp/capture.pcap
docker cp visionclaw_container:/tmp/capture.pcap ./
wireshark capture.pcap
```

---

## Recovery Procedures

### Emergency Restart

**Quick restart**:
```bash
# Stops and removes the containers, then starts them again. Keeps the volumes
./scripts/launch.sh restart dev
```

---

### Clean Restart

**Remove containers but keep data**:
```bash
# Stop and remove containers (keeps volumes)
./scripts/launch.sh down dev

# Rebuild and restart
./scripts/launch.sh build dev
./scripts/launch.sh up dev
```

---

### Complete Reset

**This deletes the stores.** `<env>` is `dev` or `prod`; use the same one in every step.

1. Do all of [Copy a volume out](../store-backup-restore.md#copy-a-volume-out), **in this order**: it reads the names of
   the volumes while the containers are there, then stops the stack, which keeps the volumes. No backup command
   holds everything that the reset deletes. The container commands have not been run yet, so read what they answer.

2. Go on only if it says `SAME` for the data and, in development, for the pods.

   Then [back up the copy with the tool](../store-backup-restore.md#back-up-the-copy-with-the-tool).

   **That backup leaves these out; only your copy has them:** the Solid pods, the files of shared graphs, the payment
   ledger, the journal of decision requests, the headset pairings, and every other file that is not Oxigraph or a
   listed SQLite database. [The full list](../store-backup-restore.md#what-no-run-holds).

3. Check before you delete. If one of these fails, stop here:

   - the copy of each volume compared as `SAME`
   - `"quads"` in the run's `manifest.json` is not 0, and close to the newest checkpoint's `"triples"`
   - the run restores into an empty folder without an error
   - the copy and the run are also on another machine or disk

4. Delete everything. The command asks first, and goes on only if you type `yes`:

   ```bash
   ./scripts/launch.sh clean <env>
   ```

   It covers **both** environments, whichever you name. It removes the VisionClaw containers and the volumes
   of the Compose file, then **every volume and image on this host whose listing contains `visionclaw` or
   `ar-ai-knowledge-graph`**, so a second VisionClaw installation loses its data too. The server's
   checkpoints (`visionclaw-checkpoints`) go with them. It also clears unused build cache, which all projects
   on the host share. The external volume with the corpus (`multi-agent-docker_workspace`) is not removed.
   It reports success even if a volume could not be removed, so look: `docker volume ls`.

5. To have the old data back, [put it into an empty volume](../store-backup-restore.md#put-a-folder-back-into-an-empty-volume)
   **now**, before the first start. The old name is free after the reset, so set `NEW` to the name that `docker inspect`
   showed at `/app/data`, and leave out the `DATA_VOLUME_NAME` step. **If you had to take
   another name, do that step:** otherwise the server starts on the half-filled volume. In development, put the pods back too.

6. Start again. Missing images are built first:

   ```bash
   ./scripts/launch.sh up <env>
   ```

   In development this then follows the logs, and Ctrl+C there stops the stack and removes its containers.

---

### Data Recovery

1. Stop the server first.
2. If you have a whole copy of the data, use that: nothing is missing from it. Otherwise restore a run into an
   **empty** folder with [`visionclaw-backup restore`](../store-backup-restore.md#commands). The tool refuses a folder
   that is not empty. Files unpacked over a store, old or in use, can mix two stores.
3. A run does not hold everything: [what no run holds](../store-backup-restore.md#what-no-run-holds). Add those folders
   from a copy, if you have one.
4. With Docker, put the folder into a volume with a **new name** (`NEW`) and the right owner, compare, and point the
   server at it with `DATA_VOLUME_NAME`:
   [Put a folder back into an empty volume](../store-backup-restore.md#put-a-folder-back-into-an-empty-volume). The old
   volume stays as it is until you have looked at the result.

---

### Database Recovery

The stack runs no database server, so there is no PostgreSQL or Redis container to repair. The graph
and the ontology are in an embedded Oxigraph store, `${DATA_DIR}/oxigraph`; settings, decisions, KPIs
and shares are in SQLite files beside it. With Compose, `DATA_DIR` is `/app/data` in the volume
`visionclaw-data`.

**Do not copy these files while the server runs**: the copy can be torn. Use the tools that take a
consistent snapshot:

| To do | Read |
|---|---|
| Back up, verify or restore Oxigraph and the SQLite databases (not Solid pods, the payment ledger or headset pairings) | [Store backup and restore](../store-backup-restore.md#commands) |
| Back up or restore one SQLite database | [SQLite backup and restore](../sqlite-backup-restore.md) |
| The server refuses to start with "SST file is ahead of WALs" | [That error, step by step](../store-backup-restore.md#the-server-refuses-to-start-sst-file-is-ahead-of-wals) |

The one PostgreSQL that VisionClaw can use is an external RuVector store, named by
`RUVECTOR_PG_CONNINFO`. The memory cloud only reads it, and without it answers 503. Back it up and repair
it where it runs.

---

### Configuration Recovery

**Reset to defaults**:
```bash
# Backup current configuration
cp .env .env.backup-$(date +%Y%m%d-%H%M%S)
cp data/settings.yaml data/settings.yaml.backup-$(date +%Y%m%d-%H%M%S)

# Replace .env with the template
cp env.example .env

# Restore your secrets and settings from the backups, by hand
```

---

## Preventive Maintenance

### Regular Maintenance Script

```bash
#!/bin/bash
# Save as maintenance.sh - run weekly

echo "=== Weekly Maintenance ==="
cd /path/to/visionclaw || exit 1

# 1. Back up the SQLite databases. Oxigraph needs visionclaw-backup:
#    docs/how-to/store-backup-restore.md
#    MODE=docker: without it, a missing container means a backup of ./data instead.
#    Production: add CONTAINER=visionclaw_prod_container
echo "Creating backup..."
MODE=docker ./scripts/backup-sqlite.sh || exit 1

# 2. Clean logs older than 30 days
find ./logs -name "*.log" -mtime +30 -delete
echo "✓ Old logs cleaned"

# 3. Remove untagged images (never prune volumes from a script)
docker image prune -f
echo "✓ Docker cleaned"

# 4. Check for updates
echo "Checking for updates..."
git fetch origin
UPDATES=$(git rev-list HEAD...origin/main --count)
if [ "$UPDATES" -gt 0 ]; then
  echo "⚠️  $UPDATES updates available. Run 'git pull' to update."
fi

# 5. Security audit (Rust)
docker exec visionclaw_container cargo audit
echo "✓ Security audit complete"

# 6. Generate health report
./health-check.sh > maintenance-report-$(date +%Y%m%d).txt
echo "✓ Health report saved"

echo "=== Maintenance Complete ==="
```

**Schedule with cron**:
```bash
# Edit crontab
crontab -e

# Add weekly maintenance (Sundays at 2 AM)
0 2 * * 0 /path/to/visionclaw/maintenance.sh >> /var/log/visionclaw-maintenance.log 2>&1
```

---

### Monitoring Setup

**Prometheus + Grafana (optional)**:
```yaml
# Add to docker-compose.unified.yml
services:
  prometheus:
    image: prom/prometheus:latest
    ports:
      - "9090:9090"
    volumes:
      - ./prometheus.yml:/etc/prometheus/prometheus.yml
      - prometheus-data:/prometheus
    networks:
      - docker-ragflow

  grafana:
    image: grafana/grafana:latest
    ports:
      - "3100:3000"
    environment:
      - GF-SECURITY-ADMIN-PASSWORD=${GRAFANA-PASSWORD:-admin}
    volumes:
      - grafana-data:/var/lib/grafana
    networks:
      - docker-ragflow

volumes:
  prometheus-data:
  grafana-data:
```

**prometheus.yml**:
```yaml
global:
  scrape-interval: 15s

scrape-configs:
  - job-name: 'visionclaw'
    static-configs:
      - targets: ['visionclaw:9090']

  - job-name: 'node-exporter'
    static-configs:
      - targets: ['node-exporter:9100']

  - job-name: 'gpu-exporter'
    static-configs:
      - targets: ['gpu-exporter:9400']
```

---

## Getting Further Help

### Documentation Resources

- [Installation Guide](../../tutorials/installation.md)
- [API Reference](../../reference/rest-api.md)

### Community & Support

**Community Channels**:
- GitHub Issues: [github.com/your-org/visionclaw/issues](https://github.com)
- Discord Server: Join for real-time help
- Community Forum: Discussion and Q&A

**Commercial Support**:
- Email: support@visionclaw.dev
- Enterprise: enterprise@visionclaw.dev
- Security Issues: security@visionclaw.dev

### Reporting Issues

**Before reporting**:
1. Check this troubleshooting guide
2. Search existing GitHub issues
3. Review recent changes in changelog

**When reporting, include**:
```bash
# Generate comprehensive debug report
./health-check.sh > debug-info.txt

# Add system information
uname -a >> debug-info.txt
docker version >> debug-info.txt
docker compose version >> debug-info.txt

# Add recent logs
docker compose -f docker-compose.unified.yml --profile dev logs --tail=200 >> debug-logs.txt

# Add configuration (remove sensitive data!)
cat .env | grep -v "SECRET\|PASSWORD\|TOKEN\|KEY" >> debug-config.txt

# Package everything
tar czf debug-report-$(date +%Y%m%d-%H%M%S).tar.gz \
  debug-info.txt debug-logs.txt debug-config.txt

# Upload debug-report.tar.gz with your issue
```

**Issue template**:
```markdown
## Description
Brief description of the problem

## Environment
- OS: Linux/macOS/Windows
- Docker Version:
- VisionClaw Version/Commit:
- GPU: Yes/No (model if yes)

## Steps to Reproduce
1. Step one
2. Step two
3. Step three

## Expected Behaviour
What should happen

## Actual Behaviour
What actually happens

## Logs
```
Paste relevant logs here
```

## Additional Context
Any other relevant information

## Attempted Solutions
What you've already tried
```

---

## Common Error Reference

| Error Code | Message Pattern | Common Fix |
|------------|----------------|-----------|
| ECONNREFUSED | Connection refused | Start the stack: `./scripts/launch.sh up <env>` |
| EADDRINUSE | Address already in use | Kill process or change port |
| ENOENT | No such file or directory | Check file paths and permissions |
| EACCES | Permission denied | Fix permissions: `chmod`/`chown` |
| EMFILE | Too many open files | Increase ulimit: `ulimit -n 65536` |
| ENOMEM | Out of memory | Increase Docker memory limits |
| ENOTFOUND | DNS lookup failed | Check network and DNS configuration |
| ETIMEDOUT | Connection timeout | Check firewall and network connectivity |
| EPIPE | Broken pipe | Check if remote service is running |
| OOMKilled | Out of memory | Container killed, increase memory |
| 137 | SIGKILL received | Often due to OOM, check resources |
| 139 | Segmentation fault | Code bug, check logs for details |
| 143 | SIGTERM received | Normal shutdown signal |

---

*Last updated: 2025-10-03*

---

 | [Back to Guides](README.md)
