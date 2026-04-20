#!/bin/bash
# Multi-Agent Build Coordinator
# Enables bi-directional builds across Pluto and aivcs.local
# Supports: Make, Cargo, NPM, Nix

set -euo pipefail

# Configuration
AIVCS_USER="aivcs"
PLUTO_IP="192.168.1.68"
THUNDERBOLT_IP="169.254.201.85"
DATA_FABRIC_PATH="~/engineering/code/data-fabric"
BUILD_TIMEOUT=1200  # 20 minutes (cargo builds can be slow)

# Colors
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
BLUE='\033[0;34m'
NC='\033[0m'

# Utility functions
log() { echo -e "${GREEN}[BUILD]${NC} $*"; }
warn() { echo -e "${YELLOW}[WARN]${NC} $*"; }
error() { echo -e "${RED}[ERROR]${NC} $*"; exit 1; }
info() { echo -e "${BLUE}[INFO]${NC} $*"; }
success() { echo -e "${GREEN}[✓]${NC} $*"; }

get_current_machine() {
  hostname | awk -F. '{print $1}'
}

detect_build_system() {
  local project_path="$1"
  cd "$project_path" || return 1

  if [[ -f "Makefile" ]]; then echo "make"
  elif [[ -f "Cargo.toml" ]]; then echo "cargo"
  elif [[ -f "package.json" ]]; then echo "npm"
  elif [[ -f "flake.nix" ]]; then echo "nix"
  else echo "unknown"
  fi
}

# Build on local machine (auto-detect build system)
build_local() {
  local project_path="$1"
  local build_type="${2:-release}"

  # Expand ~ if present
  project_path="${project_path/#\~/$HOME}"

  log "Starting local $build_type build in $project_path..."

  cd "$project_path" || error "Project path not found: $project_path"

  local build_system=$(detect_build_system ".")
  log "Detected build system: $build_system"

  case "$build_system" in
    make)
      log "Running: make build"
      timeout "$BUILD_TIMEOUT" make build 2>&1 || {
        error "Make build failed on $(get_current_machine)"
      }
      [[ -f "build/worker.wasm" ]] && success "WASM artifact: build/worker.wasm"
      ;;
    cargo)
      log "Running: cargo build --release --target wasm32-unknown-unknown"
      timeout "$BUILD_TIMEOUT" cargo build --release --target wasm32-unknown-unknown 2>&1 || {
        error "Cargo build failed on $(get_current_machine)"
      }
      local wasm_file=$(find target/wasm32-unknown-unknown/release -name '*.wasm' 2>/dev/null | head -1)
      [[ -n "$wasm_file" ]] && success "WASM artifact: $wasm_file"
      ;;
    nix)
      log "Running: nix flake check"
      timeout "$BUILD_TIMEOUT" nix flake check 2>&1 || {
        error "Nix check failed"
      }
      ;;
    npm)
      log "Running: npm run build"
      timeout "$BUILD_TIMEOUT" npm run build 2>&1 || {
        error "NPM build failed on $(get_current_machine)"
      }
      ;;
    *)
      error "Unknown build system. Add Makefile, Cargo.toml, or package.json"
      ;;
  esac

  success "Build succeeded on $(get_current_machine)"
}

# Trigger build on remote machine
trigger_remote_build() {
  local remote_user="$1"
  local remote_host="$2"
  local project_path="$3"
  local build_type="${4:-release}"

  # Expand ~ locally first
  project_path="${project_path/#\~/$HOME}"

  log "Triggering $build_type build on $remote_host in $project_path..."

  ssh -i ~/.ssh/id_ed25519 "$remote_user@$remote_host" bash -c "
    set -euo pipefail
    cd '$project_path' || { echo 'ERROR: Path not found'; exit 1; }

    # Auto-detect build system
    if [[ -f 'Makefile' ]]; then
      BUILD_SYS='make'
    elif [[ -f 'Cargo.toml' ]]; then
      BUILD_SYS='cargo'
    elif [[ -f 'package.json' ]]; then
      BUILD_SYS='npm'
    elif [[ -f 'flake.nix' ]]; then
      BUILD_SYS='nix'
    else
      echo 'ERROR: Unknown build system'
      exit 1
    fi

    echo '[BUILD] Detected build system: '\$BUILD_SYS

    case \$BUILD_SYS in
      make)
        echo '[BUILD] Running: make build'
        timeout $BUILD_TIMEOUT make build 2>&1
        ;;
      cargo)
        echo '[BUILD] Running: cargo build --release --target wasm32-unknown-unknown'
        timeout $BUILD_TIMEOUT cargo build --release --target wasm32-unknown-unknown 2>&1
        ;;
      nix)
        echo '[BUILD] Running: nix flake check'
        timeout $BUILD_TIMEOUT nix flake check 2>&1
        ;;
      npm)
        echo '[BUILD] Running: npm run build'
        timeout $BUILD_TIMEOUT npm run build 2>&1
        ;;
    esac

    exit \$?
  "


  local exit_status=$?

  if [[ $exit_status -eq 0 ]]; then
    success "Remote build on $remote_host succeeded!"
  else
    error "Remote build on $remote_host failed (exit code: $exit_status)"
  fi
}

