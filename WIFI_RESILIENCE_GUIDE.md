# WiFi Resilience Guide

**Status:** WiFi-optimized build coordinator deployed  
**Date:** 2026-04-20  
**Mode:** Retry + Exponential Backoff

---

## Overview

Since aivcs.local is WiFi-only, the build coordinator has been enhanced with **retry logic, exponential backoff, and health checks** to handle WiFi unreliability.

**Key Improvements:**
- ✅ Automatic retry on SSH failures (3 attempts)
- ✅ Exponential backoff (500ms → 5000ms)
- ✅ WiFi health monitoring (latency detection)
- ✅ Connection validation before builds
- ✅ Better error messages for debugging

---

## How It Works

### Retry Strategy

```
Attempt 1 → FAIL → Wait 500ms
Attempt 2 → FAIL → Wait 1000ms  (2x backoff)
Attempt 3 → FAIL → Wait 2000ms  (2x backoff)
Attempt 4 → Final attempt
```

### What Gets Retried

- **SSH connections** (connection failures)
- **Remote builds** (when SSH connection drops)
- **NOT build processes** (if build fails, it fails)

### What Doesn't Get Retried

- **Local builds** (runs on current machine, no SSH)
- **Build logic errors** (bad Makefile, missing files)
- **Compilation errors** (actual build failures)

---

## Using WiFi Mode

### Status Check (with WiFi diagnostics)

```bash
make build-status
```

**Output shows:**
```
[HEALTH] Checking WiFi quality to aivcs.local...
[HEALTH] WiFi latency: round-trip min/avg/max/stddev = 4.946/6.399/7.255/1.033 ms
[SSH] Checking SSH connectivity (with retry capability)...
[SSH] SSH to aivcs: ✓ OK (with retry)
```

**WiFi Quality Interpretation:**
- **< 5ms:** Excellent (5GHz or close to router)
- **5-20ms:** Good (normal WiFi distance)
- **20-50ms:** Fair (congestion or distance)
- **> 50ms:** Poor (move closer or reduce interference)

### Local Build (WiFi-independent)

```bash
make build-local
```

✅ **No retries needed** - runs locally, no network involved

### Remote Build (with WiFi resilience)

```bash
make build-remote
```

**Will retry up to 3 times** with exponential backoff if WiFi drops.

### Parallel Build (both with resilience)

```bash
make build-parallel
```

**Each machine has retry logic:**
- Local build: runs directly
- Remote build: retries on WiFi failure

If WiFi is unreliable, you may see:
```
[RETRY] Attempt 1 after 500ms (WiFi reliability check)
[RETRY] Attempt 2 after 1000ms (WiFi reliability check)
[RETRY] Attempt 3 after 2000ms (WiFi reliability check)
```

---

## WiFi Configuration

**Built-in defaults:**
```
Max retries: 3
Initial backoff: 500ms
Max backoff: 5000ms
Connection timeout: 30s
```

To customize, edit `src/main.rs`:

```rust
const WIFI_CONFIG: WiFiConfig = WiFiConfig {
    max_retries: 5,              // More attempts for flaky WiFi
    initial_backoff_ms: 1000,    // Start with 1s
    max_backoff_ms: 10000,       // Up to 10s
    connection_timeout_secs: 60, // 60s timeout
};
```

Then rebuild:
```bash
cargo build --release
```

---

## Troubleshooting WiFi Issues

### Problem: "SSH connection attempt X failed"

**Cause:** WiFi dropped or unstable  
**Solution:**
1. Check WiFi signal strength: `airport -I` (macOS)
2. Move closer to router
3. Switch to 5GHz band (less interference)
4. Check other devices on WiFi

### Problem: "SSH connection attempt X failed" repeatedly

**Cause:** Persistent WiFi issue (interference, distance, congestion)  
**Solutions:**
1. **Immediate:** Use local builds only until WiFi improves
2. **Short-term:** Move router or add WiFi mesh
3. **Long-term:** Reconnect Thunderbolt cable to aivcs

### Problem: Remote build succeeds but artifacts missing

**Cause:** SSH connection dropped after build started  
**Solution:**
1. Rerun: `make build-parallel` (will retry)
2. Or use local builds only if WiFi is unstable

### Problem: Build hangs/timeout

**Cause:** Network latency or WiFi connection reset  
**Solutions:**
```bash
# Increase timeout (edit src/main.rs):
connection_timeout_secs: 60,  # Default is 30s

# Or rebuild locally and scp artifacts:
make build-local
scp build/worker.wasm aivcs@aivcs.local:~/engineering/code/data-fabric/build/
```

---

## WiFi Health Monitoring

The coordinator actively monitors WiFi health:

**Automatic checks:**
- Ping latency (min/avg/max reported)
- SSH connection reliability (with retries)
- Network timeouts (graceful degradation)

