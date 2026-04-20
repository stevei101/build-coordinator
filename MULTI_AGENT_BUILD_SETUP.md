# Multi-Agent Build Setup Guide

**Status:** ✅ Ready for deployment  
**Last Updated:** 2026-04-19

## Overview

This guide enables agents on **Pluto.local** and **aivcs.local** to perform **bi-directional, coordinated builds** using:

- **Nix** for reproducible, declarative builds
- **Thunderbolt bridge** for low-latency (< 1ms) coordination
- **SSH key-based authentication** for secure cross-machine builds
- **Shared Nix cache** (`nix-cache.stevedores.org`) for artifact reuse

## Architecture

```
┌─────────────────────────────────────────────────────────────┐
│                    PLUTO.LOCAL                              │
│  Agent Instance 1 | Agent Instance 2                        │
│  (169.254.1.1)    |  (Host: stevenirvin)                    │
└──────────┬────────────────────────────────────────┬──────────┘
           │ Thunderbolt Bridge                     │ SSH/Network
           │ (sub-1ms latency)                      │
           │                                        │
┌──────────┴──────────────────────────────┬─────────┴──────────┐
│          THUNDERBOLT BRIDGE              │                    │
│       (169.254.201.85 ↔ 169.254.1.1)    │                    │
└──────────┬──────────────────────────────┬─────────┬──────────┘
           │                              │         │
           │ SSH                          │         │ Network
           │ (aivcs@aivcs.local)         │         │
           │                              │         │
┌──────────┴────────────────────────────────────────┴──────────┐
│                    AIVCS.LOCAL                                 │
│  Agent Instance 3 | Agent Instance 4 | Data Fabric            │
│  (aivcs user)     |  (aivcs user)     | (Ports: 5000/7000)   │
│                   |                   | Nix Cache             │
│                   |                   | (nix-cache.stevedores │
│                   |                   │  .org)                │
└──────────────────────────────────────────────────────────────┘
```

## Connectivity Verification

### All Systems Go ✅

```bash
# From Pluto, run:
./multi-agent-build.sh status

# Expected output:
# Current machine: Pluto
# Thunderbolt connectivity: OK (0.632ms latency)
# SSH to aivcs: OK
```

### Network Paths

| Source | Destination | Path | Latency | Status |
|--------|-------------|------|---------|--------|
| Pluto → aivcs | Thunderbolt | 169.254.201.85 | 0.63ms | ✅ |
| aivcs → Pluto | Local Network | 192.168.1.68 | <5ms | ✅ |
| Pluto (SSH) | aivcs | key-based auth | — | ✅ |
| aivcs (SSH) | Pluto | key-based auth | — | ✅ |

## SSH Key Setup (Completed)

**Pluto's key:** 
```
ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEKpxfwnWxMpPDZK+/Med6fjy8KjTsh7G1ZOlsKTmBpi
```
→ Added to `aivcs@aivcs.local:~/.ssh/authorized_keys`

**aivcs's key:**
```
ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAINtP6keHoa2GcNbAyUBNb12A1r9ytCi+UCOoeQPu2myY
```
→ Added to `stevenirvin@Pluto:~/.ssh/authorized_keys`

## Usage: Multi-Agent Builds

### 1. Local Build (on current machine)

```bash
./multi-agent-build.sh local ~/engineering/code/data-fabric release
```

**What it does:**
- Runs `nix build .#release` in the data-fabric directory
- Uses Nix cache for pre-built artifacts
- Outputs to `./result/`

### 2. Remote Build (trigger on other machine)

```bash
# From Pluto, trigger build on aivcs:
./multi-agent-build.sh remote aivcs.local ~/engineering/code/data-fabric release

# From aivcs, trigger build on Pluto:
./multi-agent-build.sh remote 192.168.1.68 ~/engineering/code/data-fabric release
```

**What it does:**
- SSHes into remote machine
- Runs Nix build there
- Returns exit status

### 3. Parallel Builds (both machines simultaneously)

```bash
# From Pluto (builds Pluto + aivcs in parallel):
./multi-agent-build.sh parallel ~/engineering/code/data-fabric release
```

**What it does:**
- Spawns local build as background job
- Spawns remote build via SSH
- Waits for both to complete
- Fails if either build fails

## Data Fabric Integration

The **data-fabric** project (Cloudflare Workers + Rust) is the central coordination point:

**Location:** `~/engineering/code/data-fabric/` (on aivcs.local)

**Build command:**
```bash
# From any machine:
./multi-agent-build.sh parallel ~/engineering/code/data-fabric release
```

