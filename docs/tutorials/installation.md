---
title: Installation Guide
description: **
category: tutorial
tags:
  - api
  - api
  - docker
  - backend
  - frontend
updated-date: 2025-12-18
difficulty-level: advanced
---


# Installation Guide

**

This comprehensive guide covers everything you need to install and configure VisionClaw, from basic setup to advanced GPU-accelerated deployments.

## Prerequisites

### System Requirements

#### Minimum Requirements
- **Operating System**: Linux (Ubuntu 20.04+), macOS (12.0+), or Windows 10/11
- **CPU**: 4-core processor, 2.5GHz
- **Memory**: 8GB RAM
- **Storage**: 10GB free disk space
- **Network**: Broadband internet connection
- **Browser**: Chrome 90+, Firefox 88+, Safari 14+, or Edge 90+

#### Recommended Requirements
- **CPU**: 8-core processor, 3.0GHz or higher
- **Memory**: 16GB RAM
- **Storage**: 50GB SSD storage
- **GPU**: NVIDIA GTX 1060 or AMD RX 580 (for GPU acceleration)
- **Network**: 100Mbps+ connection

#### Enterprise Requirements
- **CPU**: 16+ cores, 3.5GHz
- **Memory**: 32GB+ RAM
- **Storage**: 200GB+ NVMe SSD
- **GPU**: NVIDIA RTX 4080 or better with 16GB+ VRAM
- **Network**: Gigabit connection

### Required Software

#### Docker and Docker Compose
VisionClaw requires Docker for containerised deployment:

**Linux (Ubuntu/Debian):**
```bash
# Update package index
sudo apt update

# Install Docker
curl -fsSL https://get.docker.com -o get-docker.sh
sudo sh get-docker.sh

# Add your user to docker group
sudo usermod -aG docker $USER

# Install the Docker Compose v2 plugin from the Docker apt repository
sudo apt install docker-compose-plugin

# Verify installation
docker --version
docker compose version
```

**macOS:**
```bash
# Install Docker Desktop for Mac
# Download from: https://docs.docker.com/desktop/mac/install/
# Or use Homebrew:
brew install --cask docker

# Start Docker Desktop from Applications
```

**Windows:**
```powershell
# Install Docker Desktop for Windows
# Download from: https://docs.docker.com/desktop/windows/install/
# Ensure WSL2 is enabled and configured

# Verify installation in PowerShell
docker --version
docker compose version
```

#### NVIDIA GPU Support (Optional)

For GPU acceleration, install NVIDIA Container Toolkit:

**Linux:**
```bash
# Add NVIDIA package repositories
distribution=$(. /etc/os-release;echo $ID$VERSION-ID)
curl -s -L https://nvidia.github.io/nvidia-docker/gpgkey | sudo apt-key add -
curl -s -L https://nvidia.github.io/nvidia-docker/$distribution/nvidia-docker.list | sudo tee /etc/apt/sources.list.d/nvidia-docker.list

# Install NVIDIA Container Toolkit
sudo apt update
sudo apt install -y nvidia-container-toolkit

# Restart Docker
sudo systemctl restart docker

# Test GPU access
docker run --rm --gpus all nvidia/cuda:11.8-base-ubuntu20.04 nvidia-smi
```

**Windows (WSL2):**
```powershell
# Install NVIDIA Container Toolkit in WSL2
wsl --install -d Ubuntu-20.04

# Follow Linux instructions inside WSL2
```

#### Git (For Development)
```bash
# Linux
sudo apt install git

# macOS
brew install git

# Windows (use Git for Windows or WSL2)
# Download from: https://git-scm.com/download/win
```

```mermaid
flowchart TD
    A[Check Prerequisites\nDocker · NVIDIA GPU] --> B{GPU Available?}
    B -->|Yes| C[Install NVIDIA\nContainer Toolkit]
    B -->|No| D[CPU-only mode\nset ENABLE_GPU=false]
    C --> E[Clone Repository]
    D --> E
    E --> F[Copy env.example\n→ .env]
    F --> G[Configure environment\nGitHub token · secrets]
    G --> H[launch.sh up dev]
    H --> I[Verify services healthy]
    I --> J{All healthy?}
    J -->|Yes| K[Open localhost:3001 ✅]
    J -->|No| L[Check logs\ndocker compose logs]
    L --> I
```

*Figure: Installation flow — follow this sequence to get VisionClaw running from scratch*

## Installation Steps

```bash
git clone https://github.com/DreamLab-AI/VisionClaw.git
cd VisionClaw
cp env.example .env
./scripts/launch.sh up dev
```

`launch.sh` asks which optional sidecars to start, builds the images and prints the service URLs. The first build takes much longer than later ones.

To change a setting, edit `.env`: see `env.example` and the [configuration reference](../reference/configuration.md). Production uses its own file, based on `env.production.template`, and starts with `./scripts/launch.sh up prod`; see the [deployment guide](../how-to/deployment.md).

Check the result:

```bash
./scripts/launch.sh status
curl http://localhost:4000/readyz
```

Then open <http://localhost:3001>.

## GPU

The backend uses an NVIDIA GPU through CUDA. Check that the host can see it with `nvidia-smi`, and set `CUDA_ARCH` in `.env` for your card (89 for the RTX 40 series, 86 for the RTX 30 series).

## Troubleshooting

```bash
./scripts/launch.sh logs dev
docker logs visionclaw_container
```

If port 3001 or 4000 is taken, change `DEV_NGINX_PORT` or `API_PORT` in `.env`. See the [troubleshooting guide](../how-to/operations/troubleshooting.md) for more.

## Verification Checklist

After installation, verify these components:

### Basic Functionality
- [ ] VisionClaw web interface loads at `http://localhost:3001`
- [ ] API health check returns successful response
- [ ] WebSocket connection establishes successfully
- [ ] Sample graph data loads and displays

### Advanced Features
- [ ] GPU acceleration works (if enabled)
- [ ] Real-time graph updates function correctly
- [ ] 3D navigation responds smoothly

### Performance Benchmarks
- [ ] Graph with 1000 nodes renders at >30fps
- [ ] WebSocket updates process <100ms latency
- [ ] Memory usage stays under configured limits
- [ ] CPU usage remains manageable under load

### Integration Tests
- [ ] REST API endpoints respond correctly
- [ ] File system access works for data persistence
- [ ] Browser compatibility verified

## Next Steps

Now that VisionClaw is installed, proceed to:

1. **[Quick Start Guide](first-graph.md)** - Create your first graph in 5 minutes
2. **[Configuration Guide](../how-to/operations/configuration.md)** - Customise VisionClaw for your needs
3. **[API Documentation](../reference/)** - Integrate with your applications
4. **[Architecture Overview](../explanation/system-overview.md)** - Understand the system design

## Getting Help

If you encounter issues during installation:

- **[Troubleshooting Guide](../how-to/operations/troubleshooting.md)** - Common problems and solutions
- **[GitHub Issues](https://github.com/DreamLab-AI/VisionClaw/issues)** - Report bugs or request help
- **[Discord Community](https://discord.gg/visionclaw)** - Get real-time support
- **** - Comprehensive documentation

---

**Installation complete!** VisionClaw is now ready to visualise your knowledge graphs and AI agent interactions.

## Related Topics

- [Configuration Guide](../how-to/operations/configuration.md)
- [Architecture Overview](../explanation/system-overview.md)
- [Quick Start Guide](first-graph.md)

---

**Navigation:** [Getting Started](./) | [Guides](../how-to/) | [Architecture](../explanation/)