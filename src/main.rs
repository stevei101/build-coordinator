use anyhow::{anyhow, Context, Result};
use clap::{Parser, Subcommand};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use std::thread;

/// Multi-Agent Build Coordinator
/// Coordinates builds across Pluto.local and aivcs.local machines
/// Optimized for WiFi with retry logic and health checks
#[derive(Parser)]
#[command(author, version, about, long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

/// Configuration for WiFi resilience
struct WiFiConfig {
    max_retries: u32,
    initial_backoff_ms: u64,
    max_backoff_ms: u64,
    connection_timeout_secs: u64,
}

impl Default for WiFiConfig {
    fn default() -> Self {
        Self {
            max_retries: 3,
            initial_backoff_ms: 500,
            max_backoff_ms: 5000,
            connection_timeout_secs: 30,
        }
    }
}

#[derive(Subcommand)]
enum Commands {
    /// Check system health and connectivity
    Status,

    /// Build locally (auto-detects Make/Cargo/NPM/Nix)
    Local {
        /// Project path (defaults to ~/engineering/code/data-fabric)
        #[arg(default_value = "~/engineering/code/data-fabric")]
        path: String,

        /// Build type (release/debug)
        #[arg(default_value = "release")]
        build_type: String,
    },

    /// Trigger build on remote machine via SSH
    Remote {
        /// Remote host (aivcs.local or IP)
        host: String,

        /// Project path
        #[arg(default_value = "~/engineering/code/data-fabric")]
        path: String,

        /// Build type
        #[arg(default_value = "release")]
        build_type: String,
    },

    /// Build on both machines in parallel
    Parallel {
        /// Project path
        #[arg(default_value = "~/engineering/code/data-fabric")]
        path: String,

        /// Build type
        #[arg(default_value = "release")]
        build_type: String,
    },
}

/// Configuration for machines
struct MachineConfig {
    hostname: &'static str,
    user: &'static str,
    ip: &'static str,
}

const PLUTO: MachineConfig = MachineConfig {
    hostname: "Pluto.local",
    user: "stevenirvin",
    ip: "192.168.1.68",
};

const AIVCS: MachineConfig = MachineConfig {
    hostname: "aivcs.local",
    user: "aivcs",
    ip: "192.168.1.67",
};

const BUILD_TIMEOUT_SECS: u64 = 1200; // 20 minutes
const WIFI_CONFIG: WiFiConfig = WiFiConfig {
    max_retries: 3,
    initial_backoff_ms: 500,
    max_backoff_ms: 5000,
    connection_timeout_secs: 30,
};

/// Detected build system
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BuildSystem {
    Make,
    Cargo,
    Npm,
    Nix,
}

impl BuildSystem {
    fn to_string(&self) -> &'static str {
        match self {
            Self::Make => "make",
            Self::Cargo => "cargo",
            Self::Npm => "npm",
            Self::Nix => "nix",
        }
    }

    fn build_command(&self) -> Vec<&str> {
        match self {
            Self::Make => vec!["make", "build"],
            Self::Cargo => vec![
                "cargo",
                "build",
                "--release",
                "--target",
                "wasm32-unknown-unknown",
            ],
            Self::Npm => vec!["npm", "run", "build"],
            Self::Nix => vec!["nix", "flake", "check"],
        }
    }
}

/// Expand ~ to home directory
fn expand_path(path: &str) -> Result<PathBuf> {
    if path.starts_with('~') {
        let home = dirs::home_dir().ok_or_else(|| anyhow!("HOME directory not found"))?;
        Ok(home.join(&path[2..]))
    } else {
        Ok(PathBuf::from(path))
    }
}

/// Exponential backoff calculator
fn calculate_backoff(attempt: u32, config: &WiFiConfig) -> u64 {
    let base_backoff = config.initial_backoff_ms as f64 * (2.0_f64).powi(attempt as i32);
    std::cmp::min(base_backoff as u64, config.max_backoff_ms)
}

/// Retry SSH command with exponential backoff
fn ssh_with_retry<F>(
    config: &WiFiConfig,
    host: &str,
    user: &str,
    script: &str,
    description: &str,
    mut on_retry: F,
) -> Result<()>
where
    F: FnMut(u32, u64),
{
    let home = dirs::home_dir().ok_or_else(|| anyhow!("HOME not found"))?;
    let ssh_key = home.join(".ssh/id_ed25519");

    for attempt in 0..=config.max_retries {
        let result = Command::new("ssh")
            .arg("-i")
            .arg(&ssh_key)
            .arg("-o")
            .arg("ConnectTimeout=10")
            .arg("-o")
            .arg("StrictHostKeyChecking=accept-new")
            .arg(format!("{}@{}", user, host))
            .arg("bash")
            .arg("-c")
            .arg(script)
            .output();

        match result {
            Ok(output) if output.status.success() => {
                println!("{}", String::from_utf8_lossy(&output.stdout));
                return Ok(());
            }
            Ok(output) => {
                eprintln!("{}", String::from_utf8_lossy(&output.stderr));
                if attempt < config.max_retries {
                    let backoff = calculate_backoff(attempt, config);
                    on_retry(attempt + 1, backoff);
                    thread::sleep(Duration::from_millis(backoff));
                    continue;
                }
                return Err(anyhow!(
                    "{} failed on {} (exit code: {:?})",
                    description,
                    host,
                    output.status.code()
                ));
            }
            Err(e) => {
                eprintln!("[WARN] SSH connection attempt {} failed: {}", attempt + 1, e);
                if attempt < config.max_retries {
                    let backoff = calculate_backoff(attempt, config);
                    on_retry(attempt + 1, backoff);
                    println!("[RETRY] Waiting {}ms before retry...", backoff);
                    thread::sleep(Duration::from_millis(backoff));
                    continue;
                }
                return Err(anyhow!(
                    "SSH to {} failed after {} retries: {}",
                    host,
                    config.max_retries + 1,
                    e
                ));
            }
        }
    }

    Err(anyhow!("Unexpected: retry loop exhausted"))
}

