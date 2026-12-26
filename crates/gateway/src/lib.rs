pub mod cluster;
pub mod jobs;
pub mod memory_worker;
pub mod metrics;
pub mod orchestrator;
pub mod routes;
pub mod sweeper;

#[cfg(test)]
mod tests;

pub use cluster::{ClusterManager, NODE_TARGET_HEADER};
pub use jobs::{Artifact, Job, JobEvent, JobKind, JobManager, JobState};
pub use memory_worker::{run_screen_capture_once, spawn_memory_worker};
pub use metrics::{MetricsStore, MetricsSummary, RequestLogEntry, DEFAULT_METRICS_CAPACITY};
pub use orchestrator::{
    AdmitDecision, CircuitBreaker, MemorySnapshotProvider, Orchestrator, ResolutionPlan,
    RouteError, Target,
};
pub use routes::memory::{AskMemoryResponse, MemoryStatusResponse};
pub use routes::openai::{MEMORY_HITS_HEADER, MEMORY_INJECT_HEADER};
pub use sweeper::{run_sweep_once, spawn_idle_sweeper, SweepReport};

use axum::{
    extract::{DefaultBodyLimit, Request, State},
    http::{header, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, patch, post, put},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::future::Future;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use thiserror::Error;
use tokio::sync::{watch, RwLock};
use tower_http::cors::{Any, CorsLayer};
use unifymem_adapters::supervisor::ProcessSupervisor;
use unifymem_adapters::{AdapterRegistry, EngineStatus};
use unifymem_core::{
    find_alias, find_profile, AutoEvictMode, Capability, EngineKind, EvictionPlan, MemoryBudget,
    ModelRecord, PinPolicy, Profile, SecretStore, UnifyMemConfig,
};
use unifymem_memory::MemoryStore;
use unifymem_monitor::{now_epoch_ms, MemorySnapshot};

/// Maximum HTTP request body size accepted by the gateway (64 MiB for audio/vision/init images).
pub const MAX_BODY_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum GatewayError {
    #[error("failed to bind gateway address {addr}: {source}")]
    Bind {
        addr: String,
        source: std::io::Error,
    },
    #[error("gateway server error: {0}")]
    Serve(#[from] std::io::Error),
}

/// Builds a streaming-safe `reqwest::Client` without a global total timeout.
/// Uses `connect_timeout(5s)`, `read_timeout(120s)` (idle timeout between chunks),
/// and `pool_idle_timeout(90s)` so long SSE streams and media jobs are never truncated.
pub fn build_streaming_http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .read_timeout(Duration::from_secs(120))
        .pool_idle_timeout(Duration::from_secs(90))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

/// Shared runtime state for the local UnifyMem gateway and embedded desktop app.
pub struct GatewayState {
    pub config: RwLock<UnifyMemConfig>,
    pub config_path: Option<PathBuf>,
    pub registry: RwLock<AdapterRegistry>,
    pub secrets: SecretStore,
    pub orchestrator: Arc<Orchestrator>,
    pub metrics: Arc<MetricsStore>,
    pub jobs: Arc<JobManager>,
    pub supervisor: Arc<ProcessSupervisor>,
    pub cluster: Arc<ClusterManager>,
    pub memory: Arc<MemoryStore>,
    pub screen_capture_paused: AtomicBool,
    pub pin_overrides: RwLock<HashMap<String, PinPolicy>>,
    pub last_used_map: RwLock<HashMap<String, u64>>,
    pub gateway_running: AtomicBool,
    pub last_error: RwLock<Option<String>>,
    pub http: reqwest::Client,
    pub started_at_epoch_ms: u64,
}

impl GatewayState {
    pub fn new(config: UnifyMemConfig) -> Self {
        Self::new_with_config_path(config, None)
    }

    pub fn new_with_config_path(config: UnifyMemConfig, config_path: Option<PathBuf>) -> Self {
        Self::new_with_options(
            config,
            config_path,
            SecretStore::system(),
            Arc::new(Orchestrator::new()),
            Arc::new(JobManager::default()),
        )
    }

    pub fn new_with_options(
        config: UnifyMemConfig,
        config_path: Option<PathBuf>,
        secrets: SecretStore,
        orchestrator: Arc<Orchestrator>,
        jobs: Arc<JobManager>,
    ) -> Self {
        let memory = open_memory_store(&config, config_path.is_some());
        Self::new_with_memory(config, config_path, secrets, orchestrator, jobs, memory)
    }

    pub fn new_with_memory(
        config: UnifyMemConfig,
        config_path: Option<PathBuf>,
        secrets: SecretStore,
        orchestrator: Arc<Orchestrator>,
        jobs: Arc<JobManager>,
        memory: Arc<MemoryStore>,
    ) -> Self {
        let registry = AdapterRegistry::from_config_with_secrets(&config, secrets.clone());
        let initial_pins: HashMap<String, PinPolicy> = config
            .pin_overrides
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect();
        Self {
            config: RwLock::new(config),
            config_path,
            registry: RwLock::new(registry),
            secrets,
            orchestrator,
            metrics: Arc::new(MetricsStore::default()),
            jobs,
            supervisor: Arc::new(ProcessSupervisor::new()),
            cluster: Arc::new(ClusterManager::new()),
            memory,
            screen_capture_paused: AtomicBool::new(false),
            pin_overrides: RwLock::new(initial_pins),
            last_used_map: RwLock::new(HashMap::new()),
            gateway_running: AtomicBool::new(false),
            last_error: RwLock::new(None),
            http: build_streaming_http_client(),
            started_at_epoch_ms: now_epoch_ms(),
        }
    }

    pub fn is_screen_capture_paused(&self) -> bool {
        self.screen_capture_paused.load(Ordering::Relaxed)
    }

    pub fn set_screen_capture_paused(&self, paused: bool) {
        self.screen_capture_paused.store(paused, Ordering::Relaxed);
    }

    /// Returns a human-readable label for the node currently preferred for background memory tasks.
    pub async fn active_background_node_label(&self) -> String {
        let (prefer_peer, preferred_id, has_peers) = {
            let cfg = self.config.read().await;
            (
                cfg.memory.prefer_peer_for_background,
                cfg.memory.preferred_background_node.clone(),
                cfg.peers.iter().any(|p| p.enabled),
            )
        };
        if prefer_peer && has_peers {
            let snap = self.cluster.cached_or_poll(self).await;
            if let Some(ref pid) = preferred_id {
                if snap
                    .peers
                    .iter()
                    .any(|p| p.online && p.id.eq_ignore_ascii_case(pid))
                {
                    return pid.clone();
                }
            }
            if let Some(any_online) = snap.peers.iter().find(|p| p.online) {
                return any_online.id.clone();
            }
        }
        "local".to_string()
    }

    /// Resolves `(base_url, model_name, optional_auth_header)` for background Global Memory tasks
    /// (daily digest distillation, Ask Memory, embeddings).
    ///
    /// When `config.memory.prefer_peer_for_background` is true, prefers `preferred_background_node`
    /// (or the first online peer) with a matching model, falling back cleanly to local models / gateway.
    pub async fn resolve_background_llm_endpoint(
        &self,
        alias: &str,
        cap: Capability,
    ) -> Option<(String, String, Option<String>)> {
        let (prefer_peer, preferred_id, has_peers, gw_port, gw_key) = {
            let cfg = self.config.read().await;
            (
                cfg.memory.prefer_peer_for_background,
                cfg.memory.preferred_background_node.clone(),
                cfg.peers.iter().any(|p| p.enabled),
                cfg.gateway_port,
                cfg.api_key.clone().filter(|k| !k.trim().is_empty()),
            )
        };

        // 1. Prefer configured background peer if online & supports `cap`.
        if prefer_peer && has_peers {
            let snap = self.cluster.cached_or_poll(self).await;
            let ordered_peers: Vec<_> = {
                let mut list: Vec<_> = snap.peers.iter().filter(|p| p.online).collect();
                if let Some(ref pref) = preferred_id {
                    list.sort_by_key(|p| {
                        if p.id.eq_ignore_ascii_case(pref) {
                            0
                        } else {
                            1
                        }
                    });
                }
                list
            };

            for peer_status in ordered_peers {
                if let Some(matching_model) =
                    peer_status.models.iter().find(|m| m.has_capability(cap))
                {
                    if let Some((peer_cfg, auth)) =
                        self.cluster.find_peer(self, &peer_status.id).await
                    {
                        let model_id =
                            format!("{}/{}", matching_model.engine.as_str(), matching_model.name);
                        return Some((peer_cfg.base_url, model_id, auth));
                    }
                }
            }
        }

        // 2. Fallback to direct local adapter resolution for the requested alias/capability.
        if let Ok(target) = self.orchestrator.resolve(self, alias, cap).await {
            return Some((target.endpoint, target.upstream_model, target.auth_header));
        }

        // 3. Last-resort fallback to local gateway loopback if actively serving.
        if self.is_running() {
            return Some((
                format!("http://127.0.0.1:{gw_port}"),
                alias.to_string(),
                gw_key.map(|k| format!("Bearer {k}")),
            ));
        }

        None
    }

    /// Best-effort single-text embedding via `config.memory.embedding_model` (preferring a configured
    /// background peer, falling back to local). Returns `None` without error when no embedding engine is reachable.
    pub async fn embed_text_best_effort(&self, text: &str) -> Option<(String, Vec<f32>)> {
        if text.trim().is_empty() {
            return None;
        }
        let embed_alias = {
            let cfg = self.config.read().await;
            if !cfg.memory.enabled {
                return None;
            }
            cfg.memory.embedding_model.clone()
        };
        let (endpoint, model_name, auth_header) = self
            .resolve_background_llm_endpoint(&embed_alias, Capability::Embedding)
            .await?;

        let url = format!("{}/v1/embeddings", endpoint.trim_end_matches('/'));
        let payload = serde_json::json!({
            "model": model_name,
            "input": text,
        });
        let mut req = self.http.post(&url).json(&payload);
        if let Some(auth) = auth_header {
            req = req.header(header::AUTHORIZATION, auth);
        }

        let resp = tokio::time::timeout(Duration::from_secs(5), req.send())
            .await
            .ok()?
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let val = resp.json::<serde_json::Value>().await.ok()?;
        let arr = val.pointer("/data/0/embedding")?.as_array()?;
        let vec: Vec<f32> = arr
            .iter()
            .filter_map(|v| v.as_f64().map(|f| f as f32))
            .collect();
        if vec.is_empty() {
            None
        } else {
            Some((model_name, vec))
        }
    }

    /// Best-effort background embedding of newly ingested memory chunks.
    pub async fn embed_chunks_best_effort(&self, chunk_ids: Vec<String>) {
        for chunk_id in chunk_ids {
            let store = Arc::clone(&self.memory);
            let cid = chunk_id.clone();
            let chunk_opt = tokio::task::spawn_blocking(move || store.get_chunk(&cid))
                .await
                .ok()
                .and_then(|r| r.ok())
                .flatten();
            let Some(chunk) = chunk_opt else {
                continue;
            };
            if let Some((model_name, vec)) = self.embed_text_best_effort(&chunk.content).await {
                let store = Arc::clone(&self.memory);
                let _ = tokio::task::spawn_blocking(move || {
                    store.store_embedding(&chunk.id, &model_name, &vec)
                })
                .await;
            } else {
                // No embedding endpoint reachable right now; stop remaining chunks quietly.
                break;
            }
        }
    }

    pub fn uptime_seconds(&self) -> u64 {
        now_epoch_ms().saturating_sub(self.started_at_epoch_ms) / 1000
    }

    pub fn is_running(&self) -> bool {
        self.gateway_running.load(Ordering::Relaxed)
    }

    pub async fn last_error(&self) -> Option<String> {
        self.last_error.read().await.clone()
    }

    /// Rebuilds the adapter registry from current `config` and `secrets` (e.g. after updating
    /// upstream API keys or endpoints).
    pub async fn rebuild_registry(&self) {
        let cfg = self.config.read().await.clone();
        let next = AdapterRegistry::from_config_with_secrets(&cfg, self.secrets.clone());
        *self.registry.write().await = next;
    }

    /// Persists the current config (including `pin_overrides`) to `config_path` if set.
    pub async fn persist_config(&self) -> Result<(), String> {
        let Some(ref path) = self.config_path else {
            return Ok(());
        };
        let overrides = self.pin_overrides.read().await.clone();
        let mut cfg = self.config.write().await;
        cfg.pin_overrides = overrides.into_iter().collect();
        cfg.save_to_path(path).map_err(|e| e.to_string())
    }

    /// Activates a profile by ID: updates config, persists it, and executes real
    /// `unload_others` / `preload` actions (safe no-op if models/engines are offline).
    pub async fn activate_profile(&self, id: &str) -> Result<ProfileActivateResponse, String> {
        let (active_profile, profile, aliases, pinned_cfg) = {
            let mut cfg = self.config.write().await;
            let Some(profile): Option<Profile> = find_profile(&cfg.profiles, id).cloned() else {
                return Err(format!("profile `{id}` not found"));
            };

            cfg.active_profile = profile.id.clone();
            cfg.reserve_os_gb = profile.reserve_os_gb;
            cfg.auto_evict = profile.auto_evict;
            if !profile.pinned_models.is_empty() {
                cfg.pinned_models = profile.pinned_models.clone();
            }
            (
                cfg.active_profile.clone(),
                profile,
                cfg.aliases.clone(),
                cfg.pinned_models.clone(),
            )
        };

        if let Err(err) = self.persist_config().await {
            tracing::warn!("failed to persist config after profile activation: {err}");
        }

        let mut unloaded = Vec::new();
        let mut preloaded = Vec::new();
        let mut skipped = Vec::new();

        // 1. Execute `unload_others` when configured on the profile.
        if profile.unload_others {
            let discovered = {
                let reg = self.registry.read().await;
                reg.discover_all_models().await
            };
            let overrides = self.pin_overrides.read().await.clone();
            let keep_preferred = !profile.id.eq_ignore_ascii_case("quiet");

            let reg = self.registry.read().await;
            for mut m in discovered {
                if !m.is_resident() {
                    continue;
                }
                let slash_id = format!("{}/{}", m.engine.as_str(), m.name);
                if let Some(p) = overrides.get(&slash_id).or_else(|| overrides.get(&m.id)) {
                    m.pin_policy = *p;
                } else if pinned_cfg
                    .iter()
                    .any(|pid| pid == &m.id || pid == &slash_id || pid == &m.name)
                {
                    m.pin_policy = PinPolicy::Pinned;
                }

                if m.pin_policy == PinPolicy::Pinned {
                    skipped.push(format!("{slash_id} (pinned)"));
                    continue;
                }
                if keep_preferred && profile.preferred_engines.contains(&m.engine) {
                    skipped.push(format!("{slash_id} (preferred engine)"));
                    continue;
                }
                if !m.unload_supported {
                    skipped.push(format!("{slash_id} (unload unsupported)"));
                    continue;
                }

                let res = if let Some(port) = m.port {
                    reg.unload_by_port(port, &m.name).await
                } else {
                    reg.unload_model(m.engine, &m.name).await
                };
                match res {
                    Ok(ok) if ok.success => unloaded.push(slash_id),
                    _ => skipped.push(format!("{slash_id} (unload skipped/offline)")),
                }
            }
        }

        // 2. Execute `preload` aliases or model IDs when configured on the profile.
        for item in &profile.preload {
            let cap = find_alias(&aliases, item)
                .map(|a| a.capability)
                .unwrap_or(Capability::Chat);
            match self.orchestrator.resolve(self, item, cap).await {
                Ok(target) => {
                    if target.currently_resident {
                        preloaded.push(format!("{} (already resident)", target.canonical_id));
                        continue;
                    }
                    let reg = self.registry.read().await;
                    let res = if let Some(port) = target.port {
                        reg.load_by_port(port, &target.upstream_model).await
                    } else {
                        reg.load_model(target.engine, &target.upstream_model).await
                    };
                    match res {
                        Ok(ok) if ok.success => preloaded.push(target.canonical_id),
                        _ => skipped.push(format!("{item} (load failed/unsupported)")),
                    }
                }
                Err(_) => {
                    skipped.push(format!("{item} (offline or unresolved)"));
                }
            }
        }

        Ok(ProfileActivateResponse {
            active_profile,
            profile,
            unloaded,
            preloaded,
            skipped,
        })
    }

    /// Instant Memory Purge: gracefully unloads all non-Pinned resident models locally,
    /// and optionally across all enabled online peers when `include_peers` is `true`.
    pub async fn purge_memory(&self, include_peers: bool) -> PurgeResponse {
        let (pinned_cfg, enabled_peers) = {
            let cfg = self.config.read().await;
            let peers = if include_peers {
                cfg.peers.iter().filter(|p| p.enabled).cloned().collect()
            } else {
                Vec::new()
            };
            (cfg.pinned_models.clone(), peers)
        };

        let discovered = {
            let reg = self.registry.read().await;
            reg.discover_all_models().await
        };
        let overrides = self.pin_overrides.read().await.clone();

        let mut unloaded_local = Vec::new();
        let mut skipped_pinned = Vec::new();
        let mut estimated_freed_bytes = 0u64;

        {
            let reg = self.registry.read().await;
            for mut m in discovered {
                if !m.is_resident() {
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

                if m.pin_policy == PinPolicy::Pinned {
                    skipped_pinned.push(slash_id);
                    continue;
                }
                if !m.unload_supported {
                    continue;
                }

                let res = if let Some(port) = m.port {
                    reg.unload_by_port(port, &m.name).await
                } else {
                    reg.unload_model(m.engine, &m.name).await
                };
                if let Ok(ok) = res {
                    if ok.success {
                        estimated_freed_bytes =
                            estimated_freed_bytes.saturating_add(m.effective_bytes());
                        unloaded_local.push(slash_id);
                    }
                }
            }
        }

        let mut peer_results = Vec::new();
        for peer in enabled_peers {
            let summary = self.cluster.purge_on_peer(self, &peer).await;
            estimated_freed_bytes =
                estimated_freed_bytes.saturating_add(summary.estimated_freed_bytes);
            peer_results.push(summary);
        }

        self.cluster.invalidate_cache().await;

        PurgeResponse {
            unloaded_local,
            skipped_pinned,
            estimated_freed_bytes,
            peer_results,
        }
    }
}

/// Health endpoint payload.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthResponse {
    pub status: String,
    pub service: String,
    pub version: String,
    pub uptime_seconds: u64,
}

/// Full control-plane status response returned by `GET /v1/unify/status`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnifyStatusResponse {
    pub version: String,
    pub uptime_seconds: u64,
    pub memory: MemorySnapshot,
    pub budget: MemoryBudget,
    pub active_profile: String,
    pub auto_evict_mode: AutoEvictMode,
    pub idle_evict_seconds: u64,
    pub engines: Vec<EngineStatus>,
    pub models: Vec<ModelRecord>,
    pub eviction_suggestion: Option<EvictionPlan>,
    pub gateway_bind: String,
    pub gateway_running: bool,
    pub allow_lan: bool,
}

/// Request payload for `POST /v1/unify/unload`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnloadRequest {
    #[serde(default)]
    pub engine: Option<EngineKind>,
    #[serde(default)]
    pub port: Option<u16>,
    pub model_id: String,
    #[serde(default)]
    pub force: Option<bool>,
}

