use crate::{
    BudgetUpdateRequest, CredentialStatusResponse, CredentialUpdateRequest, DeleteAssetRequest,
    DeleteAssetResponse, DiscoverRequest, GatewayState, HealthResponse, ProfileActivateResponse,
    PurgeRequest, UnifyStatusResponse, UnloadRequest,
};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::Arc;
use unifymem_adapters::assets::{allowed_asset_root_paths, delete_model_asset, scan_model_assets};
use unifymem_adapters::{
    default_discovery_ports, discover_local_services, resolve_model_engine, LoadResult,
    UnloadResult,
};
use unifymem_core::{
    plan_eviction, ClusterSnapshot, EngineKind, ManagedWorkerConfig, MemoryBudget, ModelRecord,
    PeerNodeConfig, PinPolicy, RouteAlias,
};
use unifymem_monitor::{collect_memory_snapshot, now_epoch_ms, MemorySnapshot};

#[derive(Debug, Deserialize)]
pub struct RequestsQuery {
    #[serde(default)]
    pub limit: Option<usize>,
}

pub async fn handle_health(State(state): State<Arc<GatewayState>>) -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok".to_string(),
        service: "unifymem-gateway".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        uptime_seconds: state.uptime_seconds(),
    })
}

pub async fn handle_unify_status(
    State(state): State<Arc<GatewayState>>,
) -> Json<UnifyStatusResponse> {
    let memory = state
        .orchestrator
        .memory_snapshot()
        .or_else(|| collect_memory_snapshot().ok())
        .unwrap_or_else(|| MemorySnapshot {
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
            pressure_level: unifymem_core::PressureLevel::Normal,
            pressure_ratio: 0.0,
            page_size_bytes: 16384,
            platform: std::env::consts::OS.to_string(),
        });

    let (
        budget,
        active_profile,
        auto_evict_mode,
        idle_evict_seconds,
        pinned_cfg,
        gateway_bind,
        allow_lan,
    ) = {
        let cfg = state.config.read().await;
        (
            cfg.memory_budget(memory.total_bytes),
            cfg.active_profile.clone(),
            cfg.auto_evict_mode,
            cfg.idle_evict_seconds,
            cfg.pinned_models.clone(),
            format!("{}:{}", cfg.bind_host(), cfg.gateway_port),
            cfg.allow_lan,
        )
    };

    let engines = {
        let reg = state.registry.read().await;
        reg.probe_all().await
    };

    let overrides = state.pin_overrides.read().await.clone();
    let last_used = state.last_used_map.read().await.clone();
    let mut models: Vec<ModelRecord> = engines.iter().flat_map(|e| e.models.clone()).collect();
    for model in &mut models {
        let slash_id = format!("{}/{}", model.engine.as_str(), model.name);
        if let Some(policy) = overrides
            .get(&slash_id)
            .or_else(|| overrides.get(&model.id))
        {
            model.pin_policy = *policy;
        } else if pinned_cfg
            .iter()
            .any(|id| id == &model.id || id == &slash_id || id == &model.name)
        {
            model.pin_policy = PinPolicy::Pinned;
        }
        if let Some(ts) = last_used
            .get(&slash_id)
            .or_else(|| last_used.get(&model.id))
            .or_else(|| last_used.get(&model.name))
        {
            model.last_used_epoch_ms = (*ts).max(model.last_used_epoch_ms);
        }
    }

    let pool_limit = budget.effective_model_limit_bytes();
    let eviction_suggestion = if memory.used_bytes > pool_limit && pool_limit > 0 {
        let deficit = memory.used_bytes.saturating_sub(pool_limit);
        Some(plan_eviction(&models, deficit))
    } else {
        None
    };

    Json(UnifyStatusResponse {
        version: env!("CARGO_PKG_VERSION").to_string(),
        uptime_seconds: state.uptime_seconds(),
        memory,
        budget,
        active_profile,
        auto_evict_mode,
        idle_evict_seconds,
        engines,
        models,
        eviction_suggestion,
        gateway_bind,
        gateway_running: state.is_running(),
        allow_lan,
    })
}