**Project structure:**
```
data-fabric/
├── Cargo.toml          # Rust dependencies
├── flake.nix           # Nix build definition (required!)
├── src/                # Rust source
├── docs/               # Architecture & mission
├── .local-ci.toml      # Local CI config
└── docker-compose.yml  # Local services
```

## Nix Cache Configuration

Multi-tier cache hierarchy for maximum performance:

### Cache Tiers (Priority Order)

| Tier | Location | Host | Latency | Scope |
|------|----------|------|---------|-------|
| **1** (Local) | `http://localhost:3000` | aivcs.local only | <1ms | Build-specific |
| **2** (Remote) | `https://nix-cache.stevedores.org` | stevedores.org | ~50ms | Shared across agents |
| **3** (Fallback) | `https://cache.nixos.org` | Official | ~100ms+ | Standard packages |

### Cache Selection Logic

```
When building ON aivcs.local:
  → Check local cache first (fastest)
  → Fallback to nix-cache.stevedores.org
  → Fallback to cache.nixos.org

When building ON Pluto:
  → Check nix-cache.stevedores.org
  → Fallback to cache.nixos.org

When Pluto triggers remote build on aivcs:
  → Remote machine uses its local cache chain (above)
```

**Auto-detected by:** `multi-agent-build.sh` script  
**Benefits:** Reduced network traffic, faster builds, efficient artifact reuse

## Agent Coordination Workflow

### Typical Multi-Agent Build Scenario

```
1. Agent on Pluto detects code change → triggers parallel build
2. Local build starts on Pluto (Nix: checking cache first)
3. Remote build starts on aivcs.local via SSH
4. Both use shared Nix cache to skip rebuilt deps
5. When both complete, artifacts are available:
   - Pluto: ./result/ (local Nix output)
   - aivcs: ./result/ (remote Nix output)
6. Data fabric orchestrates further steps (tests, deploy, etc.)
```

### Why Parallel Builds Win

- **Time:** Both machines build simultaneously → ~1x time vs. sequential 2x
- **Resources:** Uses both machines' CPU cores
- **Availability:** If one build fails, other still completes
- **Cache:** Shared Nix cache prevents redundant recompilation

## Troubleshooting

### SSH Connection Issues

```bash
# Test Pluto → aivcs
ssh -i ~/.ssh/id_ed25519 aivcs@aivcs.local "echo OK"

# Test aivcs → Pluto
ssh -i ~/.ssh/id_ed25519 stevenirvin@192.168.1.68 "echo OK"

# If fails: check ~/.ssh/authorized_keys on both machines
```

### Nix Build Issues

```bash
# Check local cache (aivcs.local only)
curl -I http://localhost:3000

# Check remote cache
curl -I https://nix-cache.stevedores.org

# Run build with verbose output
nix build .#release -vvv --verbose

# Clear local Nix store and rebuild from scratch
nix-store --gc
nix build .#release --no-substitute

# Check what's in each cache
# Local cache (aivcs):
curl http://localhost:3000/nix-cache-info

# Remote cache:
curl https://nix-cache.stevedores.org/nix-cache-info
```

### Thunderbolt Bridge Issues

```bash
# Check Thunderbolt connectivity
ping -c 1 169.254.201.85   # Should be < 2ms

# Verify Thunderbolt Bridge is enabled
networksetup -getinfo "Thunderbolt Bridge"

# Should show: Manual Configuration, IP: 169.254.1.1
```

## Next Steps

1. **Test parallel builds:**
   ```bash
   ./multi-agent-build.sh parallel ~/engineering/code/data-fabric release
   ```

2. **Integrate with data-fabric CI:**
   - Wire build script into `.local-ci.toml`
   - Configure automated triggers

3. **Add build status reporting:**
   - Uncomment `report_build_status()` calls
   - Wire to data-fabric API (ports 5000/7000)

4. **Scale to more agents:**
   - Add new machines to SSH key config
   - Extend `multi-agent-build.sh` with agent registry

## References

- **Nix:** https://nixos.org/
- **Flake.nix:** https://nixos.wiki/wiki/Flakes
- **Cloudflare Workers:** https://workers.cloudflare.com/
- **Data Fabric Repo:** ~/engineering/code/data-fabric/
- **Nix Cache:** nix-cache.stevedores.org
- **Production Deployment:** https://dash.cloudflare.com/f1be33af27cf878e2e81cb29a0d886f7/workers/services/view/data-fabric-worker/production
  - Service: `data-fabric-worker`
  - Environment: Production
  - Build system integrates with this deployment

---

**Questions?** Check data-fabric docs:
- `docs/ARCHITECTURE.md` - System design
- `docs/MISSION_PLAN.md` - Agent coordination goals
- `docs/CONTRIBUTING_WORKFLOW.md` - Development flow