/// Request payload for `POST /v1/unify/budget` / `PUT /v1/unify/budget`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BudgetUpdateRequest {
    #[serde(default)]
    pub reserve_os_gb: Option<f64>,
    #[serde(default)]
    pub auto_evict: Option<bool>,
    #[serde(default)]
    pub auto_evict_mode: Option<AutoEvictMode>,
    #[serde(default)]
    pub idle_evict_seconds: Option<u64>,
    #[serde(default)]
    pub active_profile: Option<String>,
    #[serde(default)]
    pub soft_pressure_threshold: Option<f32>,
    #[serde(default)]
    pub critical_pressure_threshold: Option<f32>,
}

/// Optional request payload for `POST /v1/unify/discover`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DiscoverRequest {
    #[serde(default)]
    pub ports: Option<Vec<u16>>,
}

/// Request payload for `PUT /v1/unify/credentials/{engine_id}`.
#[derive(Clone, Deserialize)]
pub struct CredentialUpdateRequest {
    pub api_key: String,
}

impl std::fmt::Debug for CredentialUpdateRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CredentialUpdateRequest")
            .field("api_key", &"<redacted>")
            .finish()
    }
}

/// Response payload for credential updates (never echoes secrets).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CredentialStatusResponse {
    pub engine_id: String,
    pub configured: bool,
}