pub async fn handle_unify_unload(
    State(state): State<Arc<GatewayState>>,
    Json(req): Json<UnloadRequest>,
) -> impl IntoResponse {
    let reg = state.registry.read().await;
    let result = if let Some(port) = req.port {
        reg.unload_by_port(port, &req.model_id).await
    } else {
        let discovered = reg.discover_all_models().await;
        let (engine, upstream_name, resolved_port) = req
            .engine
            .map(|e| (e, req.model_id.clone(), None))
            .or_else(|| resolve_model_engine(&req.model_id, &discovered))
            .unwrap_or((EngineKind::Ollama, req.model_id.clone(), None));
        if let Some(p) = resolved_port {
            reg.unload_by_port(p, &upstream_name).await
        } else {
            reg.unload_model(engine, &upstream_name).await
        }
    };

    match result {
        Ok(res) => {
            let status = if res.success {
                StatusCode::OK
            } else {
                StatusCode::BAD_GATEWAY
            };
            (status, Json(serde_json::to_value(res).unwrap_or_default()))
        }
        Err(err) => {
            let engine = req.engine.unwrap_or(EngineKind::Ollama);
            let fallback = UnloadResult {
                engine,
                model_id: req.model_id,
                success: false,
                method: "unsupported".to_string(),
                message: err.to_string(),
            };
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(serde_json::to_value(fallback).unwrap_or_default()),
            )
        }
    }
}

/// `POST /v1/unify/models/{id}/load`
pub async fn handle_model_load(
    State(state): State<Arc<GatewayState>>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    dispatch_model_load(state, id).await
}

/// `POST /v1/unify/models/{engine}/{id}/load`
pub async fn handle_model_load_with_engine(
    State(state): State<Arc<GatewayState>>,
    Path((engine, id)): Path<(String, String)>,
) -> impl IntoResponse {
    dispatch_model_load(state, format!("{engine}/{id}")).await
}

async fn dispatch_model_load(state: Arc<GatewayState>, model_id: String) -> impl IntoResponse {
    let reg = state.registry.read().await;
    let discovered = reg.discover_all_models().await;
    let Some((engine, upstream_name, port_opt)) = resolve_model_engine(&model_id, &discovered)
    else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({
                "error": { "message": format!("could not resolve engine for model `{model_id}`") }
            })),
        );
    };

    let res = if let Some(p) = port_opt {
        reg.load_by_port(p, &upstream_name).await
    } else {
        reg.load_model(engine, &upstream_name).await
    };

    match res {
        Ok(load_res) => {
            let status = if load_res.success {
                StatusCode::OK
            } else {
                StatusCode::BAD_GATEWAY
            };
            (
                status,
                Json(serde_json::to_value(load_res).unwrap_or_default()),
            )
        }
        Err(err) => {
            let fallback = LoadResult {
                engine,
                model_id,
                success: false,
                method: "unsupported".to_string(),
                message: err.to_string(),
            };
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(serde_json::to_value(fallback).unwrap_or_default()),
            )
        }
    }
}

/// `POST /v1/unify/models/{id}/unload`
pub async fn handle_model_unload(
    State(state): State<Arc<GatewayState>>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    dispatch_model_unload(state, id).await
}

/// `POST /v1/unify/models/{engine}/{id}/unload`
pub async fn handle_model_unload_with_engine(
    State(state): State<Arc<GatewayState>>,
    Path((engine, id)): Path<(String, String)>,
) -> impl IntoResponse {
    dispatch_model_unload(state, format!("{engine}/{id}")).await
}

