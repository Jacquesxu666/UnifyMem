use crate::GatewayState;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::watch;
use unifymem_adapters::screen_capture::capture_screen_ocr;
use unifymem_memory::{is_app_excluded, scan_watched_dirs, IngestEventInput};

const WATCHED_DIR_SCAN_INTERVAL: Duration = Duration::from_secs(300);
const TTL_PRUNE_INTERVAL: Duration = Duration::from_secs(3600);

/// Executes a single privacy-guarded Apple Vision OCR capture tick.
/// Returns `true` if a new non-duplicate screen event was ingested.
pub async fn run_screen_capture_once(state: &Arc<GatewayState>) -> bool {
    let mem_cfg = {
        let cfg = state.config.read().await;
        cfg.memory.clone()
    };

    if !mem_cfg.enabled || !mem_cfg.screen_capture_enabled || state.is_screen_capture_paused() {
        return false;
    }

    let capture = match tokio::task::spawn_blocking(capture_screen_ocr).await {
        Ok(res) => res,
        Err(_) => return false,
    };

    if !capture.ok || !capture.permission_granted || capture.text.trim().is_empty() {
        return false;
    }

    if capture.idle_secs >= mem_cfg.idle_pause_secs as f64 {
        return false;
    }

    if is_app_excluded(
        &capture.app_name,
        &capture.window_title,
        &mem_cfg.excluded_apps,
    ) {
        return false;
    }

    let input = IngestEventInput {
        source: "screen".to_string(),
        app_name: capture.app_name,
        window_title: capture.window_title,
        project_hint: None,
        content: capture.text,
        created_at_ms: None,
        dedup_threshold: Some(mem_cfg.dedup_similarity_threshold),
    };

    let store = Arc::clone(&state.memory);
    let outcome = match tokio::task::spawn_blocking(move || store.ingest_event(input)).await {
        Ok(Ok(o)) => o,
        _ => return false,
    };

    if !outcome.deduplicated && !outcome.chunk_ids.is_empty() {
        let st = Arc::clone(state);
        let chunk_ids = outcome.chunk_ids;
        tokio::spawn(async move {
            st.embed_chunks_best_effort(chunk_ids).await;
        });
        return true;
    }

    false
}

/// Spawns the background Global Memory worker inside `serve_with_state()`:
/// - Periodic watched-folder incremental sync (every 5 minutes when `watched_dirs` non-empty)
/// - Periodic screen OCR capture (every `screen_capture_interval_secs`, strictly opt-in & pause-aware)
/// - Periodic raw screen/audio event TTL pruning (every hour)
pub fn spawn_memory_worker(
    state: Arc<GatewayState>,
    mut shutdown_rx: watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut last_dir_scan = Instant::now() - WATCHED_DIR_SCAN_INTERVAL;
        let mut last_prune = Instant::now();

        loop {
            let (enabled, interval_secs, watched_dirs, retention_days) = {
                let cfg = state.config.read().await;
                (
                    cfg.memory.enabled,
                    cfg.memory.screen_capture_interval_secs.max(5),
                    cfg.memory.watched_dirs.clone(),
                    cfg.memory.raw_retention_days,
                )
            };

            if enabled {
                let _ = run_screen_capture_once(&state).await;

                if !watched_dirs.is_empty() && last_dir_scan.elapsed() >= WATCHED_DIR_SCAN_INTERVAL
                {
                    let store = Arc::clone(&state.memory);
                    let dirs = watched_dirs.clone();
                    let report =
                        tokio::task::spawn_blocking(move || scan_watched_dirs(&store, &dirs)).await;
                    if let Ok(r) = report {
                        if r.files_ingested > 0 {
                            tracing::info!(
                                "memory watcher ingested {} updated file(s) across {} dir(s)",
                                r.files_ingested,
                                r.dirs_scanned
                            );
                        }
                    }
                    last_dir_scan = Instant::now();
                }

                if last_prune.elapsed() >= TTL_PRUNE_INTERVAL {
                    let store = Arc::clone(&state.memory);
                    let pruned = tokio::task::spawn_blocking(move || {
                        store.prune_expired_raw_events(retention_days)
                    })
                    .await;
                    if let Ok(Ok(count)) = pruned {
                        if count > 0 {
                            tracing::info!(
                                "memory TTL pruner removed {count} expired raw event(s) (retention={}d)",
                                retention_days
                            );
                        }
                    }
                    last_prune = Instant::now();
                }
            }

            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(interval_secs)) => {}
                res = shutdown_rx.changed() => {
                    if res.is_err() || *shutdown_rx.borrow() {
                        break;
                    }
                }
            }
        }
    })
}