/// Response payload for `POST /v1/unify/profiles/{id}/activate`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileActivateResponse {
    pub active_profile: String,
    pub profile: Profile,
    pub unloaded: Vec<String>,
    pub preloaded: Vec<String>,
    pub skipped: Vec<String>,
}

/// Request payload for `POST /v1/unify/purge`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PurgeRequest {
    #[serde(default)]
    pub include_peers: bool,
}

/// Per-peer result included in `PurgeResponse`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PurgeNodeSummary {
    pub node_id: String,
    pub ok: bool,
    pub unloaded: Vec<String>,
    pub estimated_freed_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Response payload for `POST /v1/unify/purge`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PurgeResponse {
    pub unloaded_local: Vec<String>,
    pub skipped_pinned: Vec<String>,
    pub estimated_freed_bytes: u64,
    pub peer_results: Vec<PurgeNodeSummary>,
}

/// Request payload for `DELETE /v1/unify/assets`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeleteAssetRequest {
    pub path: String,
}

/// Response payload for `DELETE /v1/unify/assets`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeleteAssetResponse {
    pub path: String,
    pub reclaimed_bytes: u64,
    pub deleted: bool,
}

/// OpenAI-compatible model object.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenAiModel {
    pub id: String,
    pub object: String,
    pub created: u64,
    pub owned_by: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unifymem_engine: Option<EngineKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unifymem_state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unifymem_capabilities: Option<Vec<Capability>>,
}

