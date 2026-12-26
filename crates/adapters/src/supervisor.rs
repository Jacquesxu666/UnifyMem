use crate::AdapterError;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use unifymem_core::{EngineKind, ManagedWorkerConfig};
use unifymem_monitor::now_epoch_ms;

const MAX_LOG_LINES: usize = 100;

/// Live status for a managed subprocess worker (`llama-server`, `mlx_lm.server`, `whisper-server`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManagedWorkerStatus {
    pub id: String,
    pub name: String,
    pub engine: EngineKind,
    pub port: u16,
    pub running: bool,
    pub pid: Option<u32>,
    pub uptime_secs: u64,
    pub last_used_epoch_ms: u64,
    pub command: String,
    #[serde(default)]
    pub recent_logs: Vec<String>,
}

struct RunningWorker {
    child: Child,
    started_at: Instant,
    last_used_epoch_ms: u64,
    logs: Arc<Mutex<VecDeque<String>>>,
    command_display: String,
    name: String,
    engine: EngineKind,
    port: u16,
}

impl RunningWorker {
    fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    fn recent_logs(&self) -> Vec<String> {
        self.logs
            .lock()
            .map(|q| q.iter().cloned().collect())
            .unwrap_or_default()
    }
}

/// Supervises local managed worker subprocesses with graceful `SIGTERM` shutdown,
/// log ring buffering, and idle reaping.
#[derive(Default)]
pub struct ProcessSupervisor {
    workers: Mutex<HashMap<String, RunningWorker>>,
}

impl ProcessSupervisor {
    pub fn new() -> Self {
        Self {
            workers: Mutex::new(HashMap::new()),
        }
    }

    /// Starts a worker subprocess described by `cfg` (idempotent if already running).
    pub fn start(&self, cfg: &ManagedWorkerConfig) -> Result<ManagedWorkerStatus, AdapterError> {
        let mut guard = self.workers.lock().map_err(|_| AdapterError::Http {
            engine: cfg.engine,
            message: "supervisor mutex poisoned".to_string(),
        })?;

        if let Some(existing) = guard.get_mut(&cfg.id) {
            if existing.is_alive() {
                existing.last_used_epoch_ms = now_epoch_ms();
                return Ok(ManagedWorkerStatus {
                    id: cfg.id.clone(),
                    name: existing.name.clone(),
                    engine: existing.engine,
                    port: existing.port,
                    running: true,
                    pid: Some(existing.child.id()),
                    uptime_secs: existing.started_at.elapsed().as_secs(),
                    last_used_epoch_ms: existing.last_used_epoch_ms,
                    command: existing.command_display.clone(),
                    recent_logs: existing.recent_logs(),
                });
            }
            guard.remove(&cfg.id);
        }

        let command_display = if cfg.args.is_empty() {
            cfg.command.clone()
        } else {
            format!("{} {}", cfg.command, cfg.args.join(" "))
        };

        let mut cmd = Command::new(&cfg.command);
        cmd.args(&cfg.args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd.spawn().map_err(|e| AdapterError::Http {
            engine: cfg.engine,
            message: format!("failed to spawn `{}`: {e}", cfg.command),
        })?;

        let logs: Arc<Mutex<VecDeque<String>>> = Arc::new(Mutex::new(VecDeque::new()));
        if let Some(stdout) = child.stdout.take() {
            spawn_log_reader(stdout, Arc::clone(&logs), "stdout");
        }
        if let Some(stderr) = child.stderr.take() {
            spawn_log_reader(stderr, Arc::clone(&logs), "stderr");
        }

        let pid = child.id();
        let now = now_epoch_ms();
        let status = ManagedWorkerStatus {
            id: cfg.id.clone(),
            name: cfg.name.clone(),
            engine: cfg.engine,
            port: cfg.port,
            running: true,
            pid: Some(pid),
            uptime_secs: 0,
            last_used_epoch_ms: now,
            command: command_display.clone(),
            recent_logs: Vec::new(),
        };

        guard.insert(
            cfg.id.clone(),
            RunningWorker {
                child,
                started_at: Instant::now(),
                last_used_epoch_ms: now,
                logs,
                command_display,
                name: cfg.name.clone(),
                engine: cfg.engine,
                port: cfg.port,
            },
        );

        Ok(status)
    }

    /// Gracefully stops a worker (`SIGTERM`, wait up to 3s, then `SIGKILL`).
    /// Returns `Ok(true)` if a running worker was stopped, `Ok(false)` if not running.
    pub fn stop(&self, id: &str) -> Result<bool, AdapterError> {
        let mut worker = {
            let mut guard = self.workers.lock().map_err(|_| AdapterError::Http {
                engine: EngineKind::CustomWorker,
                message: "supervisor mutex poisoned".to_string(),
            })?;
            match guard.remove(id) {
                Some(w) => w,
                None => return Ok(false),
            }
        };

        if !worker.is_alive() {
            return Ok(false);
        }

        let pid = worker.child.id();
        send_sigterm(pid);

        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            match worker.child.try_wait() {
                Ok(Some(_)) => return Ok(true),
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(_) => break,
            }
        }

        let _ = worker.child.kill();
        let _ = worker.child.wait();
        Ok(true)
    }

