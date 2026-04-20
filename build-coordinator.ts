#!/usr/bin/env -S deno run --allow-run --allow-env --allow-net

/**
 * Multi-Agent Build Coordinator
 *
 * TypeScript agent for coordinating builds across Pluto and aivcs machines
 * Uses Deno for robust cross-platform execution
 *
 * Usage:
 *   ./build-coordinator.ts status
 *   ./build-coordinator.ts local [path] [type]
 *   ./build-coordinator.ts remote <host> [path] [type]
 *   ./build-coordinator.ts parallel [path] [type]
 */

import { parse } from "https://deno.land/std@0.208.0/flags/mod.ts";
import { join } from "https://deno.land/std@0.208.0/path/mod.ts";

// Configuration
const MACHINES = {
  pluto: {
    hostname: "Pluto.local",
    user: "stevenirvin",
    ip: "192.168.1.68",
    thunderbolt_ip: "169.254.1.1",
  },
  aivcs: {
    hostname: "aivcs.local",
    user: "aivcs",
    ip: "192.168.1.67",
    thunderbolt_ip: "169.254.201.85",
  },
};

const DATA_FABRIC_PATH = "~/engineering/code/data-fabric";
const BUILD_TIMEOUT_MS = 20 * 60 * 1000; // 20 minutes

// Colors for output
const colors = {
  reset: "\x1b[0m",
  green: "\x1b[32m",
  red: "\x1b[31m",
  yellow: "\x1b[33m",
  blue: "\x1b[34m",
  gray: "\x1b[90m",
};

// Logging utilities
function log(message: string) {
  console.log(`${colors.green}[BUILD]${colors.reset} ${message}`);
}

function info(message: string) {
  console.log(`${colors.blue}[INFO]${colors.reset} ${message}`);
}

function warn(message: string) {
  console.log(`${colors.yellow}[WARN]${colors.reset} ${message}`);
}

function error(message: string): never {
  console.error(`${colors.red}[ERROR]${colors.reset} ${message}`);
  Deno.exit(1);
}

function success(message: string) {
  console.log(`${colors.green}[✓]${colors.reset} ${message}`);
}

/**
 * Expand ~ in paths to home directory
 */
function expandPath(path: string): string {
  if (path.startsWith("~")) {
    const home = Deno.env.get("HOME");
    if (!home) throw new Error("HOME not set");
    return join(home, path.slice(1));
  }
  return path;
}

/**
 * Get current machine hostname
 */
async function getCurrentMachine(): Promise<"pluto" | "aivcs"> {
  const cmd = new Deno.Command("hostname", { args: ["-s"] });
  const output = await cmd.output();
  const hostname = new TextDecoder().decode(output.stdout).trim().toLowerCase();

  if (hostname.includes("pluto")) return "pluto";
  if (hostname.includes("aivcs")) return "aivcs";

  throw new Error(`Unknown machine: ${hostname}`);
}

/**
 * Detect build system (Make, Cargo, NPM, Nix)
 */
async function detectBuildSystem(
  projectPath: string
): Promise<"make" | "cargo" | "npm" | "nix" | "unknown"> {
  const expanded = expandPath(projectPath);

  // Check for build system files
  const files = ["Makefile", "Cargo.toml", "package.json", "flake.nix"];

  for (const file of files) {
    try {
      await Deno.stat(`${expanded}/${file}`);
      if (file === "Makefile") return "make";
      if (file === "Cargo.toml") return "cargo";
      if (file === "package.json") return "npm";
      if (file === "flake.nix") return "nix";
    } catch {
      // File doesn't exist, continue
    }
  }

  return "unknown";
}

/**
 * Build command factory
 */
function getBuildCommand(
  buildSystem: string,
  buildType: string
): string[] {
  switch (buildSystem) {
    case "make":
      return ["make", "build"];
    case "cargo":
      return [
        "cargo",
        "build",
        "--release",
        "--target",
        "wasm32-unknown-unknown",
      ];
    case "npm":
      return ["npm", "run", "build"];
    case "nix":
      return ["nix", "flake", "check"];
    default:
      throw new Error(`Unknown build system: ${buildSystem}`);
  }
}

