use crate::GatewayState;
use axum::{
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use futures_util::future::{BoxFuture, FutureExt, Shared};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};
use thiserror::Error;
use tokio::sync::{mpsc, Mutex as AsyncMutex, OwnedSemaphorePermit, Semaphore};
use unifymem_adapters::{resolve_model_engine, AdapterError};
use unifymem_core::{
    find_alias, plan_eviction, AutoEvictMode, Capability, EngineKind, EvictionPlan, ModelRecord,
    PinPolicy,
};
use unifymem_monitor::{collect_memory_snapshot, MemorySnapshot};

pub const DEFAULT_CIRCUIT_FAILURE_THRESHOLD: u32 = 3;
pub const DEFAULT_CIRCUIT_COOLDOWN_SECS: u64 = 30;
pub const DEFAULT_LOAD_TIMEOUT_SECS: u64 = 180;
pub const DEFAULT_KEEPALIVE_INTERVAL_SECS: u64 = 2;
pub const DEFAULT_MODEL_CONCURRENCY: usize = 4;

/// Function returning the current memory snapshot (overridable in unit tests).
pub type MemorySnapshotProvider = Arc<dyn Fn() -> Option<MemorySnapshot> + Send + Sync>;

/// Resolved upstream target for a single inference invocation.
#[derive(Debug, Clone)]
pub struct Target {
    pub requested: String,
    pub alias_used: Option<String>,
    pub canonical_id: String,
    pub engine: EngineKind,
    pub upstream_model: String,
    pub port: Option<u16>,
    pub endpoint: String,
    pub capability: Capability,
    pub est_load_bytes: u64,
    pub currently_resident: bool,
    /// True when the model record was returned by adapter discovery (so load/ready APIs apply).
    pub known_in_discovery: bool,
    pub auth_header: Option<String>,
    pub fallback_on_error: bool,
}

/// Ordered candidate resolution plan (supports fallback on 5xx / transport errors).
#[derive(Debug, Clone)]
pub struct ResolutionPlan {
    pub requested: String,
    pub alias_used: Option<String>,
    pub capability: Capability,
    pub fallback_on_error: bool,
    pub candidates: Vec<Target>,
}

/// Outcome of memory admission before cold-starting a model.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum AdmitDecision {
    AlreadyResident,
    Admitted {
        evicted: Vec<String>,
        reclaimed_bytes: u64,
    },
}

/// Errors produced by routing, admission, circuit breaking, or cold-start loading.
#[derive(Debug, Error)]
pub enum RouteError {
    #[error("no candidate model found for `{requested}` supporting capability `{capability}`")]
    NotFound {
        requested: String,
        capability: Capability,
    },
    #[error(
        "insufficient unified memory to load `{model}` (need {need_bytes} bytes, available {available_bytes} bytes)"
    )]
    InsufficientMemory {
        model: String,
        need_bytes: u64,
        available_bytes: u64,
        suggestion: EvictionPlan,
    },
    #[error("model `{model}` load timed out after {timeout_secs}s")]
    LoadTimeout { model: String, timeout_secs: u64 },
    #[error("failed to load model `{model}` on `{engine}`: {message}")]
    LoadFailed {
        model: String,
        engine: EngineKind,
        message: String,
    },
    #[error("no upstream endpoint configured for engine `{engine}`")]
    NoEndpoint { engine: EngineKind },
    #[error("upstream `{endpoint}` circuit breaker open ({remaining_secs}s remaining)")]
    CircuitOpen {
        endpoint: String,
        remaining_secs: u64,
    },
}

impl RouteError {
    pub fn status_code(&self) -> StatusCode {
        match self {
            RouteError::NotFound { .. } => StatusCode::NOT_FOUND,
            RouteError::InsufficientMemory { .. } => StatusCode::INSUFFICIENT_STORAGE,
            RouteError::LoadTimeout { .. } => StatusCode::SERVICE_UNAVAILABLE,
            RouteError::LoadFailed { .. } => StatusCode::BAD_GATEWAY,
            RouteError::NoEndpoint { .. } => StatusCode::NOT_IMPLEMENTED,
            RouteError::CircuitOpen { .. } => StatusCode::SERVICE_UNAVAILABLE,
        }
    }