    /// Lists statuses for all configured managed workers (merging live running state).
    pub fn list(&self, configs: &[ManagedWorkerConfig]) -> Vec<ManagedWorkerStatus> {
        let Ok(mut guard) = self.workers.lock() else {
            return Vec::new();
        };

        let mut seen = Vec::new();
        let mut out = Vec::new();

        for cfg in configs {
            seen.push(cfg.id.clone());
            let cmd_display = if cfg.args.is_empty() {
                cfg.command.clone()
            } else {
                format!("{} {}", cfg.command, cfg.args.join(" "))
            };
            if let Some(w) = guard.get_mut(&cfg.id) {
                let alive = w.is_alive();
                out.push(ManagedWorkerStatus {
                    id: cfg.id.clone(),
                    name: cfg.name.clone(),
                    engine: cfg.engine,
                    port: cfg.port,
                    running: alive,
                    pid: if alive { Some(w.child.id()) } else { None },
                    uptime_secs: if alive {
                        w.started_at.elapsed().as_secs()
                    } else {
                        0
                    },
                    last_used_epoch_ms: w.last_used_epoch_ms,
                    command: w.command_display.clone(),
                    recent_logs: w.recent_logs(),
                });
            } else {
                out.push(ManagedWorkerStatus {
                    id: cfg.id.clone(),
                    name: cfg.name.clone(),
                    engine: cfg.engine,
                    port: cfg.port,
                    running: false,
                    pid: None,
                    uptime_secs: 0,
                    last_used_epoch_ms: 0,
                    command: cmd_display,
                    recent_logs: Vec::new(),
                });
            }
        }

        // Also expose any ad-hoc started worker not listed in configs.
        let extra_ids: Vec<String> = guard
            .keys()
            .filter(|id| !seen.contains(*id))
            .cloned()
            .collect();
        for id in extra_ids {
            if let Some(w) = guard.get_mut(&id) {
                let alive = w.is_alive();
                out.push(ManagedWorkerStatus {
                    id,
                    name: w.name.clone(),
                    engine: w.engine,
                    port: w.port,
                    running: alive,
                    pid: if alive { Some(w.child.id()) } else { None },
                    uptime_secs: if alive {
                        w.started_at.elapsed().as_secs()
                    } else {
                        0
                    },
                    last_used_epoch_ms: w.last_used_epoch_ms,
                    command: w.command_display.clone(),
                    recent_logs: w.recent_logs(),
                });
            }
        }

        out
    }

    /// Updates `last_used_epoch_ms` for a running worker.
    pub fn touch(&self, id: &str) {
        if let Ok(mut guard) = self.workers.lock() {
            if let Some(w) = guard.get_mut(id) {
                w.last_used_epoch_ms = now_epoch_ms();
            }
        }
    }

    /// Stops any running worker idle for at least `max_idle_secs` seconds.
    /// Returns the IDs of workers that were stopped.
    pub fn stop_idle(&self, max_idle_secs: u64) -> Vec<String> {
        let now = now_epoch_ms();
        let threshold_ms = max_idle_secs.saturating_mul(1000);
        let to_stop: Vec<String> = self
            .workers
            .lock()
            .map(|mut guard| {
                let mut ids = Vec::new();
                for (id, w) in guard.iter_mut() {
                    if w.is_alive() && now.saturating_sub(w.last_used_epoch_ms) >= threshold_ms {
                        ids.push(id.clone());
                    }
                }
                ids
            })
            .unwrap_or_default();

        let mut stopped = Vec::new();
        for id in to_stop {
            if matches!(self.stop(&id), Ok(true)) {
                stopped.push(id);
            }
        }
        stopped
    }
}

impl Drop for ProcessSupervisor {
    fn drop(&mut self) {
        let ids: Vec<String> = self
            .workers
            .lock()
            .map(|g| g.keys().cloned().collect())
            .unwrap_or_default();
        for id in ids {
            let _ = self.stop(&id);
        }
    }
}

fn spawn_log_reader<R: std::io::Read + Send + 'static>(
    reader: R,
    logs: Arc<Mutex<VecDeque<String>>>,
    stream_name: &'static str,
) {
    std::thread::spawn(move || {
        let buf = BufReader::new(reader);
        for line in buf.lines().map_while(Result::ok) {
            if let Ok(mut q) = logs.lock() {
                if q.len() >= MAX_LOG_LINES {
                    q.pop_front();
                }
                q.push_back(format!("[{stream_name}] {line}"));
            }
        }
    });
}

fn send_sigterm(pid: u32) {
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .status();
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supervisor_starts_lists_touches_and_stops_dummy_worker() {
        let sup = ProcessSupervisor::new();
        let cfg = ManagedWorkerConfig {
            id: "dummy-sleep".to_string(),
            name: "Dummy Sleep Worker".to_string(),
            engine: EngineKind::CustomWorker,
            command: "sh".to_string(),
            args: vec![
                "-c".to_string(),
                "echo worker-ready && sleep 30".to_string(),
            ],
            port: 19999,
            model_path: None,
            auto_start: false,
            idle_timeout_secs: 60,
            enabled: true,
        };

        let started = sup.start(&cfg).expect("start dummy");
        assert!(started.running);
        assert!(started.pid.is_some());

        // Give echo a moment to flush into the log ring buffer.
        std::thread::sleep(Duration::from_millis(120));
        sup.touch("dummy-sleep");

        let list = sup.list(std::slice::from_ref(&cfg));
        assert_eq!(list.len(), 1);
        assert!(list[0].running);
        assert!(list[0]
            .recent_logs
            .iter()
            .any(|l| l.contains("worker-ready")));

        let stopped = sup.stop("dummy-sleep").expect("stop dummy");
        assert!(stopped);

        let after = sup.list(std::slice::from_ref(&cfg));
        assert!(!after[0].running);
        assert!(after[0].pid.is_none());

        // Stopping again is a safe no-op.
        assert!(!sup.stop("dummy-sleep").expect("stop again"));
    }
}