/**
 * Build locally
 */
async function buildLocal(
  projectPath: string,
  buildType: string = "release"
): Promise<void> {
  const expanded = expandPath(projectPath);
  const current = await getCurrentMachine();

  log(`Starting local ${buildType} build in ${expanded}...`);

  // Check directory exists
  try {
    await Deno.stat(expanded);
  } catch {
    error(`Project path not found: ${expanded}`);
  }

  // Detect build system
  const buildSystem = await detectBuildSystem(projectPath);
  log(`Detected build system: ${buildSystem}`);

  if (buildSystem === "unknown") {
    error("Unknown build system. Add Makefile, Cargo.toml, package.json, or flake.nix");
  }

  // Get build command
  const cmd = getBuildCommand(buildSystem, buildType);
  log(`Running: ${cmd.join(" ")}`);

  // Execute build
  const command = new Deno.Command(cmd[0], {
    args: cmd.slice(1),
    cwd: expanded,
    stdout: "inherit",
    stderr: "inherit",
  });

  const result = await command.output();

  if (!result.success) {
    error(`Build failed on ${current} (exit code: ${result.code})`);
  }

  success(`Build succeeded on ${current}`);
}

/**
 * Trigger build on remote machine via SSH
 */
async function buildRemote(
  remoteHost: string,
  projectPath: string,
  buildType: string = "release"
): Promise<void> {
  const expanded = expandPath(projectPath);

  log(`Triggering ${buildType} build on ${remoteHost}...`);
  log(`Project path: ${expanded}`);

  const remote = remoteHost.includes("aivcs")
    ? MACHINES.aivcs
    : MACHINES.pluto;

  const buildScript = `
    set -euo pipefail
    cd "${expanded}" || { echo "ERROR: Path not found"; exit 1; }

    # Detect build system
    if [[ -f "Makefile" ]]; then
      BUILD_SYS="make"
    elif [[ -f "Cargo.toml" ]]; then
      BUILD_SYS="cargo"
    elif [[ -f "package.json" ]]; then
      BUILD_SYS="npm"
    elif [[ -f "flake.nix" ]]; then
      BUILD_SYS="nix"
    else
      echo "ERROR: Unknown build system"
      exit 1
    fi

    echo "[BUILD] Detected: \$BUILD_SYS"

    case \$BUILD_SYS in
      make)
        echo "[BUILD] Running: make build"
        make build
        ;;
      cargo)
        echo "[BUILD] Running: cargo build --release --target wasm32-unknown-unknown"
        cargo build --release --target wasm32-unknown-unknown
        ;;
      nix)
        echo "[BUILD] Running: nix flake check"
        nix flake check
        ;;
      npm)
        echo "[BUILD] Running: npm run build"
        npm run build
        ;;
    esac
  `;

  const sshCmd = new Deno.Command("ssh", {
    args: [
      "-i",
      `${Deno.env.get("HOME")}/.ssh/id_ed25519`,
      `-o`,
      "StrictHostKeyChecking=accept-new",
      `${remote.user}@${remoteHost}`,
      "bash",
      "-c",
      buildScript,
    ],
    stdout: "inherit",
    stderr: "inherit",
  });

  const result = await sshCmd.output();

  if (!result.success) {
    error(`Remote build on ${remoteHost} failed (exit code: ${result.code})`);
  }

  success(`Remote build on ${remoteHost} succeeded!`);
}

/**
 * Parallel builds on both machines
 */
