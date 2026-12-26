use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;
use unifymem_core::PressureLevel;

#[derive(Debug, Error)]
pub enum MonitorError {
    #[error("command `{cmd}` failed: {message}")]
    CommandFailed { cmd: String, message: String },
    #[error("failed to parse output from `{source_name}`: {detail}")]
    ParseError { source_name: String, detail: String },
}

/// Snapshot of system unified memory and swap utilization.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemorySnapshot {
    pub timestamp_epoch_ms: u64,
    pub total_bytes: u64,
    pub active_bytes: u64,
    pub wired_bytes: u64,
    pub compressed_bytes: u64,
    pub free_bytes: u64,
    pub inactive_bytes: u64,
    pub speculative_bytes: u64,
    pub used_bytes: u64,
    pub swap_total_bytes: u64,
    pub swap_used_bytes: u64,
    pub pressure_level: PressureLevel,
    pub pressure_ratio: f32,
    pub page_size_bytes: u64,
    pub platform: String,
}

/// Process information bound to a local TCP listening port.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcessPortInfo {
    pub pid: u32,
    pub name: String,
    pub port: u16,
    pub rss_bytes: u64,
    pub command: String,
    pub cpu_percent: Option<f32>,
}

pub fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn classify_pressure(
    ratio: f32,
    soft_threshold: f32,
    critical_threshold: f32,
) -> PressureLevel {
    if ratio >= critical_threshold {
        PressureLevel::Critical
    } else if ratio >= soft_threshold {
        PressureLevel::Warning
    } else {
        PressureLevel::Normal
    }
}

/// Collects a real unified memory snapshot on macOS via `sysctl` and `vm_stat`,
/// returning a safe stub snapshot on non-macOS platforms.
pub fn collect_memory_snapshot() -> Result<MemorySnapshot, MonitorError> {
    #[cfg(target_os = "macos")]
    {
        collect_macos_memory_snapshot()
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(MemorySnapshot {
            timestamp_epoch_ms: now_epoch_ms(),
            total_bytes: 0,
            active_bytes: 0,
            wired_bytes: 0,
            compressed_bytes: 0,
            free_bytes: 0,
            inactive_bytes: 0,
            speculative_bytes: 0,
            used_bytes: 0,
            swap_total_bytes: 0,
            swap_used_bytes: 0,
            pressure_level: PressureLevel::Normal,
            pressure_ratio: 0.0,
            page_size_bytes: 4096,
            platform: std::env::consts::OS.to_string(),
        })
    }
}

/// Inspects listening processes on the given local TCP ports using `lsof` + `ps`
/// on macOS. Returns an empty list on non-macOS platforms.
pub fn inspect_port_processes(ports: &[u16]) -> Result<Vec<ProcessPortInfo>, MonitorError> {
    #[cfg(target_os = "macos")]
    {
        inspect_macos_port_processes(ports)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = ports;
        Ok(Vec::new())
    }
}