    pub fn into_http_response(self) -> Response {
        let status = self.status_code();
        match self {
            RouteError::InsufficientMemory {
                model,
                need_bytes,
                available_bytes,
                suggestion,
            } => (
                status,
                Json(serde_json::json!({
                    "error": {
                        "type": "insufficient_memory",
                        "message": format!(
                            "insufficient unified memory to load `{model}` (need {need_bytes} bytes, available {available_bytes} bytes)"
                        ),
                        "model": model,
                        "need_bytes": need_bytes,
                        "available_bytes": available_bytes,
                        "eviction_suggestion": suggestion,
                    }
                })),
            )
                .into_response(),
            RouteError::LoadTimeout {
                model,
                timeout_secs,
            } => {
                let mut resp = (
                    status,
                    Json(serde_json::json!({
                        "error": {
                            "type": "load_timeout",
                            "message": format!("model `{model}` load timed out after {timeout_secs}s"),
                        }
                    })),
                )
                    .into_response();
                resp.headers_mut()
                    .insert(header::RETRY_AFTER, "5".parse().unwrap());
                resp
            }
            RouteError::CircuitOpen {
                endpoint,
                remaining_secs,
            } => {
                let retry = remaining_secs.max(1).to_string();
                let mut resp = (
                    status,
                    Json(serde_json::json!({
                        "error": {
                            "type": "circuit_open",
                            "message": format!("upstream `{endpoint}` temporarily unavailable ({remaining_secs}s cooldown)"),
                            "retry_after_secs": remaining_secs,
                        }
                    })),
                )
                    .into_response();
                if let Ok(val) = retry.parse() {
                    resp.headers_mut().insert(header::RETRY_AFTER, val);
                }
                resp
            }
            other => (
                status,
                Json(serde_json::json!({
                    "error": {
                        "message": other.to_string(),
                    }
                })),
            )
                .into_response(),
        }
    }
}

#[derive(Debug, Default)]
struct BreakerEntry {
    consecutive_failures: u32,
    open_until: Option<Instant>,
}

/// Per-upstream circuit breaker: opens after `failure_threshold` consecutive failures
/// for `cooldown` duration.
pub struct CircuitBreaker {
    failure_threshold: u32,
    cooldown: Duration,
    entries: StdMutex<HashMap<String, BreakerEntry>>,
}

impl Default for CircuitBreaker {
    fn default() -> Self {
        Self::new(
            DEFAULT_CIRCUIT_FAILURE_THRESHOLD,
            Duration::from_secs(DEFAULT_CIRCUIT_COOLDOWN_SECS),
        )
    }
}

impl CircuitBreaker {
    pub fn new(failure_threshold: u32, cooldown: Duration) -> Self {
        Self {
            failure_threshold: failure_threshold.max(1),
            cooldown,
            entries: StdMutex::new(HashMap::new()),
        }
    }

    /// Returns remaining cooldown if circuit is currently open for `key`.
    pub fn open_remaining(&self, key: &str) -> Option<Duration> {
        let mut map = self.entries.lock().ok()?;
        let entry = map.get_mut(key)?;
        if let Some(until) = entry.open_until {
            let now = Instant::now();
            if now < until {
                return Some(until.saturating_duration_since(now));
            }
            // Cooldown elapsed: half-open probe allowed.
            entry.open_until = None;
            entry.consecutive_failures = 0;
        }
        None
    }

    pub fn record_success(&self, key: &str) {
        if let Ok(mut map) = self.entries.lock() {
            map.remove(key);
        }
    }

    /// Records a failure; returns `true` if the circuit just tripped open.
    pub fn record_failure(&self, key: &str) -> bool {
        let Ok(mut map) = self.entries.lock() else {
            return false;
        };
        let entry = map.entry(key.to_string()).or_default();
        entry.consecutive_failures = entry.consecutive_failures.saturating_add(1);
        if entry.consecutive_failures >= self.failure_threshold {
            entry.open_until = Some(Instant::now() + self.cooldown);
            return true;
        }
        false
    }

    pub fn failure_count(&self, key: &str) -> u32 {
        self.entries
            .lock()
            .ok()
            .and_then(|m| m.get(key).map(|e| e.consecutive_failures))
            .unwrap_or(0)
    }
}

type InflightLoadFuture = Shared<BoxFuture<'static, Result<(), String>>>;

