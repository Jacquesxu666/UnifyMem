use crate::metrics::RequestLogEntry;
use crate::{GatewayState, PurgeNodeSummary, UnifyStatusResponse, UnloadRequest};
use axum::{
    body::Body,
    http::{header, HeaderMap, Method, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use bytes::Bytes;
use futures_util::StreamExt;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, RwLock};
use tokio::task::JoinSet;
use unifymem_adapters::EngineHealth;
use unifymem_core::{
    Capability, ClusterSnapshot, NodeRole, PeerNodeConfig, PeerNodeStatus, PeerTransport,
    PinPolicy, PressureLevel, GIB,
};
use unifymem_monitor::{collect_memory_snapshot, now_epoch_ms, MemorySnapshot};

/// HTTP header for explicit cluster node targeting (e.g. `X-UnifyMem-Node: peer-mac` or `local`).
pub const NODE_TARGET_HEADER: &str = "x-unifymem-node";

const DEFAULT_CONNECT_TIMEOUT_MS: u64 = 1500;
const DEFAULT_POLL_TIMEOUT_MS: u64 = 4000;
const DEFAULT_CACHE_TTL_SECS: u64 = 3;

/// Parses explicit node targeting from `X-UnifyMem-Node` header or `peer:<node_id>/<model>` prefix.
/// Returns `(explicit_node, cleaned_model_name)`.
pub fn parse_node_and_model(
    headers: &HeaderMap,
    requested_model: &str,
) -> (Option<String>, String) {
    if let Some(rest) = requested_model.strip_prefix("peer:") {
        if let Some((node_id, inner_model)) = rest.split_once('/') {
            let trimmed_node = node_id.trim();
            let trimmed_model = inner_model.trim();
            if !trimmed_node.is_empty() && !trimmed_model.is_empty() {
                return (Some(trimmed_node.to_string()), trimmed_model.to_string());
            }
        }
    }

    if let Some(hdr_node) = headers
        .get(NODE_TARGET_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return (Some(hdr_node.to_string()), requested_model.to_string());
    }

    (None, requested_model.to_string())
}

/// Manages dual-Mac / multi-Mac cluster peer status polling, short-lived caching,
/// remote request proxying, and remote unload/purge delegation.
pub struct ClusterManager {
    poll_client: reqwest::Client,
    cache_ttl: Duration,
    cache: RwLock<Option<(Instant, ClusterSnapshot)>>,
}

impl Default for ClusterManager {
    fn default() -> Self {
        Self::new()
    }
}

impl ClusterManager {
    pub fn new() -> Self {
        let poll_client = reqwest::Client::builder()
            .connect_timeout(Duration::from_millis(DEFAULT_CONNECT_TIMEOUT_MS))
            .timeout(Duration::from_millis(DEFAULT_POLL_TIMEOUT_MS))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            poll_client,
            cache_ttl: Duration::from_secs(DEFAULT_CACHE_TTL_SECS),
            cache: RwLock::new(None),
        }
    }

    pub fn with_cache_ttl(mut self, ttl: Duration) -> Self {
        self.cache_ttl = ttl;
        self
    }

    pub async fn invalidate_cache(&self) {
        *self.cache.write().await = None;
    }

    /// Returns a recent cached `ClusterSnapshot` if within TTL, otherwise performs a live poll.
    pub async fn cached_or_poll(&self, state: &GatewayState) -> ClusterSnapshot {
        if !self.cache_ttl.is_zero() {
            let guard = self.cache.read().await;
            if let Some((ts, ref snap)) = *guard {
                if ts.elapsed() < self.cache_ttl {
                    return snap.clone();
                }
            }
        }
        self.poll_cluster(state).await
    }

    /// Concurrently builds the local node status and polls all enabled peer nodes via
    /// `GET <peer.base_url>/v1/unify/status` with a strict 2s timeout.
    pub async fn poll_cluster(&self, state: &GatewayState) -> ClusterSnapshot {
        let (local_node, enabled_peers) = {
            let cfg = state.config.read().await;
            let enabled: Vec<(PeerNodeConfig, Option<String>)> = cfg
                .peers
                .iter()
                .filter(|p| p.enabled)
                .map(|p| {
                    let auth = p
                        .api_key_ref
                        .as_deref()
                        .and_then(|acct| state.secrets.get(acct))
                        .map(|s| format!("Bearer {s}"));
                    (p.clone(), auth)
                })
                .collect();
            let gateway_url = format!("http://{}:{}", cfg.bind_host(), cfg.gateway_port);
            let pinned_cfg = cfg.pinned_models.clone();
            drop(cfg);

            let local = build_local_node_status(state, gateway_url, &pinned_cfg).await;
            (local, enabled)
        };

        let mut join_set = JoinSet::new();
        for (idx, (peer, auth)) in enabled_peers.into_iter().enumerate() {
            let client = self.poll_client.clone();
            join_set.spawn(async move {
                let status = poll_single_peer(&client, &peer, auth.as_deref()).await;
                (idx, status)
            });
        }

        let mut indexed = Vec::new();
        while let Some(res) = join_set.join_next().await {
            if let Ok(pair) = res {
                indexed.push(pair);
            }
        }
        indexed.sort_by_key(|(idx, _)| *idx);
        let peers: Vec<PeerNodeStatus> = indexed.into_iter().map(|(_, s)| s).collect();

        let snapshot = ClusterSnapshot::from_nodes(local_node, peers);
        *self.cache.write().await = Some((Instant::now(), snapshot.clone()));
        snapshot
    }

    /// Finds an enabled peer node by ID (case-insensitive) along with its resolved Bearer auth header.
    pub async fn find_peer(
        &self,
        state: &GatewayState,
        peer_id: &str,
    ) -> Option<(PeerNodeConfig, Option<String>)> {
        let cfg = state.config.read().await;
        let peer = cfg
            .peers
            .iter()
            .find(|p| p.enabled && p.id.eq_ignore_ascii_case(peer_id))?
            .clone();
        let auth = peer
            .api_key_ref
            .as_deref()
            .and_then(|acct| state.secrets.get(acct))
            .map(|s| format!("Bearer {s}"));
        Some((peer, auth))
    }

    /// Transparently proxies an OpenAI / multimodal / audio / media HTTP request to a remote peer,
    /// preserving SSE streaming, multipart boundaries, binary responses, and recording metrics.
    #[allow(clippy::too_many_arguments)]
    pub async fn proxy_to_peer(
        &self,
        state: Arc<GatewayState>,
        peer: &PeerNodeConfig,
        auth_header: Option<String>,
        method: Method,
        path: &str,
        content_type: Option<&str>,
        body: Bytes,
        client_ip: &str,
        requested_model: &str,
        upstream_model: &str,
        capability: Capability,
        wants_stream: bool,
    ) -> Response {
        let started = Instant::now();
        let url = format!("{}{path}", peer.base_url.trim_end_matches('/'));
        let mut req = state
            .http
            .request(method, &url)
            .header(NODE_TARGET_HEADER, "local")
            .body(body);
        if let Some(ct) = content_type {
            req = req.header(header::CONTENT_TYPE, ct);
        }
        if let Some(auth) = auth_header {
            req = req.header(header::AUTHORIZATION, auth);
        }

        let resolved_label = format!("peer:{}/{upstream_model}", peer.id);
        let peer_id = peer.id.clone();

        match req.send().await {
            Ok(resp) => {
                let status =
                    StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
                let resp_ct = resp
                    .headers()
                    .get(header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                let is_sse = wants_stream || resp_ct.contains("text/event-stream");

                if is_sse {
                    let ct_header = if resp_ct.is_empty() {
                        "text/event-stream; charset=utf-8".to_string()
                    } else {
                        resp_ct
                    };
                    let (tx, mut rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(32);
                    let st = Arc::clone(&state);
                    let ip = client_ip.to_string();
                    let p_str = path.to_string();
                    let req_m = requested_model.to_string();

                    tokio::spawn(async move {
                        let mut stream = resp.bytes_stream();
                        let mut ttft_ms: Option<u64> = None;
                        let mut total_bytes: u64 = 0;

                        while let Some(item) = stream.next().await {
                            match item {
                                Ok(chunk) => {
                                    if !chunk.is_empty() {
                                        if ttft_ms.is_none() {
                                            ttft_ms = Some(started.elapsed().as_millis() as u64);
                                        }
                                        total_bytes =
                                            total_bytes.saturating_add(chunk.len() as u64);
                                    }
                                    if tx.send(Ok(chunk)).await.is_err() {
                                        break;
                                    }
                                }
                                Err(e) => {
                                    let _ = tx
                                        .send(Err(std::io::Error::new(
                                            std::io::ErrorKind::Other,
                                            e.to_string(),
                                        )))
                                        .await;
                                    break;
                                }
                            }
                        }

                        let mut log = RequestLogEntry::new(&ip, &p_str, &req_m, capability);
                        log.resolved_model = resolved_label;
                        log.node = Some(peer_id);
                        log.status = status.as_u16();
                        log.ttft_ms = ttft_ms;
                        log.duration_ms = started.elapsed().as_millis() as u64;
                        log.bytes = total_bytes;
                        st.metrics.record(log);
                    });

                    let out_stream = futures_util::stream::poll_fn(move |cx| rx.poll_recv(cx));
                    return Response::builder()
                        .status(status)
                        .header(header::CONTENT_TYPE, ct_header)
                        .header(header::CACHE_CONTROL, "no-cache")
                        .header("x-unifymem-routed-node", peer.id.as_str())
                        .body(Body::from_stream(out_stream))
                        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
                }

                let resp_bytes = resp.bytes().await.unwrap_or_default();
                let mut log = RequestLogEntry::new(client_ip, path, requested_model, capability);
                log.resolved_model = resolved_label;
                log.node = Some(peer_id);
                log.status = status.as_u16();
                log.ttft_ms = Some(started.elapsed().as_millis() as u64);
                log.duration_ms = started.elapsed().as_millis() as u64;
                log.bytes = resp_bytes.len() as u64;
                state.metrics.record(log);

                let ct = if resp_ct.is_empty() {
                    "application/json".to_string()
                } else {
                    resp_ct
                };
                Response::builder()
                    .status(status)
                    .header(header::CONTENT_TYPE, ct)
                    .header("x-unifymem-routed-node", peer.id.as_str())
                    .body(Body::from(resp_bytes))
                    .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
            }
            Err(err) => {
                let mut log = RequestLogEntry::new(client_ip, path, requested_model, capability);
                log.resolved_model = resolved_label;
                log.node = Some(peer_id);
                log.status = StatusCode::BAD_GATEWAY.as_u16();
                log.duration_ms = started.elapsed().as_millis() as u64;
                log.error = Some(err.to_string());
                state.metrics.record(log);
                (
                    StatusCode::BAD_GATEWAY,
                    Json(serde_json::json!({
                        "error": {
                            "message": format!("peer `{}` unreachable at {url}: {err}", peer.id)
                        }
                    })),
                )
                    .into_response()
            }
        }
    }

    /// Forwards `POST /v1/unify/unload` to a remote peer node.
    pub async fn unload_on_peer(
        &self,
        state: &GatewayState,
        peer_id: &str,
        req: &UnloadRequest,
    ) -> Result<(StatusCode, serde_json::Value), String> {
        let Some((peer, auth)) = self.find_peer(state, peer_id).await else {
            return Err(format!("peer `{peer_id}` not found or disabled"));
        };
        let url = format!("{}/v1/unify/unload", peer.base_url.trim_end_matches('/'));
        let mut builder = self.poll_client.post(&url).json(req);
        if let Some(a) = auth {
            builder = builder.header(header::AUTHORIZATION, a);
        }
        let resp = builder
            .send()
            .await
            .map_err(|e| format!("failed to contact peer `{peer_id}` at {url}: {e}"))?;
        let status =
            StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
        let body = resp
            .json::<serde_json::Value>()
            .await
            .unwrap_or_else(|_| serde_json::json!({ "ok": status.is_success() }));
        self.invalidate_cache().await;
        Ok((status, body))
    }

    /// Forwards `POST /v1/unify/purge` (with `include_peers: false`) to a remote peer node.
    pub async fn purge_on_peer(
        &self,
        state: &GatewayState,
        peer: &PeerNodeConfig,
    ) -> PurgeNodeSummary {
        let auth = peer
            .api_key_ref
            .as_deref()
            .and_then(|acct| state.secrets.get(acct))
            .map(|s| format!("Bearer {s}"));
        let url = format!("{}/v1/unify/purge", peer.base_url.trim_end_matches('/'));
        let mut builder = self
            .poll_client
            .post(&url)
            .json(&serde_json::json!({ "include_peers": false }));
        if let Some(a) = auth {
            builder = builder.header(header::AUTHORIZATION, a);
        }
        match builder.send().await {
            Ok(resp) if resp.status().is_success() => {
                let val = resp.json::<serde_json::Value>().await.unwrap_or_default();
                let unloaded = val
                    .get("unloaded_local")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_str().map(ToString::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                let freed = val
                    .get("estimated_freed_bytes")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                PurgeNodeSummary {
                    node_id: peer.id.clone(),
                    ok: true,
                    unloaded,
                    estimated_freed_bytes: freed,
                    error: None,
                }
            }
            Ok(resp) => PurgeNodeSummary {
                node_id: peer.id.clone(),
                ok: false,
                unloaded: Vec::new(),
                estimated_freed_bytes: 0,
                error: Some(format!("HTTP {}", resp.status())),
            },
            Err(err) => PurgeNodeSummary {
                node_id: peer.id.clone(),
                ok: false,
                unloaded: Vec::new(),
                estimated_freed_bytes: 0,
                error: Some(err.to_string()),
            },
        }
    }
}

async fn build_local_node_status(
    state: &GatewayState,
    gateway_url: String,
    pinned_cfg: &[String],
) -> PeerNodeStatus {
    let memory = state
        .orchestrator
        .memory_snapshot()
        .or_else(|| collect_memory_snapshot().ok())
        .unwrap_or_else(empty_memory_snapshot);

    let engines = {
        let reg = state.registry.read().await;
        reg.probe_all().await
    };
    let overrides = state.pin_overrides.read().await.clone();
    let last_used = state.last_used_map.read().await.clone();

    let mut models = Vec::new();
    let mut online_engines = 0usize;
    for eng in engines {
        if eng.health != EngineHealth::Offline {
            online_engines += 1;
        }
        for mut m in eng.models {
            let slash_id = format!("{}/{}", m.engine.as_str(), m.name);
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
            models.push(m);
        }
    }

    let loaded_model_count = models.iter().filter(|m| m.is_resident()).count();
    let total_gb = memory.total_bytes / GIB;
    let local_name = std::env::var("HOSTNAME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("Local ({total_gb}G Primary)"));

    PeerNodeStatus {
        id: "local".to_string(),
        name: local_name,
        base_url: gateway_url,
        role: NodeRole::Primary,
        transport: PeerTransport::Custom,
        online: true,
        latency_ms: Some(0),
        chip: if total_gb > 0 {
            Some(format!("Apple Silicon · {total_gb} GB Unified"))
        } else {
            Some("Apple Silicon Unified Memory".to_string())
        },
        total_bytes: memory.total_bytes,
        used_bytes: memory.used_bytes,
        free_bytes: memory.total_bytes.saturating_sub(memory.used_bytes),
        pressure_level: memory.pressure_level,
        engine_count: online_engines,
        loaded_model_count,
        models,
        error: None,
    }
}

async fn poll_single_peer(
    client: &reqwest::Client,
    peer: &PeerNodeConfig,
    auth: Option<&str>,
) -> PeerNodeStatus {
    let url = format!("{}/v1/unify/status", peer.base_url.trim_end_matches('/'));
    let started = Instant::now();
    let mut req = client.get(&url);
    if let Some(a) = auth {
        req = req.header(header::AUTHORIZATION, a);
    }

    match req.send().await {
        Ok(resp) if resp.status().is_success() => {
            let latency_ms = started.elapsed().as_millis() as u64;
            match resp.json::<UnifyStatusResponse>().await {
                Ok(status) => {
                    let total_gb = status.memory.total_bytes / GIB;
                    let engine_count = status
                        .engines
                        .iter()
                        .filter(|e| e.health != EngineHealth::Offline)
                        .count();
                    let loaded_model_count =
                        status.models.iter().filter(|m| m.is_resident()).count();
                    let free_bytes = status
                        .memory
                        .total_bytes
                        .saturating_sub(status.memory.used_bytes);
                    PeerNodeStatus {
                        id: peer.id.clone(),
                        name: peer.name.clone(),
                        base_url: peer.base_url.clone(),
                        role: peer.role,
                        transport: peer.transport,
                        online: true,
                        latency_ms: Some(latency_ms),
                        chip: if total_gb > 0 {
                            Some(format!("Apple Silicon · {total_gb} GB Unified"))
                        } else {
                            None
                        },
                        total_bytes: status.memory.total_bytes,
                        used_bytes: status.memory.used_bytes,
                        free_bytes,
                        pressure_level: status.memory.pressure_level,
                        engine_count,
                        loaded_model_count,
                        models: status.models,
                        error: None,
                    }
                }
                Err(err) => offline_peer_status(peer, format!("status decode error: {err}")),
            }
        }
        Ok(resp) => offline_peer_status(peer, format!("HTTP {}", resp.status())),
        Err(err) => offline_peer_status(peer, err.to_string()),
    }
}

fn offline_peer_status(peer: &PeerNodeConfig, err: String) -> PeerNodeStatus {
    PeerNodeStatus {
        id: peer.id.clone(),
        name: peer.name.clone(),
        base_url: peer.base_url.clone(),
        role: peer.role,
        transport: peer.transport,
        online: false,
        latency_ms: None,
        chip: None,
        total_bytes: 0,
        used_bytes: 0,
        free_bytes: 0,
        pressure_level: PressureLevel::Normal,
        engine_count: 0,
        loaded_model_count: 0,
        models: Vec::new(),
        error: Some(err),
    }
}

fn empty_memory_snapshot() -> MemorySnapshot {
    MemorySnapshot {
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
        page_size_bytes: 16384,
        platform: std::env::consts::OS.to_string(),
    }
}
