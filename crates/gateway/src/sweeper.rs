use crate::GatewayState;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;
use unifymem_core::{AutoEvictMode, PinPolicy};
use unifymem_monitor::now_epoch_ms;

/// Summary of actions taken during a single background idle-eviction sweep.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SweepReport {
    pub unloaded_models: Vec<String>,
    pub stopped_workers: Vec<String>,
}

/// Runs a single idle-eviction pass against `state`.
///
/// Only acts when `idle_sweeper_enabled && auto_evict_mode == AutoEvictMode::IdleOnly`.
/// Gracefully unloads resident non-Pinned models whose last-used age exceeds `idle_evict_seconds`,
/// and stops idle supervised workers via `state.supervisor.stop_idle(...)`.
pub async fn run_sweep_once(state: &GatewayState) -> SweepReport {
    let (enabled, mode, idle_secs, pinned_cfg) = {
        let cfg = state.config.read().await;
        (
            cfg.idle_sweeper_enabled,
            cfg.auto_evict_mode,
            cfg.idle_evict_seconds,
            cfg.pinned_models.clone(),
        )
    };

    if !enabled || mode != AutoEvictMode::IdleOnly {
        return SweepReport::default();
    }

    let now_ms = now_epoch_ms();
    let threshold_ms = idle_secs.saturating_mul(1000);

    let discovered = {
        let reg = state.registry.read().await;
        reg.discover_all_models().await
    };
    let overrides = state.pin_overrides.read().await.clone();
    let last_used_map = state.last_used_map.read().await.clone();

    let mut unloaded_models = Vec::new();
    {
        let reg = state.registry.read().await;
        for mut m in discovered {
            if !m.is_resident() || !m.unload_supported {
                continue;
            }
            let slash_id = format!("{}/{}", m.engine.as_str(), m.name);
            if let Some(p) = overrides.get(&slash_id).or_else(|| overrides.get(&m.id)) {
                m.pin_policy = *p;
            } else if pinned_cfg
                .iter()
                .any(|id| id == &m.id || id == &slash_id || id == &m.name)
            {
                m.pin_policy = PinPolicy::Pinned;
            }

            // Never evict Pinned models.
            if m.pin_policy == PinPolicy::Pinned {
                continue;
            }

            let tracked_ts = last_used_map
                .get(&slash_id)
                .or_else(|| last_used_map.get(&m.id))
                .or_else(|| last_used_map.get(&m.name))
                .copied()
                .unwrap_or(0);
            let effective_last_used = tracked_ts.max(m.last_used_epoch_ms);

            // If we have a valid last-used timestamp (or model is explicitly marked Idle), check staleness.
            let is_stale = if effective_last_used > 0 {
                now_ms.saturating_sub(effective_last_used) >= threshold_ms
            } else {
                m.pin_policy == PinPolicy::Idle
            };

            if !is_stale {
                continue;
            }

            tracing::info!(
                "idle sweeper unloading stale model {} (policy={}, idle_threshold={}s)",
                slash_id,
                m.pin_policy,
                idle_secs
            );
            let res = if let Some(port) = m.port {
                reg.unload_by_port(port, &m.name).await
            } else {
                reg.unload_model(m.engine, &m.name).await
            };
            if let Ok(ok) = res {
                if ok.success {
                    unloaded_models.push(slash_id);
                }
            }
        }
    }

    let stopped_workers = state.supervisor.stop_idle(idle_secs);
    if !unloaded_models.is_empty() || !stopped_workers.is_empty() {
        state.cluster.invalidate_cache().await;
    }

    SweepReport {
        unloaded_models,
        stopped_workers,
    }
}

/// Spawns the background idle-eviction loop, waking every `idle_sweeper_interval_secs`
/// and exiting promptly when `shutdown_rx` signals `true`.
pub fn spawn_idle_sweeper(
    state: Arc<GatewayState>,
    mut shutdown_rx: watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            let interval_secs = {
                let cfg = state.config.read().await;
                cfg.idle_sweeper_interval_secs.max(1)
            };

            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(interval_secs)) => {
                    let report = run_sweep_once(&state).await;
                    if !report.unloaded_models.is_empty() || !report.stopped_workers.is_empty() {
                        tracing::info!(
                            "idle sweeper reclaimed {} model(s) and stopped {} worker(s)",
                            report.unloaded_models.len(),
                            report.stopped_workers.len()
                        );
                    }
                }
                res = shutdown_rx.changed() => {
                    if res.is_err() || *shutdown_rx.borrow() {
                        break;
                    }
                }
            }
        }
    })
}