/// OpenAI-compatible `/v1/models` response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenAiModelList {
    pub object: String,
    pub data: Vec<OpenAiModel>,
}

/// Builds the Axum router with all gateway, multimodal, media, and UnifyMem control-plane routes.
pub fn build_router(state: Arc<GatewayState>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    Router::new()
        // Health & OpenAI-compatible text/vision/embedding/rerank routes
        .route("/health", get(routes::unify::handle_health))
        .route("/v1/models", get(routes::openai::handle_v1_models))
        .route(
            "/v1/chat/completions",
            post(routes::openai::handle_chat_completions),
        )
        .route("/v1/completions", post(routes::openai::handle_completions))
        .route("/v1/responses", post(routes::openai::handle_responses))
        .route("/v1/messages", post(routes::openai::handle_messages))
        .route("/v1/embeddings", post(routes::openai::handle_embeddings))
        .route("/v1/rerank", post(routes::openai::handle_rerank))
        // Audio routes (multipart STT + binary TTS)
        .route(
            "/v1/audio/transcriptions",
            post(routes::audio::handle_audio_transcriptions),
        )
        .route("/v1/audio/speech", post(routes::audio::handle_audio_speech))
        .route("/v1/audio/voices", get(routes::audio::handle_audio_voices))
        // Media generation routes (ComfyUI image & video jobs)
        .route(
            "/v1/images/generations",
            post(routes::media::handle_image_generations),
        )
        .route("/v1/videos", post(routes::media::handle_video_generations))
        // UnifyMem control-plane routes
        .route("/v1/unify/status", get(routes::unify::handle_unify_status))
        .route("/v1/unify/unload", post(routes::unify::handle_unify_unload))
        .route(
            "/v1/unify/models/{id}/load",
            post(routes::unify::handle_model_load),
        )
        .route(
            "/v1/unify/models/{engine}/{id}/load",
            post(routes::unify::handle_model_load_with_engine),
        )
        .route(
            "/v1/unify/models/{id}/unload",
            post(routes::unify::handle_model_unload),
        )
        .route(
            "/v1/unify/models/{engine}/{id}/unload",
            post(routes::unify::handle_model_unload_with_engine),
        )
        .route("/v1/unify/discover", post(routes::unify::handle_discover))
        .route(
            "/v1/unify/aliases",
            get(routes::unify::handle_get_aliases).put(routes::unify::handle_put_aliases),
        )
        .route(
            "/v1/unify/requests",
            get(routes::unify::handle_get_requests),
        )
        .route("/v1/unify/metrics", get(routes::unify::handle_get_metrics))
        .route(
            "/v1/unify/credentials/{engine_id}",
            put(routes::unify::handle_put_credential)
                .delete(routes::unify::handle_delete_credential),
        )
        .route(
            "/v1/unify/budget",
            get(routes::unify::handle_get_budget)
                .post(routes::unify::handle_update_budget)
                .put(routes::unify::handle_update_budget),
        )
        .route(
            "/v1/unify/profiles",
            get(routes::unify::handle_get_profiles),
        )
        .route(
            "/v1/unify/profiles/{id}/activate",
            post(routes::unify::handle_activate_profile),
        )
        // v0.4 Cluster, Managed Workers, Disk Assets, and Instant Purge routes
        .route("/v1/unify/cluster", get(routes::unify::handle_get_cluster))
        .route(
            "/v1/unify/cluster/peers",
            post(routes::unify::handle_upsert_peer),
        )
        .route(
            "/v1/unify/cluster/peers/{id}",
            delete(routes::unify::handle_delete_peer),
        )
        .route(
            "/v1/unify/cluster/peers/{id}/unload",
            post(routes::unify::handle_peer_unload),
        )
        .route("/v1/unify/workers", get(routes::unify::handle_list_workers))
        .route(
            "/v1/unify/workers/{id}/start",
            post(routes::unify::handle_start_worker),
        )
        .route(
            "/v1/unify/workers/{id}/stop",
            post(routes::unify::handle_stop_worker),
        )
        .route(
            "/v1/unify/assets",
            get(routes::unify::handle_get_assets).delete(routes::unify::handle_delete_asset),
        )
        .route("/v1/unify/purge", post(routes::unify::handle_purge))
        // v0.5 Global Memory & Context Hub routes + HTTP MCP endpoint
        .route(
            "/v1/unify/memory/status",
            get(routes::memory::handle_memory_status),
        )
        .route(
            "/v1/unify/memory/search",
            get(routes::memory::handle_memory_search),
        )
        .route(
            "/v1/unify/memory/timeline",
            get(routes::memory::handle_memory_timeline),
        )
        .route(
            "/v1/unify/memory/events/{id}",
            delete(routes::memory::handle_delete_event),
        )
        .route(
            "/v1/unify/memory/brief",
            get(routes::memory::handle_memory_brief),
        )
        .route(
            "/v1/unify/memory/digests",
            get(routes::memory::handle_list_digests),
        )
        .route(
            "/v1/unify/memory/digests/generate",
            post(routes::memory::handle_generate_digest),
        )
        .route(
            "/v1/unify/memory/facts",
            get(routes::memory::handle_list_facts).post(routes::memory::handle_add_fact),
        )
        .route(
            "/v1/unify/memory/facts/{id}",
            patch(routes::memory::handle_update_fact).delete(routes::memory::handle_delete_fact),
        )
        .route(
            "/v1/unify/memory/loops",
            get(routes::memory::handle_list_loops).post(routes::memory::handle_add_loop),
        )
        .route(
            "/v1/unify/memory/loops/{id}",
            patch(routes::memory::handle_update_loop).delete(routes::memory::handle_delete_loop),
        )
        .route(
            "/v1/unify/memory/ingest",
            post(routes::memory::handle_memory_ingest),
        )
        .route(
            "/v1/unify/memory/ask",
            post(routes::memory::handle_memory_ask),
        )
        .route(
            "/v1/unify/memory/scan-dirs",
            post(routes::memory::handle_scan_dirs),
        )
        .route(
            "/v1/unify/memory/screen/toggle",
            post(routes::memory::handle_screen_toggle),
        )
        .route(
            "/v1/unify/memory/purge",
            delete(routes::memory::handle_memory_purge),
        )
        .route(
            "/v1/unify/memory/config",
            put(routes::memory::handle_put_memory_config),
        )
        .route("/mcp", post(routes::memory::handle_mcp_http))
        // Media job & artifact control-plane routes
        .route("/v1/unify/jobs", get(routes::media::handle_list_jobs))
        .route(
            "/v1/unify/jobs/{id}",
            get(routes::media::handle_get_job).delete(routes::media::handle_cancel_job),
        )
        .route(
            "/v1/unify/jobs/{id}/events",
            get(routes::media::handle_job_events),
        )
        .route(
            "/v1/unify/artifacts/{job_id}/{file}",
            get(routes::media::handle_get_artifact),
        )
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .layer(middleware::from_fn_with_state(
            Arc::clone(&state),
            bearer_auth_middleware,
        ))
        .layer(cors)
        .with_state(state)
}