/// Check connection health (WiFi quality indicator)
fn check_connection_health(host: &str) -> Result<()> {
    let output = Command::new("ping")
        .arg("-c")
        .arg("2")
        .arg("-t")
        .arg("3")
        .arg(host)
        .output()
        .context("Failed to ping")?;

    if output.status.success() {
        Ok(())
    } else {
        Err(anyhow!("Connection to {} is unreliable", host))
    }
}

/// Get current machine hostname
fn get_current_machine() -> Result<String> {
    let output = Command::new("hostname")
        .arg("-s")
        .output()
        .context("Failed to run hostname command")?;

    let hostname = String::from_utf8(output.stdout)?
        .trim()
        .to_lowercase();

    Ok(hostname)
}

/// Detect build system by checking for Makefile, Cargo.toml, etc.
fn detect_build_system(project_path: &Path) -> Result<BuildSystem> {
    let files = vec![
        ("Makefile", BuildSystem::Make),
        ("Cargo.toml", BuildSystem::Cargo),
        ("package.json", BuildSystem::Npm),
        ("flake.nix", BuildSystem::Nix),
    ];

    for (file, system) in files {
        if project_path.join(file).exists() {
            return Ok(system);
        }
    }

    Err(anyhow!(
        "Unknown build system. Add Makefile, Cargo.toml, package.json, or flake.nix"
    ))
}

/// Build locally
async fn build_local(path: &str, build_type: &str) -> Result<()> {
    let expanded = expand_path(path)?;
    let current_machine = get_current_machine()?;

    println!("[BUILD] Starting local {} build in {}", build_type, expanded.display());

    // Check directory exists
    if !expanded.exists() {
        return Err(anyhow!("Project path not found: {}", expanded.display()));
    }

    // Detect build system
    let build_system = detect_build_system(&expanded)?;
    println!("[BUILD] Detected build system: {}", build_system.to_string());

    // Get build command
    let cmd = build_system.build_command();
    println!("[BUILD] Running: {}", cmd.join(" "));

    // Execute build
    let mut cmd_builder = Command::new(cmd[0]);
    cmd_builder
        .args(&cmd[1..])
        .current_dir(&expanded);

    let output = cmd_builder.output().context("Failed to execute build")?;

    if !output.status.success() {
        eprintln!("{}", String::from_utf8_lossy(&output.stderr));
        return Err(anyhow!(
            "Build failed on {} (exit code: {:?})",
            current_machine,
            output.status.code()
        ));
    }

    println!("{}", String::from_utf8_lossy(&output.stdout));
    println!("[✓] Build succeeded on {}", current_machine);

    Ok(())
}

/// Trigger build on remote machine via SSH with WiFi resilience
async fn build_remote(remote_host: &str, path: &str, build_type: &str) -> Result<()> {
    let expanded = expand_path(path)?;

    println!(
        "[BUILD] Triggering {} build on {}...",
        build_type, remote_host
    );
    println!("[BUILD] Project path: {}", expanded.display());

    // Check connection health first
    println!("[HEALTH] Checking connection to {}...", remote_host);
    if let Err(e) = check_connection_health(remote_host) {
        println!("[WARN] {} (will retry on SSH)", e);
    }

    let remote = if remote_host.contains("aivcs") {
        &AIVCS
    } else {
        &PLUTO
    };

    let build_script = format!(
        r#"
    set -euo pipefail
    cd "{}" || {{ echo "ERROR: Path not found"; exit 1; }}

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

    echo "[BUILD] Detected: $BUILD_SYS"

    case $BUILD_SYS in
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
    "#,
        expanded.display()
    );

    // Use retry logic for WiFi resilience
    ssh_with_retry(
        &WIFI_CONFIG,
        remote_host,
        remote.user,
        &build_script,
        "Remote build",
        |attempt, backoff| {
            println!(
                "[RETRY] Attempt {} after {}ms (WiFi reliability check)",
                attempt, backoff
            );
        },
    )?;

    println!("[✓] Remote build on {} succeeded!", remote_host);
    Ok(())
}

