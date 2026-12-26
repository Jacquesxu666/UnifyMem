use crate::models::{EngineKind, ModelRecord, PinPolicy};
use serde::{Deserialize, Serialize};

/// A single model selected for eviction by the LRU planner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvictionCandidate {
    pub model_id: String,
    pub name: String,
    pub engine: EngineKind,
    pub reclaim_bytes: u64,
    pub pin_policy: PinPolicy,
    pub last_used_epoch_ms: u64,
    pub reason: String,
}

/// Result of running the eviction planner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvictionPlan {
    pub target_reclaim_bytes: u64,
    pub projected_reclaim_bytes: u64,
    pub satisfied: bool,
    pub candidates: Vec<EvictionCandidate>,
}

/// Plans which resident, evictable models to unload to reclaim at least
/// `target_reclaim_bytes`.
///
/// Ordering:
/// 1. Never evict `PinPolicy::Pinned` or non-resident models.
/// 2. Lowest `PinPolicy` rank first (`Idle` -> `Normal` -> `High`).
/// 3. Oldest `last_used_epoch_ms` first (LRU).
/// 4. Largest `effective_bytes()` first as tie-breaker to reclaim faster.
pub fn plan_eviction(models: &[ModelRecord], target_reclaim_bytes: u64) -> EvictionPlan {
    if target_reclaim_bytes == 0 {
        return EvictionPlan {
            target_reclaim_bytes: 0,
            projected_reclaim_bytes: 0,
            satisfied: true,
            candidates: Vec::new(),
        };
    }

    let mut eligible: Vec<&ModelRecord> = models
        .iter()
        .filter(|m| m.is_resident() && m.pin_policy.is_evictable() && m.unload_supported)
        .collect();

    eligible.sort_by(|a, b| {
        a.pin_policy
            .eviction_rank()
            .cmp(&b.pin_policy.eviction_rank())
            .then_with(|| a.last_used_epoch_ms.cmp(&b.last_used_epoch_ms))
            .then_with(|| b.effective_bytes().cmp(&a.effective_bytes()))
            .then_with(|| a.id.cmp(&b.id))
    });

    let mut candidates = Vec::new();
    let mut reclaimed: u64 = 0;

    for model in eligible {
        if reclaimed >= target_reclaim_bytes {
            break;
        }
        let bytes = model.effective_bytes();
        reclaimed = reclaimed.saturating_add(bytes);
        candidates.push(EvictionCandidate {
            model_id: model.id.clone(),
            name: model.name.clone(),
            engine: model.engine,
            reclaim_bytes: bytes,
            pin_policy: model.pin_policy,
            last_used_epoch_ms: model.last_used_epoch_ms,
            reason: format!(
                "policy={} lru_epoch_ms={} size_bytes={}",
                model.pin_policy, model.last_used_epoch_ms, bytes
            ),
        });
    }

    EvictionPlan {
        target_reclaim_bytes,
        projected_reclaim_bytes: reclaimed,
        satisfied: reclaimed >= target_reclaim_bytes,
        candidates,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::ModelState;
    use crate::GIB;
    use std::collections::BTreeMap;

    fn make_model(
        id: &str,
        engine: EngineKind,
        state: ModelState,
        size_gb: u64,
        pin_policy: PinPolicy,
        last_used: u64,
        unload_supported: bool,
    ) -> ModelRecord {
        ModelRecord {
            id: id.to_string(),
            name: id.to_string(),
            engine,
            state,
            size_bytes: size_gb * GIB,
            vram_bytes: size_gb * GIB,
            ram_bytes: 0,
            pid: None,
            port: None,
            endpoint: None,
            pin_policy,
            last_used_epoch_ms: last_used,
            context_length: None,
            quantization: None,
            family: None,
            unload_supported,
            capabilities: std::collections::BTreeSet::new(),
            est_load_bytes: None,
            max_context: None,
            metadata: BTreeMap::new(),
        }
    }

    #[test]
    fn skips_pinned_and_prefers_idle_then_lru() {
        let models = vec![
            make_model(
                "pinned",
                EngineKind::Ollama,
                ModelState::Loaded,
                20,
                PinPolicy::Pinned,
                1,
                true,
            ),
            make_model(
                "normal-old",
                EngineKind::Ollama,
                ModelState::Loaded,
                10,
                PinPolicy::Normal,
                100,
                true,
            ),
            make_model(
                "normal-new",
                EngineKind::Mlx,
                ModelState::Loaded,
                10,
                PinPolicy::Normal,
                500,
                true,
            ),
            make_model(
                "idle-recent",
                EngineKind::ComfyUi,
                ModelState::Loaded,
                8,
                PinPolicy::Idle,
                900,
                true,
            ),
            make_model(
                "offline",
                EngineKind::Ollama,
                ModelState::Available,
                50,
                PinPolicy::Idle,
                1,
                true,
            ),
        ];

        let plan = plan_eviction(&models, 16 * GIB);
        assert!(plan.satisfied);
        assert_eq!(plan.candidates.len(), 2);
        assert_eq!(plan.candidates[0].model_id, "idle-recent");
        assert_eq!(plan.candidates[1].model_id, "normal-old");
        assert_eq!(plan.projected_reclaim_bytes, 18 * GIB);
    }

    #[test]
    fn reports_unsatisfied_when_not_enough_evictable_memory() {
        let models = vec![
            make_model(
                "pinned",
                EngineKind::Ollama,
                ModelState::Loaded,
                32,
                PinPolicy::Pinned,
                10,
                true,
            ),
            make_model(
                "small",
                EngineKind::Ollama,
                ModelState::Loaded,
                4,
                PinPolicy::Normal,
                20,
                true,
            ),
            make_model(
                "no-unload",
                EngineKind::CustomWorker,
                ModelState::Loaded,
                16,
                PinPolicy::Idle,
                1,
                false,
            ),
        ];
        let plan = plan_eviction(&models, 12 * GIB);
        assert!(!plan.satisfied);
        assert_eq!(plan.candidates.len(), 1);
        assert_eq!(plan.projected_reclaim_bytes, 4 * GIB);
    }
}