/// Starts the gateway server using a shared `Arc<GatewayState>` and graceful shutdown signal.
pub async fn serve_with_state<F>(state: Arc<GatewayState>, shutdown: F) -> Result<(), GatewayError>
where
    F: Future<Output = ()> + Send + 'static,
{
    let (bind_host, bind_port) = {
        let cfg = state.config.read().await;
        (cfg.bind_host().to_string(), cfg.gateway_port)
    };
    let addr_str = format!("{bind_host}:{bind_port}");
    let addr: SocketAddr = addr_str.parse().map_err(|e| {
        let err_msg = format!("invalid gateway bind address `{addr_str}`: {e}");
        if let Ok(mut guard) = state.last_error.try_write() {
            *guard = Some(err_msg);
        }
        GatewayError::Bind {
            addr: addr_str.clone(),
            source: std::io::Error::new(std::io::ErrorKind::InvalidInput, e),
        }
    })?;

    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(source) => {
            *state.last_error.write().await = Some(format!("bind {addr_str} failed: {source}"));
            state.gateway_running.store(false, Ordering::Relaxed);
            return Err(GatewayError::Bind {
                addr: addr_str,
                source,
            });
        }
    };

    *state.last_error.write().await = None;
    state.gateway_running.store(true, Ordering::Relaxed);
    tracing::info!("UnifyMem gateway listening on http://{addr}");

    // Bridge caller's shutdown future to Axum graceful shutdown, idle sweeper, and memory worker.
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let sweeper_handle = sweeper::spawn_idle_sweeper(Arc::clone(&state), shutdown_rx.clone());
    let memory_handle = memory_worker::spawn_memory_worker(Arc::clone(&state), shutdown_rx.clone());

    let shutdown_signal = async move {
        shutdown.await;
        let _ = shutdown_tx.send(true);
    };

    let app = build_router(Arc::clone(&state));
    let serve_result = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal)
        .await;

    let _ = sweeper_handle.await;
    let _ = memory_handle.await;

    state.gateway_running.store(false, Ordering::Relaxed);
    if let Err(ref err) = serve_result {
        *state.last_error.write().await = Some(err.to_string());
    }
    serve_result?;
    Ok(())
}