/// Coordinates alias/capability resolution, memory admission, single-flight cold-start loading,
/// per-model concurrency limiting, and upstream circuit breaking.
pub struct Orchestrator {
    inflight_loads: Arc<AsyncMutex<HashMap<String, InflightLoadFuture>>>,
    model_semaphores: StdMutex<HashMap<String, Arc<Semaphore>>>,
    pub circuit_breaker: CircuitBreaker,
    memory_provider: MemorySnapshotProvider,
    pub load_timeout: Duration,
    pub keepalive_interval: Duration,
    pub ready_poll_interval: Duration,
    pub max_concurrency_per_model: usize,
}

impl Default for Orchestrator {
    fn default() -> Self {
        Self::new()
    }
}

impl Orchestrator {
    pub fn new() -> Self {
        Self {
            inflight_loads: Arc::new(AsyncMutex::new(HashMap::new())),
            model_semaphores: StdMutex::new(HashMap::new()),
            circuit_breaker: CircuitBreaker::default(),
            memory_provider: Arc::new(|| collect_memory_snapshot().ok()),
            load_timeout: Duration::from_secs(DEFAULT_LOAD_TIMEOUT_SECS),
            keepalive_interval: Duration::from_secs(DEFAULT_KEEPALIVE_INTERVAL_SECS),
            ready_poll_interval: Duration::from_millis(250),
            max_concurrency_per_model: DEFAULT_MODEL_CONCURRENCY,
        }
    }

    pub fn with_memory_provider(mut self, provider: MemorySnapshotProvider) -> Self {
        self.memory_provider = provider;
        self
    }

    pub fn with_timings(
        mut self,
        load_timeout: Duration,
        keepalive_interval: Duration,
        ready_poll_interval: Duration,
    ) -> Self {
        self.load_timeout = load_timeout;
        self.keepalive_interval = keepalive_interval;
        self.ready_poll_interval = ready_poll_interval;
        self
    }

    pub fn with_circuit_breaker(mut self, breaker: CircuitBreaker) -> Self {
        self.circuit_breaker = breaker;
        self
    }

    /// Returns the current host memory snapshot (uses injected provider in tests).
    pub fn memory_snapshot(&self) -> Option<MemorySnapshot> {
        (self.memory_provider)()
    }

    /// Acquires a per-model concurrency permit.
    pub async fn acquire_model_permit(&self, canonical_id: &str) -> OwnedSemaphorePermit {
        let sem = {
            let mut map = self
                .model_semaphores
                .lock()
                .expect("model_semaphores lock poisoned");
            map.entry(canonical_id.to_string())
                .or_insert_with(|| Arc::new(Semaphore::new(self.max_concurrency_per_model.max(1))))
                .clone()
        };
        sem.acquire_owned()
            .await
            .expect("model semaphore never closed")
    }

    /// Resolves `requested` (alias or model ID) for `need` capability into the first viable `Target`.
    pub async fn resolve(
        &self,
        state: &GatewayState,
        requested: &str,
        need: Capability,
    ) -> Result<Target, RouteError> {
        let plan = self.resolve_candidates(state, requested, need).await?;
        plan.candidates
            .into_iter()
            .next()
            .ok_or_else(|| RouteError::NotFound {
                requested: requested.to_string(),
                capability: need,
            })
    }