async fn dispatch_model_unload(state: Arc<GatewayState>, model_id: String) -> impl IntoResponse {
    let reg = state.registry.read().await;
    let discovered = reg.discover_all_models().await;
    let Some((engine, upstream_name, port_opt)) = resolve_model_engine(&model_id, &discovered)
    else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({
                "error": { "message": format!("could not resolve engine for model `{model_id}`") }
            })),
        );
    };

    let res = if let Some(p) = port_opt {
        reg.unload_by_port(p, &upstream_name).await
    } else {
        reg.unload_model(engine, &upstream_name).await
    };

    match res {
        Ok(unload_res) => {
            let status = if unload_res.success {
                StatusCode::OK
            } else {
                StatusCode::BAD_GATEWAY
            };
            (
                status,
                Json(serde_json::to_value(unload_res).unwrap_or_default()),
            )
        }
        Err(err) => {
            let fallback = UnloadResult {
                engine,
                model_id,
                success: false,
                method: "unsupported".to_string(),
                message: err.to_string(),
            };
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(serde_json::to_value(fallback).unwrap_or_default()),
            )
        }
    }
}

/// `POST /v1/unify/discover` — fingerprints local ports to discover AI model engines.
pub async fn handle_discover(
    State(state): State<Arc<GatewayState>>,
    req: Option<Json<DiscoverRequest>>,
) -> Json<serde_json::Value> {
    let ignored_ports = {
        let cfg = state.config.read().await;
        cfg.ignored_ports.clone()
    };
    let ports = req
        .and_then(|Json(r)| r.ports)
        .filter(|p| !p.is_empty())
        .unwrap_or_else(default_discovery_ports);

    let services = discover_local_services(&ports, &ignored_ports).await;
    Json(serde_json::json!({
        "ports_scanned": ports,
        "services": services,
    }))
}

/// `GET /v1/unify/aliases`
pub async fn handle_get_aliases(State(state): State<Arc<GatewayState>>) -> Json<Vec<RouteAlias>> {
    let cfg = state.config.read().await;
    Json(cfg.aliases.clone())
}

/// `PUT /v1/unify/aliases`
pub async fn handle_put_aliases(
    State(state): State<Arc<GatewayState>>,
    Json(aliases): Json<Vec<RouteAlias>>,
) -> impl IntoResponse {
    {
        let mut cfg = state.config.write().await;
        cfg.aliases = aliases.clone();
    }
    if let Err(err) = state.persist_config().await {
        tracing::warn!("failed to persist config after aliases update: {err}");
    }
    (StatusCode::OK, Json(aliases))
}

/// `GET /v1/unify/requests`
pub async fn handle_get_requests(
    State(state): State<Arc<GatewayState>>,
    Query(query): Query<RequestsQuery>,
) -> Json<serde_json::Value> {
    let entries = state.metrics.recent(query.limit);
    Json(serde_json::json!({
        "count": entries.len(),
        "requests": entries,
    }))
}

/// `GET /v1/unify/metrics`
pub async fn handle_get_metrics(State(state): State<Arc<GatewayState>>) -> Json<serde_json::Value> {
    let summary = state.metrics.summary();
    Json(serde_json::to_value(summary).unwrap_or_default())
}

/// `PUT /v1/unify/credentials/{engine_id}` — stores upstream API key via `SecretStore`
/// (macOS Keychain / in-memory store). Never logs the secret value.
pub async fn handle_put_credential(
    State(state): State<Arc<GatewayState>>,
    Path(engine_id): Path<String>,
    Json(req): Json<CredentialUpdateRequest>,
) -> impl IntoResponse {
    let trimmed_id = engine_id.trim();
    if trimmed_id.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": { "message": "engine_id cannot be empty" } })),
        );
    }

    let trimmed_secret = req.api_key.trim();
    let configured = if trimmed_secret.is_empty() {
        if let Err(err) = state.secrets.delete(trimmed_id) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": { "message": err.to_string() } })),
            );
        }
        false
    } else {
        if let Err(err) = state.secrets.set(trimmed_id, trimmed_secret) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": { "message": err.to_string() } })),
            );
        }
        true
    };

    // Rebuild adapter registry so adapters immediately pick up the updated credential.
    state.rebuild_registry().await;
    tracing::info!(
        "updated upstream credential reference for engine `{trimmed_id}` (configured={configured})"
    );

    let resp = CredentialStatusResponse {
        engine_id: trimmed_id.to_string(),
        configured,
    };
    (
        StatusCode::OK,
        Json(serde_json::to_value(resp).unwrap_or_default()),
    )
}