/// Build on both machines in parallel
async fn build_parallel(path: &str, build_type: &str) -> Result<()> {
    let current = get_current_machine()?;
    let remote = if current.contains("pluto") {
        "aivcs.local"
    } else {
        "192.168.1.68"
    };

    println!("[BUILD] Starting parallel builds on both machines...");
    println!("[BUILD] Local: {}", current);
    println!("[BUILD] Remote: {}", remote);

    let path_local = path.to_string();
    let path_remote = path.to_string();
    let remote_str = remote.to_string();
    let build_type_local = build_type.to_string();
    let build_type_remote = build_type.to_string();

    let local_task = tokio::spawn(async move {
        build_local(&path_local, &build_type_local).await
    });

    let remote_task = tokio::spawn(async move {
        build_remote(&remote_str, &path_remote, &build_type_remote).await
    });

    let (local_result, remote_result) =
        tokio::join!(local_task, remote_task);

    println!("");
    println!("[BUILD] ════════════════════════════════════════════════════════");

    let local_ok = local_result.is_ok() && local_result.as_ref().unwrap().is_ok();
    let remote_ok = remote_result.is_ok() && remote_result.as_ref().unwrap().is_ok();

    if local_ok && remote_ok {
        println!("[✓] Both builds succeeded!");
        println!("[BUILD] Artifacts available on both machines");
        Ok(())
    } else {
        if !local_ok {
            if let Ok(Err(e)) = local_result {
                println!("[ERROR] Local build failed: {}", e);
            }
        }
        if !remote_ok {
            if let Ok(Err(e)) = remote_result {
                println!("[ERROR] Remote build failed: {}", e);
            }
        }
        Err(anyhow!("One or more builds failed"))
    }
}

/// Check system health and connectivity (WiFi optimized)
async fn check_status() -> Result<()> {
    let current = get_current_machine()?;

    println!();
    println!("[BUILD] Current machine: {} ({})", current.to_uppercase(), PLUTO.hostname);
    println!("[INFO] WiFi mode: Optimized for reliability with retries");

    // Check WiFi connectivity (ping latency)
    println!("[HEALTH] Checking WiFi quality to aivcs.local...");
    let ping_output = Command::new("ping")
        .arg("-c")
        .arg("3")
        .arg("aivcs.local")
        .output();

    match ping_output {
        Ok(output) if output.status.success() => {
            let output_str = String::from_utf8_lossy(&output.stdout);
            if let Some(time_line) = output_str.lines().find(|l| l.contains("min/avg/max")) {
                println!("[HEALTH] WiFi latency: {}", time_line);
            } else {
                println!("[HEALTH] WiFi connectivity: ✓ OK");
            }
        }
        _ => println!("[WARN] WiFi connectivity: Unreliable (retries will help)"),
    }

    // Check SSH with retries (simulated)
    println!("[SSH] Checking SSH connectivity (with retry capability)...");
    let home = dirs::home_dir().context("HOME not found")?;
    let ssh_key = home.join(".ssh/id_ed25519");

    let mut ssh_ok = false;
    for attempt in 0..2 {
        let ssh_output = Command::new("ssh")
            .arg("-i")
            .arg(&ssh_key)
            .arg("-o")
            .arg("ConnectTimeout=5")
            .arg("-o")
            .arg("BatchMode=yes")
            .arg(format!("{}@aivcs.local", AIVCS.user))
            .arg("echo OK")
            .output();

        if ssh_output.is_ok_and(|o| o.status.success()) {
            ssh_ok = true;
            break;
        }
        if attempt < 1 {
            println!("[RETRY] SSH attempt {} failed, retrying...", attempt + 1);
            thread::sleep(Duration::from_millis(500));
        }
    }

    println!(
        "[SSH] SSH to aivcs: {}",
        if ssh_ok { "✓ OK (with retry)" } else { "✗ FAILED" }
    );

    // WiFi recommendations
    println!();
    println!("[INFO] WiFi Configuration:");
    println!("  • Max retries: {}", WIFI_CONFIG.max_retries);
    println!("  • Initial backoff: {}ms", WIFI_CONFIG.initial_backoff_ms);
    println!("  • Max backoff: {}ms", WIFI_CONFIG.max_backoff_ms);
    println!("  • Connection timeout: {}s", WIFI_CONFIG.connection_timeout_secs);

    if !ssh_ok {
        println!();
        println!("[WARN] SSH connectivity is poor. Recommendations:");
        println!("  1. Check WiFi signal strength");
        println!("  2. Move closer to WiFi router");
        println!("  3. Reduce WiFi interference (2.4GHz → 5GHz)");
        println!("  4. Check network bandwidth");
    }

    println!();
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt::init();

    let cli = Cli::parse();

    match cli.command {
        Commands::Status => check_status().await?,
        Commands::Local { path, build_type } => build_local(&path, &build_type).await?,
        Commands::Remote { host, path, build_type } => {
            build_remote(&host, &path, &build_type).await?
        }
        Commands::Parallel { path, build_type } => build_parallel(&path, &build_type).await?,
    }

    Ok(())
}