**Manual checks:**
```bash
# Check WiFi latency
ping -c 5 aivcs.local

# Check network route
traceroute aivcs.local

# List WiFi networks
airport -s  # macOS
```

---

## Performance Impact

| Scenario | WiFi Latency | Build Time | Impact |
|----------|-------------|-----------|--------|
| Good WiFi (4-10ms) | No retries | ~2-3min | Minimal |
| Fair WiFi (20-50ms) | Occasional retries | ~3-5min | +30% |
| Poor WiFi (>100ms) | Frequent retries | ~5-10min+ | +100% |
| WiFi drop mid-build | 3 full retries | ~5-10min | High |

**Recommendation:** If WiFi latency consistently > 50ms, consider:
1. **Reconnect Thunderbolt** (sub-1ms latency)
2. **Use local builds only** (avoid SSH)
3. **Improve WiFi** (mesh network, relocate router)

---

## Best Practices for WiFi Mode

### ✅ Do

- Run `make build-status` before important builds
- Use `make build-local` when WiFi is unreliable
- Check WiFi signal strength before large builds
- Keep WiFi router in clear, central location
- Use 5GHz band (less interference)

### ❌ Don't

- Run `make build-parallel` on poor WiFi (will timeout)
- Assume retries will fix fundamental WiFi problems
- Ignore "WiFi quality" warnings
- Build during peak WiFi usage (gaming, streaming)

---

## When to Reconnect Thunderbolt

**Consider Thunderbolt if:**
```
Frequent SSH failures
↓
WiFi latency consistently > 50ms
↓
Build timeouts despite retries
↓
Need guaranteed sub-1ms latency
```

**Reconnection process:**
1. Connect Thunderbolt cable between Pluto and aivcs
2. System will auto-enable Thunderbolt bridge
3. Coordinator will use Thunderbolt instead of WiFi
4. No code changes needed - it's automatic

---

## API Reference

### Status Check
```bash
./build-coordinator status
```

**Returns:** WiFi latency, SSH health, retry configuration

### Local Build
```bash
./build-coordinator local ~/engineering/code/data-fabric release
```

**No retries** - runs directly on current machine

### Remote Build
```bash
./build-coordinator remote aivcs.local ~/engineering/code/data-fabric release
```

**With retries** - up to 3 attempts with exponential backoff

### Parallel Build
```bash
./build-coordinator parallel ~/engineering/code/data-fabric release
```

**Both with resilience** - local + remote with retry logic

---

## Monitoring & Logs

**See retry activity:**
```bash
# Run with verbose output
make build-remote 2>&1 | grep -i retry
```

**Sample output:**
```
[RETRY] Attempt 1 after 500ms (WiFi reliability check)
[RETRY] Attempt 2 after 1000ms (WiFi reliability check)
[✓] Remote build on aivcs.local succeeded!
```

---

## Fallback Strategies

### Strategy 1: Local Only (WiFi Emergency)

```bash
# Skip remote builds entirely
make build-local

# Then manually sync to aivcs
scp build/worker.wasm aivcs@aivcs.local:~/engineering/code/data-fabric/build/
```

### Strategy 2: Wait for WiFi to Stabilize

```bash
# Check WiFi quality
watch -n 1 'ping -c 1 aivcs.local | grep rtt'

# When latency is stable, run build
make build-parallel
```

### Strategy 3: Use Wired Connection

```bash
# Best option: Reconnect Thunderbolt
# Or use Ethernet (if available)

# Then builds run sub-1ms latency
make build-parallel  # Will complete in ~2-3min
```

---

## FAQ

**Q: Why does remote build retry on WiFi?**  
A: SSH can fail temporarily from network drops. Retry gives it a chance to reconnect.

**Q: Will retries make my build take longer?**  
A: Only if WiFi fails. Successful builds complete normally (no retry overhead).

**Q: What if WiFi stays down?**  
A: After 3 retries (max 5000ms backoff), build fails. Use local builds or fix WiFi.

**Q: Should I always use parallel builds?**  
A: On good WiFi (latency < 20ms), yes. On poor WiFi, use local builds.

**Q: Can I customize retry count?**  
A: Yes, edit `src/main.rs`, change `max_retries`, then `cargo build --release`.

---

## Support

**WiFi issues?** Check:
1. Signal strength: `airport -I`
2. Network congestion: `nethogs` or Activity Monitor
3. Channel interference: `airport -s`
4. Router proximity and orientation

**Build still failing?** Try:
1. `make build-local` (eliminates WiFi)
2. Check `/tmp/data-fabric-*.log` for errors
3. Reconnect Thunderbolt (fastest option)

---

*WiFi resilience enables multi-agent builds on unreliable networks.* 🚀

---

**Build Coordinator v0.2 (WiFi-optimized)**  
Released 2026-04-20