/// `DELETE /v1/unify/credentials/{engine_id}`
pub async fn handle_delete_credential(
    State(state): State<Arc<GatewayState>>,
    Path(engine_id): Path<String>,
) -> impl IntoResponse {
    let trimmed_id = engine_id.trim();
    if let Err(err) = state.secrets.delete(trimmed_id) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": { "message": err.to_string() } })),
        );
    }
    state.rebuild_registry().await;
    let resp = CredentialStatusResponse {
        engine_id: trimmed_id.to_string(),
        configured: false,
    };
    (
        StatusCode::OK,
        Json(serde_json::to_value(resp).unwrap_or_default()),
    )
}

pub async fn handle_get_budget(State(state): State<Arc<GatewayState>>) -> Json<MemoryBudget> {
    let total = collect_memory_snapshot()
        .map(|s| s.total_bytes)
        .unwrap_or(0);
    let cfg = state.config.read().await;
    Json(cfg.memory_budget(total))
}

pub async fn handle_update_budget(
    State(state): State<Arc<GatewayState>>,
    Json(req): Json<BudgetUpdateRequest>,
) -> impl IntoResponse {
    let total = collect_memory_snapshot()
        .map(|s| s.total_bytes)
        .unwrap_or(0);
    let budget = {
        let mut cfg = state.config.write().await;
        if let Some(reserve_gb) = req.reserve_os_gb {
            cfg.reserve_os_gb = reserve_gb.max(0.0);
        }
        if let Some(auto_evict) = req.auto_evict {
            cfg.auto_evict = auto_evict;
        }
        if let Some(mode) = req.auto_evict_mode {
            cfg.auto_evict_mode = mode;
        }
        if let Some(idle_secs) = req.idle_evict_seconds {
            cfg.idle_evict_seconds = idle_secs;
        }
        if let Some(profile) = req.active_profile {
            cfg.active_profile = profile;
        }

        let mut budget = cfg.memory_budget(total);
        if let Some(soft) = req.soft_pressure_threshold {
            budget.soft_pressure_threshold = soft;
        }
        if let Some(crit) = req.critical_pressure_threshold {
            budget.critical_pressure_threshold = crit;
        }
        if let Err(err) = budget.validate() {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": err.to_string() })),
            );
        }
        budget
    };

    if let Err(err) = state.persist_config().await {
        tracing::warn!("failed to persist config after budget update: {err}");
    }

    (
        StatusCode::OK,
        Json(serde_json::to_value(budget).unwrap_or_default()),
    )
}

pub async fn handle_get_profiles(
    State(state): State<Arc<GatewayState>>,
) -> Json<serde_json::Value> {
    let cfg = state.config.read().await;
    Json(serde_json::json!({
        "active_profile": cfg.active_profile,
        "profiles": cfg.profiles,
    }))
}

pub async fn handle_activate_profile(
    State(state): State<Arc<GatewayState>>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    match state.activate_profile(&id).await {
        Ok(res) => (
            StatusCode::OK,
            Json(serde_json::to_value::<ProfileActivateResponse>(res).unwrap_or_default()),
        ),
        Err(msg) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": msg })),
        ),
    }
}