# Parallel builds on both machines
build_parallel() {
  local project_path="$1"
  local build_type="${2:-release}"

  log "Starting parallel $build_type builds on both machines..."

  # Build locally in background
  log "Local build starting on $(get_current_machine)..."
  build_local "$project_path" "$build_type" &
  local_pid=$!

  # Determine remote machine
  local current_machine=$(get_current_machine)
  if [[ "$current_machine" == "Pluto" ]]; then
    log "Remote build starting on aivcs.local..."
    trigger_remote_build "$AIVCS_USER" "aivcs.local" "$project_path" "$build_type" &
    remote_pid=$!
  else
    log "Remote build starting on Pluto..."
    trigger_remote_build "stevenirvin" "$PLUTO_IP" "$project_path" "$build_type" &
    remote_pid=$!
  fi

  # Wait for both builds
  local_result=0
  remote_result=0

  wait "$local_pid" || local_result=$?
  wait "$remote_pid" || remote_result=$?

  echo ""
  log "════════════════════════════════════════════════════════"
  if [[ $local_result -eq 0 && $remote_result -eq 0 ]]; then
    success "✓ Both builds succeeded!"
    log "Artifacts available on both machines"
    return 0
  else
    if [[ $local_result -ne 0 ]]; then
      error "Local build failed"
    fi
    if [[ $remote_result -ne 0 ]]; then
      error "Remote build failed"
    fi
  fi
}

# Report build status to data-fabric
report_build_status() {
  local status="$1"
  local machine="$2"
  local project="$3"
  local timestamp=$(date -u +"%Y-%m-%dT%H:%M:%SZ")

  info "Would report build status to data-fabric:"
  info "  Machine: $machine"
  info "  Status: $status"
  info "  Project: $project"
  info "  Timestamp: $timestamp"

  # TODO: Post to data-fabric API when ready
  # curl -X POST http://aivcs.local:5000/builds \
  #   -H "Content-Type: application/json" \
  #   -d "{\"status\": \"$status\", \"machine\": \"$machine\", \"project\": \"$project\", \"timestamp\": \"$timestamp\"}"
}

# Main command dispatcher
case "${1:-help}" in
  local)
    build_local "${2:-.}" "${3:-release}"
    ;;
  remote)
    [[ -z "${2:-}" ]] && error "Usage: $0 remote <host> [project_path] [build_type]"
    trigger_remote_build "$AIVCS_USER" "$2" "${3:-$DATA_FABRIC_PATH}" "${4:-release}"
    ;;
  parallel)
    build_parallel "${2:-$DATA_FABRIC_PATH}" "${3:-release}"
    ;;
  status)
    echo ""
    echo "Current machine: $(get_current_machine)"
    echo "Thunderbolt connectivity: $(ping -c 1 $THUNDERBOLT_IP 2>/dev/null >/dev/null && echo 'OK' || echo 'FAILED')"
    echo "SSH to aivcs: $(ssh -i ~/.ssh/id_ed25519 $AIVCS_USER@aivcs.local 'echo OK' 2>/dev/null && echo 'OK' || echo 'FAILED')"
    echo ""
    ;;
  *)
    cat << 'EOF'
Multi-Agent Build Coordinator

USAGE:
  ./multi-agent-build.sh <command> [args...]

COMMANDS:
  local [path] [type]       Build locally (auto-detects Make/Cargo/NPM/Nix)
  remote <host> [path] [type]  Trigger build on remote machine via SSH
  parallel [path] [type]    Build on both Pluto and aivcs in parallel
  status                    Check connectivity and build readiness

EXAMPLES:
  # Build locally
  ./multi-agent-build.sh local ~/engineering/code/data-fabric release

  # Trigger build on aivcs.local
  ./multi-agent-build.sh remote aivcs.local ~/engineering/code/data-fabric release

  # Parallel builds (recommended)
  ./multi-agent-build.sh parallel ~/engineering/code/data-fabric release

  # Check system health
  ./multi-agent-build.sh status

SUPPORTED BUILD SYSTEMS:
  • Makefile (make build)
  • Cargo.toml (cargo build --release --target wasm32-unknown-unknown)
  • package.json (npm run build)
  • flake.nix (nix flake check)

NOTES:
  - Auto-detects build system from project files
  - Requires SSH key-based auth (configured)
  - Thunderbolt bridge provides low-latency coordination
  - Builds timeout after 1200s (20 minutes)
  - Perfect for multi-agent data-fabric development
EOF
    ;;
esac