/// Starts the standalone local HTTP gateway server.
pub async fn serve(config: UnifyMemConfig) -> Result<(), GatewayError> {
    let state = Arc::new(GatewayState::new_with_config_path(
        config,
        Some(UnifyMemConfig::default_config_path()),
    ));
    serve_with_state(state, std::future::pending()).await
}

async fn bearer_auth_middleware(
    State(state): State<Arc<GatewayState>>,
    req: Request,
    next: Next,
) -> Response {
    if req.uri().path() == "/health" {
        return next.run(req).await;
    }

    let (allow_lan, api_key) = {
        let cfg = state.config.read().await;
        (cfg.allow_lan, cfg.api_key.clone())
    };

    let expected_key = api_key.filter(|k| !k.trim().is_empty());
    if !allow_lan && expected_key.is_none() {
        return next.run(req).await;
    }

    let Some(expected) = expected_key else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({
                "error": { "message": "gateway requires an API key when allow_lan is enabled" }
            })),
        )
            .into_response();
    };

    let authorized = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .map(|token| token == expected)
        .unwrap_or(false);

    if !authorized {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({
                "error": { "message": "invalid or missing Authorization: Bearer token" }
            })),
        )
            .into_response();
    }

    next.run(req).await
}

fn open_memory_store(config: &UnifyMemConfig, persistent_by_default: bool) -> Arc<MemoryStore> {
    if let Some(ref custom_path) = config.memory.db_path {
        let trimmed = custom_path.trim();
        if !trimmed.is_empty() {
            if let Ok(store) = MemoryStore::open_from_path_str(trimmed) {
                return Arc::new(store);
            }
        }
    }

    if persistent_by_default {
        let path = UnifyMemConfig::default_memory_db_path();
        if let Ok(store) = MemoryStore::open(&path) {
            return Arc::new(store);
        }
    }

    Arc::new(
        MemoryStore::open_in_memory()
            .expect("opening in-memory SQLite database for UnifyMem memory store"),
    )
}