/// `GET /v1/unify/cluster` — returns live aggregated `ClusterSnapshot` (local + online/offline peers).
pub async fn handle_get_cluster(State(state): State<Arc<GatewayState>>) -> Json<ClusterSnapshot> {
    Json(state.cluster.poll_cluster(&state).await)
}

/// `POST /v1/unify/cluster/peers` — adds or updates a `PeerNodeConfig` by `id` and persists config.
pub async fn handle_upsert_peer(
    State(state): State<Arc<GatewayState>>,
    Json(mut peer): Json<PeerNodeConfig>,
) -> impl IntoResponse {
    peer.id = peer.id.trim().to_string();
    peer.base_url = peer.base_url.trim().trim_end_matches('/').to_string();
    if peer.id.is_empty() || peer.base_url.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(
                serde_json::json!({ "error": { "message": "peer `id` and `base_url` are required" } }),
            ),
        );
    }
    if peer.id.eq_ignore_ascii_case("local") {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": { "message": "peer id `local` is reserved" } })),
        );
    }

    let peers = {
        let mut cfg = state.config.write().await;
        if let Some(existing) = cfg
            .peers
            .iter_mut()
            .find(|p| p.id.eq_ignore_ascii_case(&peer.id))
        {
            *existing = peer;
        } else {
            cfg.peers.push(peer);
        }
        cfg.peers.clone()
    };

    state.cluster.invalidate_cache().await;
    if let Err(err) = state.persist_config().await {
        tracing::warn!("failed to persist config after peer upsert: {err}");
    }

    (StatusCode::OK, Json(serde_json::json!({ "peers": peers })))
}

/// `DELETE /v1/unify/cluster/peers/{id}` — removes a configured peer node and persists config.
pub async fn handle_delete_peer(
    State(state): State<Arc<GatewayState>>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let (removed, peers) = {
        let mut cfg = state.config.write().await;
        let before = cfg.peers.len();
        cfg.peers.retain(|p| !p.id.eq_ignore_ascii_case(&id));
        (cfg.peers.len() < before, cfg.peers.clone())
    };

    if !removed {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": { "message": format!("peer `{id}` not found") } })),
        );
    }

    state.cluster.invalidate_cache().await;
    if let Err(err) = state.persist_config().await {
        tracing::warn!("failed to persist config after peer removal: {err}");
    }

    (
        StatusCode::OK,
        Json(serde_json::json!({ "removed": id, "peers": peers })),
    )
}

/// `POST /v1/unify/cluster/peers/{id}/unload` — forwards unload command to remote peer `{id}`.
pub async fn handle_peer_unload(
    State(state): State<Arc<GatewayState>>,
    Path(id): Path<String>,
    Json(req): Json<UnloadRequest>,
) -> impl IntoResponse {
    match state.cluster.unload_on_peer(&state, &id, &req).await {
        Ok((status, body)) => (status, Json(body)),
        Err(msg) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": { "message": msg } })),
        ),
    }
}

/// `GET /v1/unify/workers` — lists managed subprocess workers and their live status/logs.
pub async fn handle_list_workers(
    State(state): State<Arc<GatewayState>>,
) -> Json<serde_json::Value> {
    let configs = {
        let cfg = state.config.read().await;
        cfg.managed_workers.clone()
    };
    let workers = state.supervisor.list(&configs);
    Json(serde_json::json!({
        "count": workers.len(),
        "workers": workers,
    }))
}

/// `POST /v1/unify/workers/{id}/start` — starts a configured (or inline-provided) managed worker.
pub async fn handle_start_worker(
    State(state): State<Arc<GatewayState>>,
    Path(id): Path<String>,
    body: Option<Json<ManagedWorkerConfig>>,
) -> impl IntoResponse {
    let worker_cfg = if let Some(Json(mut inline)) = body {
        if inline.id.trim().is_empty() {
            inline.id = id.clone();
        }
        inline
    } else {
        let cfg = state.config.read().await;
        match cfg
            .managed_workers
            .iter()
            .find(|w| w.id.eq_ignore_ascii_case(&id))
            .cloned()
        {
            Some(found) => found,
            None => {
                return (
                    StatusCode::NOT_FOUND,
                    Json(serde_json::json!({
                        "error": { "message": format!("managed worker `{id}` not found in config") }
                    })),
                );
            }
        }
    };

    match state.supervisor.start(&worker_cfg) {
        Ok(status) => (
            StatusCode::OK,
            Json(serde_json::to_value(status).unwrap_or_default()),
        ),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": { "message": err.to_string() } })),
        ),
    }
}