#[cfg(target_os = "macos")]
fn run_cmd(program: &str, args: &[&str]) -> Result<String, MonitorError> {
    let output =
        Command::new(program)
            .args(args)
            .output()
            .map_err(|e| MonitorError::CommandFailed {
                cmd: format!("{program} {}", args.join(" ")),
                message: e.to_string(),
            })?;
    if !output.status.success() {
        return Err(MonitorError::CommandFailed {
            cmd: format!("{program} {}", args.join(" ")),
            message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

#[cfg(target_os = "macos")]
fn collect_macos_memory_snapshot() -> Result<MemorySnapshot, MonitorError> {
    let memsize_out = run_cmd("sysctl", &["-n", "hw.memsize"])?;
    let total_bytes = memsize_out
        .trim()
        .parse::<u64>()
        .map_err(|e| MonitorError::ParseError {
            source_name: "sysctl hw.memsize".to_string(),
            detail: e.to_string(),
        })?;

    let vm_out = run_cmd("vm_stat", &[])?;
    let vm = parse_vm_stat(&vm_out)?;

    let swap_out = run_cmd("sysctl", &["-n", "vm.swapusage"]).unwrap_or_default();
    let (swap_total_bytes, swap_used_bytes) = parse_swap_usage(&swap_out);

    let used_bytes = vm
        .active_bytes
        .saturating_add(vm.wired_bytes)
        .saturating_add(vm.compressed_bytes);
    let pressure_ratio = if total_bytes > 0 {
        (used_bytes as f64 / total_bytes as f64).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };

    Ok(MemorySnapshot {
        timestamp_epoch_ms: now_epoch_ms(),
        total_bytes,
        active_bytes: vm.active_bytes,
        wired_bytes: vm.wired_bytes,
        compressed_bytes: vm.compressed_bytes,
        free_bytes: vm.free_bytes,
        inactive_bytes: vm.inactive_bytes,
        speculative_bytes: vm.speculative_bytes,
        used_bytes,
        swap_total_bytes,
        swap_used_bytes,
        pressure_level: classify_pressure(pressure_ratio, 0.78, 0.90),
        pressure_ratio,
        page_size_bytes: vm.page_size_bytes,
        platform: "macos".to_string(),
    })
}

#[cfg(target_os = "macos")]
fn inspect_macos_port_processes(ports: &[u16]) -> Result<Vec<ProcessPortInfo>, MonitorError> {
    if ports.is_empty() {
        return Ok(Vec::new());
    }
    let unique_ports: BTreeSet<u16> = ports.iter().copied().collect();
    let port_spec = unique_ports
        .iter()
        .map(|p| format!(":{p}"))
        .collect::<Vec<_>>()
        .join(",");

    let output = Command::new("lsof")
        .args(["-nP", "-sTCP:LISTEN", "-iTCP", "-F", "pcn"])
        .output();

    // Try targeted query first for speed; if lsof returns exit code 1 (no matches), return empty.
    let raw = match Command::new("lsof")
        .args([
            "-nP",
            &format!("-iTCP:{port_spec}"),
            "-sTCP:LISTEN",
            "-F",
            "pcn",
        ])
        .output()
    {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).to_string(),
        Ok(_) => match output {
            Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).to_string(),
            _ => return Ok(Vec::new()),
        },
        Err(e) => {
            return Err(MonitorError::CommandFailed {
                cmd: "lsof".to_string(),
                message: e.to_string(),
            });
        }
    };

    let pid_ports = parse_lsof_field_output(&raw, &unique_ports);
    if pid_ports.is_empty() {
        return Ok(Vec::new());
    }

    let mut results = Vec::new();
    let mut ps_cache: BTreeMap<u32, (u64, Option<f32>, String)> = BTreeMap::new();

    for (port, pid, proc_name) in pid_ports {
        let (rss_bytes, cpu_percent, command) = if let Some(cached) = ps_cache.get(&pid) {
            cached.clone()
        } else {
            let ps_out = Command::new("ps")
                .args(["-p", &pid.to_string(), "-o", "rss=,%cpu=,command="])
                .output();
            let parsed = match ps_out {
                Ok(out) if out.status.success() => {
                    let s = String::from_utf8_lossy(&out.stdout);
                    parse_ps_line(s.trim()).unwrap_or((0, None, proc_name.clone()))
                }
                _ => (0, None, proc_name.clone()),
            };
            ps_cache.insert(pid, parsed.clone());
            parsed
        };

        results.push(ProcessPortInfo {
            pid,
            name: proc_name,
            port,
            rss_bytes,
            command,
            cpu_percent,
        });
    }

    results.sort_by_key(|p| (p.port, p.pid));
    Ok(results)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VmStatBytes {
    pub page_size_bytes: u64,
    pub active_bytes: u64,
    pub wired_bytes: u64,
    pub compressed_bytes: u64,
    pub free_bytes: u64,
    pub inactive_bytes: u64,
    pub speculative_bytes: u64,
}

/// Parses macOS `vm_stat` output into byte counts.
pub fn parse_vm_stat(output: &str) -> Result<VmStatBytes, MonitorError> {
    let mut page_size_bytes: u64 = 16384; // Apple Silicon default
    let mut pages_active = 0u64;
    let mut pages_wired = 0u64;
    let mut pages_compressed = 0u64;
    let mut pages_free = 0u64;
    let mut pages_inactive = 0u64;
    let mut pages_speculative = 0u64;

    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Mach Virtual Memory Statistics:") {
            if let Some(start) = rest.find("page size of ") {
                let after = &rest[start + "page size of ".len()..];
                if let Some(num) = after.split_whitespace().next() {
                    if let Ok(parsed) = num.parse::<u64>() {
                        page_size_bytes = parsed;
                    }
                }
            }
            continue;
        }
        if let Some((key, val)) = trimmed.split_once(':') {
            let digits = val.trim().trim_end_matches('.');
            let Ok(count) = digits.parse::<u64>() else {
                continue;
            };
            match key.trim() {
                "Pages active" => pages_active = count,
                "Pages wired down" => pages_wired = count,
                "Pages occupied by compressor" => pages_compressed = count,
                "Pages free" => pages_free = count,
                "Pages inactive" => pages_inactive = count,
                "Pages speculative" => pages_speculative = count,
                _ => {}
            }
        }
    }

    Ok(VmStatBytes {
        page_size_bytes,
        active_bytes: pages_active.saturating_mul(page_size_bytes),
        wired_bytes: pages_wired.saturating_mul(page_size_bytes),
        compressed_bytes: pages_compressed.saturating_mul(page_size_bytes),
        free_bytes: pages_free.saturating_mul(page_size_bytes),
        inactive_bytes: pages_inactive.saturating_mul(page_size_bytes),
        speculative_bytes: pages_speculative.saturating_mul(page_size_bytes),
    })
}

/// Parses `sysctl -n vm.swapusage` output like:
/// `total = 2048.00M  used = 512.25M  free = 1535.75M  (encrypted)`
pub fn parse_swap_usage(output: &str) -> (u64, u64) {
    let parse_field = |label: &str| -> u64 {
        let Some(idx) = output.find(label) else {
            return 0;
        };
        let rest = output[idx + label.len()..].trim_start();
        let token = rest.split_whitespace().next().unwrap_or("");
        parse_size_token(token)
    };
    (parse_field("total ="), parse_field("used ="))
}

fn parse_size_token(token: &str) -> u64 {
    let token = token.trim();
    if token.is_empty() {
        return 0;
    }
    let (num_part, multiplier) = if let Some(n) = token.strip_suffix('G') {
        (n, 1024.0 * 1024.0 * 1024.0)
    } else if let Some(n) = token.strip_suffix('M') {
        (n, 1024.0 * 1024.0)
    } else if let Some(n) = token.strip_suffix('K') {
        (n, 1024.0)
    } else if let Some(n) = token.strip_suffix('B') {
        (n, 1.0)
    } else {
        (token, 1.0)
    };
    num_part
        .parse::<f64>()
        .map(|v| (v.max(0.0) * multiplier) as u64)
        .unwrap_or(0)
}

/// Parses `lsof -F pcn` output into unique `(port, pid, name)` entries.
pub fn parse_lsof_field_output(
    output: &str,
    filter_ports: &BTreeSet<u16>,
) -> Vec<(u16, u32, String)> {
    let mut current_pid: Option<u32> = None;
    let mut current_name = String::new();
    let mut seen: BTreeSet<(u16, u32)> = BTreeSet::new();
    let mut entries = Vec::new();

    for line in output.lines() {
        if let Some(pid_str) = line.strip_prefix('p') {
            current_pid = pid_str.trim().parse::<u32>().ok();
            current_name.clear();
        } else if let Some(cmd) = line.strip_prefix('c') {
            current_name = cmd.trim().to_string();
        } else if let Some(name) = line.strip_prefix('n') {
            let Some(pid) = current_pid else {
                continue;
            };
            if let Some(port) = extract_port(name) {
                if (filter_ports.is_empty() || filter_ports.contains(&port))
                    && seen.insert((port, pid))
                {
                    entries.push((port, pid, current_name.clone()));
                }
            }
        }
    }

    entries
}

fn extract_port(lsof_name: &str) -> Option<u16> {
    let trimmed = lsof_name.trim();
    let port_str = trimmed.rsplit(':').next()?;
    let port_str = port_str.split_whitespace().next()?;
    port_str.parse::<u16>().ok()
}

/// Parses a single line from `ps -o rss=,%cpu=,command=`.
/// `rss` on macOS is reported in KiB.
pub fn parse_ps_line(line: &str) -> Option<(u64, Option<f32>, String)> {
    let mut parts = line.split_whitespace();
    let rss_kb = parts.next()?.parse::<u64>().ok()?;
    let cpu = parts.next().and_then(|s| s.parse::<f32>().ok());
    let command = parts.collect::<Vec<_>>().join(" ");
    Some((rss_kb.saturating_mul(1024), cpu, command))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vm_stat_sample() {
        let sample = "\
Mach Virtual Memory Statistics: (page size of 16384 bytes)
Pages free:                              100000.
Pages active:                           2000000.
Pages inactive:                          500000.
Pages speculative:                        10000.
Pages wired down:                        300000.
Pages occupied by compressor:            150000.
";
        let vm = parse_vm_stat(sample).expect("parse vm_stat");
        assert_eq!(vm.page_size_bytes, 16384);
        assert_eq!(vm.active_bytes, 2_000_000 * 16384);
        assert_eq!(vm.wired_bytes, 300_000 * 16384);
        assert_eq!(vm.compressed_bytes, 150_000 * 16384);
        assert_eq!(vm.free_bytes, 100_000 * 16384);
    }

    #[test]
    fn parses_swap_usage_sample() {
        let (total, used) =
            parse_swap_usage("total = 4096.00M  used = 1024.50M  free = 3071.50M  (encrypted)");
        assert_eq!(total, 4096 * 1024 * 1024);
        assert_eq!(used, (1024.5 * 1024.0 * 1024.0) as u64);
    }

    #[test]
    fn parses_lsof_and_ps() {
        let lsof = "p1234\ncollama\nn127.0.0.1:11434\np5678\ncPython\nn*:8188\nn*:9999\n";
        let ports: BTreeSet<u16> = [11434, 8188].into_iter().collect();
        let entries = parse_lsof_field_output(lsof, &ports);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0], (11434, 1234, "ollama".to_string()));
        assert_eq!(entries[1], (8188, 5678, "Python".to_string()));

        let (rss, cpu, cmd) = parse_ps_line("204800  12.5 /usr/local/bin/ollama serve").unwrap();
        assert_eq!(rss, 204800 * 1024);
        assert_eq!(cpu, Some(12.5));
        assert_eq!(cmd, "/usr/local/bin/ollama serve");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_live_snapshot_is_sane() {
        let snap = collect_memory_snapshot().expect("snapshot");
        assert!(snap.total_bytes > 0);
        assert_eq!(snap.platform, "macos");
        assert!((0.0..=1.0).contains(&snap.pressure_ratio));
    }
}
