use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::sync::RwLock;
use unifymem_core::{Capability, EngineKind};
use unifymem_monitor::now_epoch_ms;
use uuid::Uuid;

pub const DEFAULT_METRICS_CAPACITY: usize = 500;

/// Single gateway invocation log entry.
/// Intentionally omits prompt and response content for privacy by default.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestLogEntry {
    pub id: String,
    pub timestamp_epoch_ms: u64,
    pub client_ip: String,
    pub path: String,
    pub alias: Option<String>,
    pub requested_model: String,
    pub resolved_model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    pub engine: Option<EngineKind>,
    pub capability: Capability,
    pub status: u16,
    pub cold_start_ms: u64,
    pub ttft_ms: Option<u64>,
    pub duration_ms: u64,
    pub tok_per_sec: Option<f64>,
    pub output_tokens: Option<u64>,
    pub bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl RequestLogEntry {
    pub fn new(
        client_ip: impl Into<String>,
        path: impl Into<String>,
        requested_model: impl Into<String>,
        capability: Capability,
    ) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            timestamp_epoch_ms: now_epoch_ms(),
            client_ip: client_ip.into(),
            path: path.into(),
            alias: None,
            requested_model: requested_model.into(),
            resolved_model: String::new(),
            node: Some("local".to_string()),
            engine: None,
            capability,
            status: 0,
            cold_start_ms: 0,
            ttft_ms: None,
            duration_ms: 0,
            tok_per_sec: None,
            output_tokens: None,
            bytes: 0,
            error: None,
        }
    }
}

/// Aggregated gateway metrics computed over recorded requests.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetricsSummary {
    pub total_requests: u64,
    pub stored_entries: usize,
    pub capacity: usize,
    pub error_count: u64,
    pub avg_cold_start_ms: f64,
    pub avg_ttft_ms: Option<f64>,
    pub avg_tok_per_sec: Option<f64>,
    pub total_bytes: u64,
    pub by_capability: BTreeMap<String, u64>,
    pub by_engine: BTreeMap<String, u64>,
}

struct MetricsInner {
    capacity: usize,
    total_requests: u64,
    error_count: u64,
    total_bytes: u64,
    entries: VecDeque<RequestLogEntry>,
}

/// Thread-safe in-memory 500-entry ring buffer for gateway request logs & latency metrics.
pub struct MetricsStore {
    inner: RwLock<MetricsInner>,
}

impl Default for MetricsStore {
    fn default() -> Self {
        Self::new(DEFAULT_METRICS_CAPACITY)
    }
}

impl MetricsStore {
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            inner: RwLock::new(MetricsInner {
                capacity: cap,
                total_requests: 0,
                error_count: 0,
                total_bytes: 0,
                entries: VecDeque::with_capacity(cap),
            }),
        }
    }

    pub fn record(&self, entry: RequestLogEntry) {
        let Ok(mut guard) = self.inner.write() else {
            return;
        };
        guard.total_requests = guard.total_requests.saturating_add(1);
        if entry.status >= 400 || entry.error.is_some() {
            guard.error_count = guard.error_count.saturating_add(1);
        }
        guard.total_bytes = guard.total_bytes.saturating_add(entry.bytes);
        if guard.entries.len() >= guard.capacity {
            guard.entries.pop_front();
        }
        guard.entries.push_back(entry);
    }

    /// Returns stored entries newest-first, optionally capped to `limit`.
    pub fn recent(&self, limit: Option<usize>) -> Vec<RequestLogEntry> {
        let Ok(guard) = self.inner.read() else {
            return Vec::new();
        };
        let iter = guard.entries.iter().rev().cloned();
        match limit {
            Some(n) => iter.take(n).collect(),
            None => iter.collect(),
        }
    }

    pub fn summary(&self) -> MetricsSummary {
        let Ok(guard) = self.inner.read() else {
            return MetricsSummary {
                total_requests: 0,
                stored_entries: 0,
                capacity: DEFAULT_METRICS_CAPACITY,
                error_count: 0,
                avg_cold_start_ms: 0.0,
                avg_ttft_ms: None,
                avg_tok_per_sec: None,
                total_bytes: 0,
                by_capability: BTreeMap::new(),
                by_engine: BTreeMap::new(),
            };
        };

        let stored_entries = guard.entries.len();
        let mut cold_sum = 0u64;
        let mut ttft_sum = 0u64;
        let mut ttft_count = 0u64;
        let mut tps_sum = 0.0f64;
        let mut tps_count = 0u64;
        let mut by_capability: BTreeMap<String, u64> = BTreeMap::new();
        let mut by_engine: BTreeMap<String, u64> = BTreeMap::new();

        for entry in &guard.entries {
            cold_sum = cold_sum.saturating_add(entry.cold_start_ms);
            if let Some(ttft) = entry.ttft_ms {
                ttft_sum = ttft_sum.saturating_add(ttft);
                ttft_count += 1;
            }
            if let Some(tps) = entry.tok_per_sec {
                if tps.is_finite() && tps > 0.0 {
                    tps_sum += tps;
                    tps_count += 1;
                }
            }
            *by_capability
                .entry(entry.capability.as_str().to_string())
                .or_insert(0) += 1;
            if let Some(eng) = entry.engine {
                *by_engine.entry(eng.as_str().to_string()).or_insert(0) += 1;
            }
        }

        MetricsSummary {
            total_requests: guard.total_requests,
            stored_entries,
            capacity: guard.capacity,
            error_count: guard.error_count,
            avg_cold_start_ms: if stored_entries > 0 {
                cold_sum as f64 / stored_entries as f64
            } else {
                0.0
            },
            avg_ttft_ms: if ttft_count > 0 {
                Some(ttft_sum as f64 / ttft_count as f64)
            } else {
                None
            },
            avg_tok_per_sec: if tps_count > 0 {
                Some(tps_sum / tps_count as f64)
            } else {
                None
            },
            total_bytes: guard.total_bytes,
            by_capability,
            by_engine,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_buffer_evicts_oldest_at_capacity() {
        let store = MetricsStore::new(3);
        for i in 0..5u16 {
            let mut e = RequestLogEntry::new(
                "127.0.0.1",
                "/v1/chat/completions",
                format!("m{i}"),
                Capability::Chat,
            );
            e.status = 200;
            e.bytes = 100;
            e.ttft_ms = Some(50 + i as u64 * 10);
            e.tok_per_sec = Some(40.0 + i as f64);
            e.engine = Some(EngineKind::Ollama);
            store.record(e);
        }
        let recent = store.recent(None);
        assert_eq!(recent.len(), 3);
        assert_eq!(recent[0].requested_model, "m4");
        assert_eq!(recent[2].requested_model, "m2");

        let summary = store.summary();
        assert_eq!(summary.total_requests, 5);
        assert_eq!(summary.stored_entries, 3);
        assert_eq!(summary.total_bytes, 500);
        assert_eq!(summary.by_capability.get("chat"), Some(&3));
        assert_eq!(summary.by_engine.get("ollama"), Some(&3));
    }
}