/// `POST /v1/unify/workers/{id}/stop` — gracefully stops a running managed worker.
pub async fn handle_stop_worker(
    State(state): State<Arc<GatewayState>>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let supervisor = Arc::clone(&state.supervisor);
    let worker_id = id.clone();
    let res = tokio::task::spawn_blocking(move || supervisor.stop(&worker_id)).await;
    match res {
        Ok(Ok(stopped)) => (
            StatusCode::OK,
            Json(serde_json::json!({ "id": id, "stopped": stopped })),
        ),
        Ok(Err(err)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": { "message": err.to_string() } })),
        ),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": { "message": err.to_string() } })),
        ),
    }
}

/// `GET /v1/unify/assets` — scans local disk model weight caches (read-only).
pub async fn handle_get_assets(State(state): State<Arc<GatewayState>>) -> Json<serde_json::Value> {
    let extra_dirs = {
        let cfg = state.config.read().await;
        cfg.asset_scan_dirs.clone()
    };
    let inventory = tokio::task::spawn_blocking(move || scan_model_assets(&extra_dirs))
        .await
        .unwrap_or_default();
    Json(serde_json::to_value(inventory).unwrap_or_default())
}

/// `DELETE /v1/unify/assets` — safely deletes a weight file/dir strictly inside allowed model roots.
pub async fn handle_delete_asset(
    State(state): State<Arc<GatewayState>>,
    Json(req): Json<DeleteAssetRequest>,
) -> impl IntoResponse {
    let raw = req.path.trim();
    if raw.is_empty() || raw.contains('\0') {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": { "message": "invalid asset path" } })),
        );
    }

    let extra_dirs = {
        let cfg = state.config.read().await;
        cfg.asset_scan_dirs.clone()
    };
    let path_str = raw.to_string();
    let res = tokio::task::spawn_blocking(move || {
        let allowed = allowed_asset_root_paths(&extra_dirs);
        delete_model_asset(&PathBuf::from(&path_str), &allowed)
    })
    .await;

    match res {
        Ok(Ok(reclaimed_bytes)) => {
            let out = DeleteAssetResponse {
                path: raw.to_string(),
                reclaimed_bytes,
                deleted: true,
            };
            (
                StatusCode::OK,
                Json(serde_json::to_value(out).unwrap_or_default()),
            )
        }
        Ok(Err(err)) => {
            let msg = err.to_string();
            let status = if msg.contains("outside allowed model roots") {
                StatusCode::FORBIDDEN
            } else if msg.contains("does not exist") {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::BAD_REQUEST
            };
            (
                status,
                Json(serde_json::json!({ "error": { "message": msg } })),
            )
        }
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": { "message": err.to_string() } })),
        ),
    }
}

/// `POST /v1/unify/purge` — Instant Memory Purge: gracefully unloads all non-Pinned resident models
/// locally (and on online peers when `include_peers: true`).
pub async fn handle_purge(
    State(state): State<Arc<GatewayState>>,
    body: Option<Json<PurgeRequest>>,
) -> impl IntoResponse {
    let include_peers = body.map(|Json(r)| r.include_peers).unwrap_or(false);
    let resp = state.purge_memory(include_peers).await;
    (
        StatusCode::OK,
        Json(serde_json::to_value(resp).unwrap_or_default()),
    )
}