async function buildParallel(
  projectPath: string,
  buildType: string = "release"
): Promise<void> {
  const current = await getCurrentMachine();
  const remote = current === "pluto" ? "aivcs.local" : "192.168.1.68";

  log("Starting parallel builds on both machines...");
  log(`Local: ${current}`);
  log(`Remote: ${remote}`);

  const localPromise = buildLocal(projectPath, buildType).catch((e) => {
    console.error(`Local build error: ${e.message}`);
    return false;
  });

  const remotePromise = buildRemote(remote, projectPath, buildType).catch(
    (e) => {
      console.error(`Remote build error: ${e.message}`);
      return false;
    }
  );

  const [localSuccess, remoteSuccess] = await Promise.all([
    localPromise,
    remotePromise,
  ]);

  console.log("");
  log("════════════════════════════════════════════════════════");

  if (localSuccess !== false && remoteSuccess !== false) {
    success("✓ Both builds succeeded!");
    log("Artifacts available on both machines");
  } else {
    if (localSuccess === false) {
      error("Local build failed");
    }
    if (remoteSuccess === false) {
      error("Remote build failed");
    }
  }
}

/**
 * Check system health and connectivity
 */
async function checkStatus(): Promise<void> {
  const current = await getCurrentMachine();
  const machine = MACHINES[current];

  console.log("");
  log(`Current machine: ${current.toUpperCase()} (${machine.hostname})`);

  // Check Thunderbolt connectivity
  const pingAivcs = new Deno.Command("ping", {
    args: ["-c", "1", "-t", "1", MACHINES.aivcs.thunderbolt_ip],
    stdout: "null",
    stderr: "null",
  });

  const pingResult = await pingAivcs.output();
  const thunderboltOk = pingResult.success;
  log(
    `Thunderbolt connectivity: ${thunderboltOk ? "✓ OK" : "✗ FAILED"}`
  );

  // Check SSH
  const sshCheck = new Deno.Command("ssh", {
    args: [
      "-i",
      `${Deno.env.get("HOME")}/.ssh/id_ed25519`,
      "-o",
      "ConnectTimeout=5",
      `${MACHINES.aivcs.user}@aivcs.local`,
      "echo OK",
    ],
    stdout: "null",
    stderr: "null",
  });

  const sshResult = await sshCheck.output();
  const sshOk = sshResult.success;
  log(`SSH to aivcs: ${sshOk ? "✓ OK" : "✗ FAILED"}`);

  console.log("");
}

/**
 * Main CLI handler
 */
async function main() {
  const args = Deno.args;
  const command = args[0];

  try {
    switch (command) {
      case "status":
        await checkStatus();
        break;

      case "local":
        await buildLocal(
          args[1] || DATA_FABRIC_PATH,
          args[2] || "release"
        );
        break;

      case "remote":
        if (!args[1]) {
          error("Usage: build-coordinator.ts remote <host> [path] [type]");
        }
        await buildRemote(
          args[1],
          args[2] || DATA_FABRIC_PATH,
          args[3] || "release"
        );
        break;

      case "parallel":
        await buildParallel(
          args[1] || DATA_FABRIC_PATH,
          args[2] || "release"
        );
        break;

      case "help":
      case "-h":
      case "--help":
      default:
        console.log(`
Multi-Agent Build Coordinator (TypeScript/Deno)

USAGE:
  ./build-coordinator.ts <command> [args...]

COMMANDS:
  status                          Check connectivity and system health
  local [path] [type]             Build locally (auto-detects Make/Cargo/NPM/Nix)
  remote <host> [path] [type]     Trigger build on remote machine via SSH
  parallel [path] [type]          Build on both machines in parallel

EXAMPLES:
  # Check system health
  ./build-coordinator.ts status

  # Build locally
  ./build-coordinator.ts local ~/engineering/code/data-fabric release

  # Trigger build on aivcs
  ./build-coordinator.ts remote aivcs.local ~/engineering/code/data-fabric release

  # Parallel builds (recommended)
  ./build-coordinator.ts parallel ~/engineering/code/data-fabric release

SUPPORTED BUILD SYSTEMS:
  • Makefile (make build)
  • Cargo.toml (cargo build --release --target wasm32-unknown-unknown)
  • package.json (npm run build)
  • flake.nix (nix flake check)

NOTES:
  - Auto-detects build system from project files
  - Requires Deno runtime and SSH key-based auth
  - Uses Thunderbolt bridge for low-latency coordination
  - Perfect for multi-agent data-fabric development
        `);
    }
  } catch (err) {
    error(`${err.message}`);
  }
}

if (import.meta.main) {
  main();
}