    /// Resolves `requested` into an ordered list of candidate `Target`s, enforcing capability
    /// compatibility and skipping circuit-broken endpoints.
    pub async fn resolve_candidates(
        &self,
        state: &GatewayState,
        requested: &str,
        need: Capability,
    ) -> Result<ResolutionPlan, RouteError> {
        let aliases = {
            let cfg = state.config.read().await;
            cfg.aliases.clone()
        };
        let discovered = {
            let reg = state.registry.read().await;
            reg.discover_all_models().await
        };

        let alias_opt = find_alias(&aliases, requested).cloned();
        let mut raw_candidates: Vec<Target> = Vec::new();
        let mut last_circuit_open: Option<(String, u64)> = None;

        if let Some(ref alias) = alias_opt {
            // 1. Explicit alias candidates in configured priority order.
            for cand_id in &alias.candidates {
                if let Some(target) = self
                    .build_target_for_id(
                        state,
                        requested,
                        Some(alias.alias.clone()),
                        cand_id,
                        need,
                        alias.fallback_on_error,
                        &discovered,
                        true,
                    )
                    .await
                {
                    if let Some(rem) = self.circuit_breaker.open_remaining(&target.endpoint) {
                        last_circuit_open = Some((target.endpoint.clone(), rem.as_secs().max(1)));
                        continue;
                    }
                    raw_candidates.push(target);
                }
            }

            // 2. Auto-discovered fallback candidates when alias has no explicit candidates
            //    or none matched online models.
            if raw_candidates.is_empty() && alias.candidates.is_empty() {
                let mut auto: Vec<&ModelRecord> = discovered
                    .iter()
                    .filter(|m| satisfies_capability(&m.capabilities, need))
                    .collect();

                // Prioritize resident models, then heuristic name affinity for alias, then smaller load size.
                let alias_lower = alias.alias.to_ascii_lowercase();
                auto.sort_by(|a, b| {
                    let a_affinity = alias_name_affinity(&alias_lower, &a.name);
                    let b_affinity = alias_name_affinity(&alias_lower, &b.name);
                    b_affinity
                        .cmp(&a_affinity)
                        .then_with(|| b.is_resident().cmp(&a.is_resident()))
                        .then_with(|| a.estimated_load_bytes().cmp(&b.estimated_load_bytes()))
                        .then_with(|| a.name.cmp(&b.name))
                });

                for record in auto {
                    if let Some(target) = self
                        .build_target_from_record(
                            state,
                            requested,
                            Some(alias.alias.clone()),
                            record,
                            need,
                            alias.fallback_on_error,
                        )
                        .await
                    {
                        if let Some(rem) = self.circuit_breaker.open_remaining(&target.endpoint) {
                            last_circuit_open =
                                Some((target.endpoint.clone(), rem.as_secs().max(1)));
                            continue;
                        }
                        if !raw_candidates
                            .iter()
                            .any(|t| t.canonical_id == target.canonical_id && t.port == target.port)
                        {
                            raw_candidates.push(target);
                        }
                    }
                }
            }

            if raw_candidates.is_empty() {
                if let Some((endpoint, remaining_secs)) = last_circuit_open {
                    return Err(RouteError::CircuitOpen {
                        endpoint,
                        remaining_secs,
                    });
                }
                return Err(RouteError::NotFound {
                    requested: requested.to_string(),
                    capability: need,
                });
            }

            return Ok(ResolutionPlan {
                requested: requested.to_string(),
                alias_used: Some(alias.alias.clone()),
                capability: need,
                fallback_on_error: alias.fallback_on_error,
                candidates: raw_candidates,
            });
        }

        // Direct model ID resolution (non-alias)
        let target = self
            .build_target_for_id(
                state,
                requested,
                None,
                requested,
                need,
                false,
                &discovered,
                false,
            )
            .await;

        match target {
            Some(t) => {
                if let Some(rem) = self.circuit_breaker.open_remaining(&t.endpoint) {
                    return Err(RouteError::CircuitOpen {
                        endpoint: t.endpoint,
                        remaining_secs: rem.as_secs().max(1),
                    });
                }
                Ok(ResolutionPlan {
                    requested: requested.to_string(),
                    alias_used: None,
                    capability: need,
                    fallback_on_error: false,
                    candidates: vec![t],
                })
            }
            None => Err(RouteError::NotFound {
                requested: requested.to_string(),
                capability: need,
            }),
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn build_target_for_id(
        &self,
        state: &GatewayState,
        requested: &str,
        alias_used: Option<String>,
        candidate_id: &str,
        need: Capability,
        fallback_on_error: bool,
        discovered: &[ModelRecord],
        strict_capability: bool,
    ) -> Option<Target> {
        let (engine, upstream_model, port_opt) = resolve_model_engine(candidate_id, discovered)?;

        let matched_record = discovered.iter().find(|m| {
            m.engine == engine
                && (port_opt.is_none() || m.port == port_opt)
                && (m.name == upstream_model
                    || m.id == candidate_id
                    || m.id == format!("{}:{}", engine.as_str(), upstream_model))
        });

        if let Some(rec) = matched_record {
            if !rec.capabilities.is_empty() && !satisfies_capability(&rec.capabilities, need) {
                if strict_capability || is_specialized_capability(need) {
                    return None;
                }
            }
            return self
                .build_target_from_record(
                    state,
                    requested,
                    alias_used,
                    rec,
                    need,
                    fallback_on_error,
                )
                .await;
        }

        // Not in discovery (e.g. direct `engine/model` to a mock or lazy engine)
        let (endpoint, auth_header) = {
            let reg = state.registry.read().await;
            let ep = if let Some(p) = port_opt {
                reg.endpoint_for_port(p)
                    .or_else(|| reg.endpoint_for(engine))
            } else {
                reg.endpoint_for(engine)
            }?;
            let auth = reg.auth_header_for(engine, port_opt);
            (ep, auth)
        };

        Some(Target {
            requested: requested.to_string(),
            alias_used,
            canonical_id: format!("{}/{}", engine.as_str(), upstream_model),
            engine,
            upstream_model,
            port: port_opt,
            endpoint,
            capability: need,
            est_load_bytes: 0,
            currently_resident: false,
            known_in_discovery: false,
            auth_header,
            fallback_on_error,
        })
    }

    async fn build_target_from_record(
        &self,
        state: &GatewayState,
        requested: &str,
        alias_used: Option<String>,
        rec: &ModelRecord,
        need: Capability,
        fallback_on_error: bool,
    ) -> Option<Target> {
        let (endpoint, auth_header) = {
            let reg = state.registry.read().await;
            let ep = rec
                .endpoint
                .clone()
                .or_else(|| rec.port.and_then(|p| reg.endpoint_for_port(p)))
                .or_else(|| reg.endpoint_for(rec.engine))?;
            let auth = reg.auth_header_for(rec.engine, rec.port);
            (ep, auth)
        };

        Some(Target {
            requested: requested.to_string(),
            alias_used,
            canonical_id: format!("{}/{}", rec.engine.as_str(), rec.name),
            engine: rec.engine,
            upstream_model: rec.name.clone(),
            port: rec.port,
            endpoint,
            capability: need,
            est_load_bytes: rec.estimated_load_bytes(),
            currently_resident: rec.is_resident(),
            known_in_discovery: true,
            auth_header,
            fallback_on_error,
        })
    }

    /// Checks unified memory budget before loading `target`.
    /// - Already resident or zero estimated load bytes -> `AlreadyResident`.
    /// - Sufficient headroom -> `Admitted`.
    /// - Insufficient headroom:
    ///   - `Suggest` mode (or `!auto_evict`): returns `Err(RouteError::InsufficientMemory)` (HTTP 507 + eviction suggestion).
    ///   - `IdleOnly` mode: gracefully unloads `PinPolicy::Idle` models (never `Pinned`), then re-evaluates.
    pub async fn admit(
        &self,
        state: &GatewayState,
        target: &Target,
    ) -> Result<AdmitDecision, RouteError> {
        if target.currently_resident || target.est_load_bytes == 0 {
            return Ok(AdmitDecision::AlreadyResident);
        }

        let Some(snapshot) = (self.memory_provider)() else {
            return Ok(AdmitDecision::Admitted {
                evicted: Vec::new(),
                reclaimed_bytes: 0,
            });
        };

        let (budget, mode, auto_evict, pinned_cfg) = {
            let cfg = state.config.read().await;
            (
                cfg.memory_budget(snapshot.total_bytes),
                cfg.auto_evict_mode,
                cfg.auto_evict,
                cfg.pinned_models.clone(),
            )
        };

        let pool_limit = budget.effective_model_limit_bytes();
        if pool_limit == 0 {
            return Ok(AdmitDecision::Admitted {
                evicted: Vec::new(),
                reclaimed_bytes: 0,
            });
        }

        let available = pool_limit.saturating_sub(snapshot.used_bytes);
        if target.est_load_bytes <= available {
            return Ok(AdmitDecision::Admitted {
                evicted: Vec::new(),
                reclaimed_bytes: 0,
            });
        }

        let deficit = target.est_load_bytes.saturating_sub(available);

        let annotated = self
            .collect_annotated_models(state, &pinned_cfg, &target.canonical_id)
            .await;
        let plan = plan_eviction(&annotated, deficit);

        if !auto_evict || mode == AutoEvictMode::Suggest {
            return Err(RouteError::InsufficientMemory {
                model: target.canonical_id.clone(),
                need_bytes: target.est_load_bytes,
                available_bytes: available,
                suggestion: plan,
            });
        }

        // AutoEvictMode::IdleOnly -> unload ONLY PinPolicy::Idle models (never Pinned/High/Normal).
        let mut evicted = Vec::new();
        let mut reclaimed: u64 = 0;

        {
            let reg = state.registry.read().await;
            for cand in &plan.candidates {
                if reclaimed >= deficit {
                    break;
                }
                if cand.pin_policy != PinPolicy::Idle {
                    continue;
                }
                tracing::info!(
                    "admission (IdleOnly) unloading idle model {} ({}) to reclaim {} bytes",
                    cand.model_id,
                    cand.engine,
                    cand.reclaim_bytes
                );
                let unload_res = reg.unload_model(cand.engine, &cand.name).await;
                if let Ok(res) = unload_res {
                    if res.success {
                        reclaimed = reclaimed.saturating_add(cand.reclaim_bytes);
                        evicted.push(format!("{}/{}", cand.engine.as_str(), cand.name));
                    }
                }
            }
        }

        if reclaimed >= deficit {
            Ok(AdmitDecision::Admitted {
                evicted,
                reclaimed_bytes: reclaimed,
            })
        } else {
            let remaining_deficit = deficit.saturating_sub(reclaimed);
            let remaining_models: Vec<ModelRecord> = annotated
                .into_iter()
                .filter(|m| !evicted.contains(&format!("{}/{}", m.engine.as_str(), m.name)))
                .collect();
            let remaining_plan = plan_eviction(&remaining_models, remaining_deficit);
            Err(RouteError::InsufficientMemory {
                model: target.canonical_id.clone(),
                need_bytes: target.est_load_bytes,
                available_bytes: available.saturating_add(reclaimed),
                suggestion: remaining_plan,
            })
        }
    }

    async fn collect_annotated_models(
        &self,
        state: &GatewayState,
        pinned_cfg: &[String],
        exclude_canonical_id: &str,
    ) -> Vec<ModelRecord> {
        let models = {
            let reg = state.registry.read().await;
            reg.discover_all_models().await
        };
        let overrides = state.pin_overrides.read().await.clone();
        let last_used = state.last_used_map.read().await.clone();

        models
            .into_iter()
            .filter_map(|mut m| {
                let slash_id = format!("{}/{}", m.engine.as_str(), m.name);
                if slash_id == exclude_canonical_id {
                    return None;
                }
                if let Some(p) = overrides.get(&slash_id).or_else(|| overrides.get(&m.id)) {
                    m.pin_policy = *p;
                } else if pinned_cfg
                    .iter()
                    .any(|id| id == &m.id || id == &slash_id || id == &m.name)
                {
                    m.pin_policy = PinPolicy::Pinned;
                }
                if let Some(ts) = last_used
                    .get(&slash_id)
                    .or_else(|| last_used.get(&m.id))
                    .or_else(|| last_used.get(&m.name))
                {
                    m.last_used_epoch_ms = (*ts).max(m.last_used_epoch_ms);
                }
                Some(m)
            })
            .collect()
    }

    /// Ensures `target` is loaded using single-flight deduplication so N concurrent requests
    /// to the same unloaded model trigger at most 1 upstream `load_model()` call.
    ///
    /// If `keepalive_tx` is provided (for streaming requests), emits SSE keepalive comments
    /// `: unifymem loading <model> <elapsed>s\n\n` every `keepalive_interval`.
    /// Returns the cold-start duration in milliseconds (0 if already resident).
    pub async fn ensure_loaded(
        &self,
        state: &GatewayState,
        target: &Target,
        keepalive_tx: Option<mpsc::UnboundedSender<String>>,
    ) -> Result<u64, RouteError> {
        if target.currently_resident {
            return Ok(0);
        }

        // If the model wasn't discovered via an adapter's listing API (e.g. direct prefix to a
        // lightweight OpenAI-compatible mock without management APIs), skip explicit load_model.
        if !target.known_in_discovery {
            return Ok(0);
        }

        let adapter = {
            let reg = state.registry.read().await;
            target
                .port
                .and_then(|p| reg.adapter_for_port(p))
                .or_else(|| reg.adapter_for(target.engine))
        };
        let Some(adapter) = adapter else {
            return Ok(0);
        };

        if adapter.is_ready(&target.upstream_model).await {
            return Ok(0);
        }

        let start = Instant::now();
        let key = target.canonical_id.clone();

        // Single-flight lookup/insert.
        let shared_fut = {
            let mut map = self.inflight_loads.lock().await;
            if let Some(existing) = map.get(&key) {
                existing.clone()
            } else {
                let inflight_ref = Arc::clone(&self.inflight_loads);
                let key_for_cleanup = key.clone();
                let upstream_model = target.upstream_model.clone();
                let poll_interval = self.ready_poll_interval;
                let max_wait = self.load_timeout;

                let fut: InflightLoadFuture = async move {
                    let res = match adapter.load_model(&upstream_model).await {
                        Ok(load_res) => {
                            if !load_res.success {
                                Err(load_res.message)
                            } else {
                                // Poll is_ready until ready or deadline.
                                let deadline = Instant::now() + max_wait;
                                loop {
                                    if adapter.is_ready(&upstream_model).await {
                                        break Ok(());
                                    }
                                    if Instant::now() >= deadline {
                                        break Err(format!(
                                            "model `{upstream_model}` did not become ready in time"
                                        ));
                                    }
                                    tokio::time::sleep(poll_interval).await;
                                }
                            }
                        }
                        Err(AdapterError::LoadUnsupported { .. }) => Ok(()),
                        Err(err) => Err(err.to_string()),
                    };

                    let mut guard = inflight_ref.lock().await;
                    guard.remove(&key_for_cleanup);
                    res
                }
                .boxed()
                .shared();

                map.insert(key.clone(), fut.clone());
                fut
            }
        };

        // Await shared future with timeout and optional SSE keepalive comments.
        let timeout_fut = tokio::time::timeout(self.load_timeout, shared_fut);
        tokio::pin!(timeout_fut);

        let result = if let Some(tx) = keepalive_tx {
            let mut ticker = tokio::time::interval(self.keepalive_interval);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            // Emit first tick after one interval (or immediately? emitting after first interval avoids
            // noise for fast loads, while slow loads receive comments every `keepalive_interval`).
            ticker.tick().await;
            loop {
                tokio::select! {
                    res = &mut timeout_fut => break res,
                    _ = ticker.tick() => {
                        let elapsed = start.elapsed().as_secs();
                        let comment = format!(": unifymem loading {} {}s\n\n", target.canonical_id, elapsed);
                        let _ = tx.send(comment);
                    }
                }
            }
        } else {
            timeout_fut.await
        };

        match result {
            Ok(Ok(())) => Ok(start.elapsed().as_millis() as u64),
            Ok(Err(message)) => Err(RouteError::LoadFailed {
                model: target.canonical_id.clone(),
                engine: target.engine,
                message,
            }),
            Err(_) => Err(RouteError::LoadTimeout {
                model: target.canonical_id.clone(),
                timeout_secs: self.load_timeout.as_secs(),
            }),
        }
    }
}

pub fn satisfies_capability(caps: &BTreeSet<Capability>, need: Capability) -> bool {
    if caps.contains(&need) {
        return true;
    }
    match need {
        Capability::Chat => caps.contains(&Capability::Completion),
        Capability::Completion => caps.contains(&Capability::Chat),
        _ => false,
    }
}

fn is_specialized_capability(cap: Capability) -> bool {
    !matches!(cap, Capability::Chat | Capability::Completion)
}

fn alias_name_affinity(alias_lower: &str, model_name: &str) -> u8 {
    let lower = model_name.to_ascii_lowercase();
    match alias_lower {
        "coder" => {
            if lower.contains("coder") || lower.contains("code") {
                2
            } else {
                0
            }
        }
        "fast" => {
            if lower.contains("flash")
                || lower.contains("mini")
                || lower.contains("4b")
                || lower.contains("7b")
                || lower.contains("8b")
            {
                2
            } else {
                0
            }
        }
        "vision" => {
            if lower.contains("vl") || lower.contains("vision") || lower.contains("gemma4") {
                2
            } else {
                0
            }
        }
        "embed" => {
            if lower.contains("embed") || lower.contains("bge") {
                2
            } else {
                0
            }
        }
        "rerank" => {
            if lower.contains("rerank") {
                2
            } else {
                0
            }
        }
        "image" => {
            if lower.contains("minimax") && lower.contains("h3") {
                3
            } else if lower.contains("minimax") || lower.contains("flux") || lower.contains("image")
            {
                2
            } else {
                0
            }
        }
        _ => 0,
    }
}
