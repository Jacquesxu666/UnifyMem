pub mod audio;
pub mod media;
pub mod memory;
pub mod openai;
pub mod unify;

use crate::cluster::parse_node_and_model;
use crate::metrics::RequestLogEntry;
use crate::orchestrator::{RouteError, Target};
use crate::GatewayState;
use axum::{
    body::Body,
    http::{header, HeaderMap, Method, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use bytes::Bytes;
use futures_util::StreamExt;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::mpsc;
use unifymem_core::{select_best_node, Capability};
use unifymem_monitor::now_epoch_ms;

/// Extracts client IP from forwarding headers, defaulting to `127.0.0.1`.
pub fn extract_client_ip(headers: &HeaderMap) -> String {
    if let Some(xff) = headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return xff.to_string();
    }
    if let Some(real_ip) = headers
        .get("x-real-ip")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return real_ip.to_string();
    }
    "127.0.0.1".to_string()
}

/// Raw HTTP passthrough preserving exact request body bytes, `Content-Type` (including multipart
/// boundaries), and upstream response binary/SSE body + `Content-Type`.
/// Automatically injects upstream `Authorization` header from `target.auth_header`.
pub async fn proxy_raw(
    state: &GatewayState,
    target: &Target,
    method: Method,
    upstream_path: &str,
    content_type: Option<&str>,
    body: Bytes,
) -> Result<reqwest::Response, reqwest::Error> {
    let url = format!("{}{upstream_path}", target.endpoint.trim_end_matches('/'));
    let mut req = state.http.request(method, &url).body(body);
    if let Some(ct) = content_type {
        req = req.header(header::CONTENT_TYPE, ct);
    }
    if let Some(ref auth) = target.auth_header {
        req = req.header(header::AUTHORIZATION, auth);
    }
    req.send().await
}

/// Full orchestrated JSON proxy with alias/capability resolution, memory admission,
/// single-flight cold-start loading (with SSE keepalive comments for streaming),
/// candidate fallback on 5xx/transport error, circuit breaker, and metrics recording.
pub async fn proxy_orchestrated_json(
    state: Arc<GatewayState>,
    headers: &HeaderMap,
    path: &str,
    capability: Capability,
    mut payload: serde_json::Value,
    default_model_alias: Option<&str>,
) -> Response {
    let client_ip = extract_client_ip(headers);
    let req_start = Instant::now();

    let requested_model = match payload
        .get("model")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(m) => m.to_string(),
        None => match default_model_alias {
            Some(alias) => alias.to_string(),
            None => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({
                        "error": { "message": "missing required `model` field" }
                    })),
                )
                    .into_response();
            }
        },
    };

    let wants_stream = payload
        .get("stream")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    // Cluster-aware routing: inspect `X-UnifyMem-Node` header or `peer:<node_id>/<model>` prefix.
    let (explicit_node, clean_model) = parse_node_and_model(headers, &requested_model);
    let force_local = explicit_node
        .as_deref()
        .map(|n| n.eq_ignore_ascii_case("local"))
        .unwrap_or(false);

    if let Some(ref target_node) = explicit_node {
        if !force_local {
            let Some((peer, auth)) = state.cluster.find_peer(&state, target_node).await else {
                return (
                    StatusCode::NOT_FOUND,
                    Json(serde_json::json!({
                        "error": { "message": format!("cluster peer `{target_node}` not found or disabled") }
                    })),
                )
                    .into_response();
            };
            if let Some(obj) = payload.as_object_mut() {
                obj.insert(
                    "model".to_string(),
                    serde_json::Value::String(clean_model.clone()),
                );
            }
            let body_bytes = match serde_json::to_vec(&payload) {
                Ok(v) => Bytes::from(v),
                Err(e) => {
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(serde_json::json!({ "error": { "message": e.to_string() } })),
                    )
                        .into_response();
                }
            };
            return state
                .cluster
                .proxy_to_peer(
                    Arc::clone(&state),
                    &peer,
                    auth,
                    Method::POST,
                    path,
                    Some("application/json"),
                    body_bytes,
                    &client_ip,
                    &requested_model,
                    &clean_model,
                    capability,
                    wants_stream,
                )
                .await;
        }
    }

    let plan = match state
        .orchestrator
        .resolve_candidates(&state, &clean_model, capability)
        .await
    {
        Ok(p) => p,
        Err(err) => {
            // If local cannot resolve and peers exist (and caller didn't pin `local`),
            // check cluster placement via `select_best_node()`.
            if !force_local {
                if let Some(resp) = try_peer_offload_json(
                    Arc::clone(&state),
                    path,
                    &payload,
                    &client_ip,
                    &requested_model,
                    &clean_model,
                    capability,
                    0,
                    wants_stream,
                )
                .await
                {
                    return resp;
                }
            }
            let mut log = RequestLogEntry::new(&client_ip, path, &requested_model, capability);
            log.status = err.status_code().as_u16();
            log.duration_ms = req_start.elapsed().as_millis() as u64;
            log.error = Some(err.to_string());
            state.metrics.record(log);
            return err.into_http_response();
        }
    };

    let max_attempts = if plan.fallback_on_error {
        plan.candidates.len()
    } else {
        1
    };

    let mut last_error_response: Option<Response> = None;

    for (idx, target) in plan.candidates.iter().take(max_attempts).enumerate() {
        let is_last = idx + 1 >= max_attempts;

        // 1. Memory admission before cold-starting an unloaded model.
        if let Err(err) = state.orchestrator.admit(&state, target).await {
            if !is_last && matches!(err, RouteError::InsufficientMemory { .. }) {
                last_error_response = Some(err.into_http_response());
                continue;
            }
            // If local lacks memory and peers are enabled, try offloading to a peer with headroom.
            if !force_local && matches!(err, RouteError::InsufficientMemory { .. }) {
                if let Some(resp) = try_peer_offload_json(
                    Arc::clone(&state),
                    path,
                    &payload,
                    &client_ip,
                    &requested_model,
                    &clean_model,
                    capability,
                    target.est_load_bytes,
                    wants_stream,
                )
                .await
                {
                    return resp;
                }
            }
            let mut log = RequestLogEntry::new(&client_ip, path, &requested_model, capability);
            log.alias = target.alias_used.clone();
            log.resolved_model = target.canonical_id.clone();
            log.engine = Some(target.engine);
            log.status = err.status_code().as_u16();
            log.duration_ms = req_start.elapsed().as_millis() as u64;
            log.error = Some(err.to_string());
            state.metrics.record(log);
            return err.into_http_response();
        }

        // Update last_used timestamp for LRU eviction tracking.
        {
            let now = now_epoch_ms();
            let mut last_used = state.last_used_map.write().await;
            last_used.insert(requested_model.clone(), now);
            last_used.insert(target.canonical_id.clone(), now);
        }

        // Rewrite `model` field to upstream model name.
        if let Some(obj) = payload.as_object_mut() {
            obj.insert(
                "model".to_string(),
                serde_json::Value::String(target.upstream_model.clone()),
            );
        }

        // 2. Streaming cold-start path: commit SSE headers early and stream keepalive comments
        //    every 2s while `ensure_loaded()` runs, then stream upstream SSE bytes.
        if wants_stream && !target.currently_resident && target.known_in_discovery {
            let body_bytes = match serde_json::to_vec(&payload) {
                Ok(v) => Bytes::from(v),
                Err(e) => {
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(serde_json::json!({ "error": { "message": e.to_string() } })),
                    )
                        .into_response();
                }
            };
            return stream_with_cold_start_keepalive(
                Arc::clone(&state),
                target.clone(),
                client_ip,
                path.to_string(),
                capability,
                body_bytes,
                req_start,
            );
        }

        // 3. Acquire per-model concurrency permit and ensure loaded (single-flight).
        let _permit = state
            .orchestrator
            .acquire_model_permit(&target.canonical_id)
            .await;

        let cold_start_ms = match state.orchestrator.ensure_loaded(&state, target, None).await {
            Ok(ms) => ms,
            Err(err) => {
                state
                    .orchestrator
                    .circuit_breaker
                    .record_failure(&target.endpoint);
                if !is_last {
                    last_error_response = Some(err.into_http_response());
                    continue;
                }
                let mut log = RequestLogEntry::new(&client_ip, path, &requested_model, capability);
                log.alias = target.alias_used.clone();
                log.resolved_model = target.canonical_id.clone();
                log.engine = Some(target.engine);
                log.status = err.status_code().as_u16();
                log.duration_ms = req_start.elapsed().as_millis() as u64;
                log.error = Some(err.to_string());
                state.metrics.record(log);
                return err.into_http_response();
            }
        };

        let body_bytes = match serde_json::to_vec(&payload) {
            Ok(v) => Bytes::from(v),
            Err(e) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": { "message": e.to_string() } })),
                )
                    .into_response();
            }
        };

        let upstream_send_start = Instant::now();
        match proxy_raw(
            &state,
            target,
            Method::POST,
            path,
            Some("application/json"),
            body_bytes,
        )
        .await
        {
            Ok(resp) => {
                let status =
                    StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);

                // Trigger circuit breaker & optional fallback on upstream 5xx.
                if status.is_server_error() {
                    state
                        .orchestrator
                        .circuit_breaker
                        .record_failure(&target.endpoint);
                    if !is_last {
                        let err_bytes = resp.bytes().await.unwrap_or_default();
                        last_error_response = Some(
                            Response::builder()
                                .status(status)
                                .header(header::CONTENT_TYPE, "application/json")
                                .body(Body::from(err_bytes))
                                .unwrap_or_else(|_| status.into_response()),
                        );
                        continue;
                    }
                } else {
                    state
                        .orchestrator
                        .circuit_breaker
                        .record_success(&target.endpoint);
                }

                let content_type = resp
                    .headers()
                    .get(header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                let is_sse = wants_stream || content_type.contains("text/event-stream");

                if is_sse {
                    return wrap_sse_metered_response(
                        Arc::clone(&state),
                        resp,
                        status,
                        content_type,
                        target.clone(),
                        client_ip,
                        path.to_string(),
                        capability,
                        cold_start_ms,
                        req_start,
                        upstream_send_start,
                    );
                }

                // Non-streaming response: preserve raw bytes & content type, extract token metrics if JSON.
                let resp_bytes = resp.bytes().await.unwrap_or_default();
                let elapsed_ms = req_start.elapsed().as_millis() as u64;
                let infer_secs = upstream_send_start.elapsed().as_secs_f64();
                let output_tokens = extract_completion_tokens(&resp_bytes);
                let tok_per_sec = output_tokens
                    .filter(|&t| t > 0 && infer_secs > 0.001)
                    .map(|t| t as f64 / infer_secs);

                let mut log = RequestLogEntry::new(&client_ip, path, &requested_model, capability);
                log.alias = target.alias_used.clone();
                log.resolved_model = target.canonical_id.clone();
                log.engine = Some(target.engine);
                log.status = status.as_u16();
                log.cold_start_ms = cold_start_ms;
                log.ttft_ms = Some(upstream_send_start.elapsed().as_millis() as u64);
                log.duration_ms = elapsed_ms;
                log.output_tokens = output_tokens;
                log.tok_per_sec = tok_per_sec;
                log.bytes = resp_bytes.len() as u64;
                state.metrics.record(log);

                let ct = if content_type.is_empty() {
                    "application/json".to_string()
                } else {
                    content_type
                };
                return Response::builder()
                    .status(status)
                    .header(header::CONTENT_TYPE, ct)
                    .body(Body::from(resp_bytes))
                    .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
            }
            Err(err) => {
                state
                    .orchestrator
                    .circuit_breaker
                    .record_failure(&target.endpoint);
                let err_resp = (
                    StatusCode::BAD_GATEWAY,
                    Json(serde_json::json!({
                        "error": {
                            "message": format!(
                                "upstream engine `{}` unreachable at {}: {err}",
                                target.engine, target.endpoint
                            )
                        }
                    })),
                )
                    .into_response();
                if !is_last {
                    last_error_response = Some(err_resp);
                    continue;
                }
                let mut log = RequestLogEntry::new(&client_ip, path, &requested_model, capability);
                log.alias = target.alias_used.clone();
                log.resolved_model = target.canonical_id.clone();
                log.engine = Some(target.engine);
                log.status = StatusCode::BAD_GATEWAY.as_u16();
                log.cold_start_ms = cold_start_ms;
                log.duration_ms = req_start.elapsed().as_millis() as u64;
                log.error = Some(err.to_string());
                state.metrics.record(log);
                return err_resp;
            }
        }
    }

    last_error_response.unwrap_or_else(|| {
        (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": { "message": "all upstream candidates failed" } })),
        )
            .into_response()
    })
}

fn stream_with_cold_start_keepalive(
    state: Arc<GatewayState>,
    target: Target,
    client_ip: String,
    path: String,
    capability: Capability,
    body_bytes: Bytes,
    req_start: Instant,
) -> Response {
    let (tx, mut rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(32);

    tokio::spawn(async move {
        let _permit = state
            .orchestrator
            .acquire_model_permit(&target.canonical_id)
            .await;

        let (ka_tx, mut ka_rx) = mpsc::unbounded_channel::<String>();
        let tx_ka = tx.clone();
        let ka_forwarder = tokio::spawn(async move {
            while let Some(comment) = ka_rx.recv().await {
                if tx_ka.send(Ok(Bytes::from(comment))).await.is_err() {
                    break;
                }
            }
        });

        let load_res = state
            .orchestrator
            .ensure_loaded(&state, &target, Some(ka_tx))
            .await;
        let _ = ka_forwarder.await;

        let cold_start_ms = match load_res {
            Ok(ms) => ms,
            Err(err) => {
                state
                    .orchestrator
                    .circuit_breaker
                    .record_failure(&target.endpoint);
                let payload = serde_json::json!({
                    "error": { "message": err.to_string() }
                });
                let _ = tx
                    .send(Ok(Bytes::from(format!("data: {payload}\n\n"))))
                    .await;
                let mut log =
                    RequestLogEntry::new(&client_ip, &path, &target.requested, capability);
                log.alias = target.alias_used.clone();
                log.resolved_model = target.canonical_id.clone();
                log.engine = Some(target.engine);
                log.status = err.status_code().as_u16();
                log.duration_ms = req_start.elapsed().as_millis() as u64;
                log.error = Some(err.to_string());
                state.metrics.record(log);
                return;
            }
        };

        let upstream_send_start = Instant::now();
        match proxy_raw(
            &state,
            &target,
            Method::POST,
            &path,
            Some("application/json"),
            body_bytes,
        )
        .await
        {
            Ok(resp) => {
                let status = resp.status().as_u16();
                if status >= 500 {
                    state
                        .orchestrator
                        .circuit_breaker
                        .record_failure(&target.endpoint);
                } else {
                    state
                        .orchestrator
                        .circuit_breaker
                        .record_success(&target.endpoint);
                }
                let mut stream = resp.bytes_stream();
                let mut ttft_ms: Option<u64> = None;
                let mut first_token_at: Option<Instant> = None;
                let mut total_bytes: u64 = 0;
                let mut token_chunks: u64 = 0;

                while let Some(item) = stream.next().await {
                    match item {
                        Ok(chunk) => {
                            if !chunk.is_empty() {
                                if ttft_ms.is_none() {
                                    ttft_ms =
                                        Some(upstream_send_start.elapsed().as_millis() as u64);
                                    first_token_at = Some(Instant::now());
                                }
                                total_bytes = total_bytes.saturating_add(chunk.len() as u64);
                                token_chunks =
                                    token_chunks.saturating_add(count_sse_data_chunks(&chunk));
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

                let gen_secs = first_token_at
                    .map(|t| t.elapsed().as_secs_f64())
                    .unwrap_or(0.0);
                let tok_per_sec = if token_chunks > 0 && gen_secs > 0.001 {
                    Some(token_chunks as f64 / gen_secs)
                } else {
                    None
                };
                let mut log =
                    RequestLogEntry::new(&client_ip, &path, &target.requested, capability);
                log.alias = target.alias_used.clone();
                log.resolved_model = target.canonical_id.clone();
                log.engine = Some(target.engine);
                log.status = status;
                log.cold_start_ms = cold_start_ms;
                log.ttft_ms = ttft_ms;
                log.duration_ms = req_start.elapsed().as_millis() as u64;
                log.output_tokens = if token_chunks > 0 {
                    Some(token_chunks)
                } else {
                    None
                };
                log.tok_per_sec = tok_per_sec;
                log.bytes = total_bytes;
                state.metrics.record(log);
            }
            Err(err) => {
                state
                    .orchestrator
                    .circuit_breaker
                    .record_failure(&target.endpoint);
                let payload = serde_json::json!({
                    "error": { "message": format!("upstream unreachable: {err}") }
                });
                let _ = tx
                    .send(Ok(Bytes::from(format!("data: {payload}\n\n"))))
                    .await;
                let mut log =
                    RequestLogEntry::new(&client_ip, &path, &target.requested, capability);
                log.alias = target.alias_used.clone();
                log.resolved_model = target.canonical_id.clone();
                log.engine = Some(target.engine);
                log.status = StatusCode::BAD_GATEWAY.as_u16();
                log.cold_start_ms = cold_start_ms;
                log.duration_ms = req_start.elapsed().as_millis() as u64;
                log.error = Some(err.to_string());
                state.metrics.record(log);
            }
        }
    });

    let out_stream = futures_util::stream::poll_fn(move |cx| rx.poll_recv(cx));
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/event-stream; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-cache")
        .body(Body::from_stream(out_stream))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

#[allow(clippy::too_many_arguments)]
fn wrap_sse_metered_response(
    state: Arc<GatewayState>,
    resp: reqwest::Response,
    status: StatusCode,
    content_type: String,
    target: Target,
    client_ip: String,
    path: String,
    capability: Capability,
    cold_start_ms: u64,
    req_start: Instant,
    upstream_send_start: Instant,
) -> Response {
    let ct_header = if content_type.is_empty() {
        "text/event-stream; charset=utf-8".to_string()
    } else {
        content_type
    };
    let (tx, mut rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(32);

    tokio::spawn(async move {
        let mut stream = resp.bytes_stream();
        let mut ttft_ms: Option<u64> = None;
        let mut first_token_at: Option<Instant> = None;
        let mut total_bytes: u64 = 0;
        let mut token_chunks: u64 = 0;

        while let Some(item) = stream.next().await {
            match item {
                Ok(chunk) => {
                    if !chunk.is_empty() {
                        if ttft_ms.is_none() {
                            ttft_ms = Some(upstream_send_start.elapsed().as_millis() as u64);
                            first_token_at = Some(Instant::now());
                        }
                        total_bytes = total_bytes.saturating_add(chunk.len() as u64);
                        token_chunks = token_chunks.saturating_add(count_sse_data_chunks(&chunk));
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

        let gen_secs = first_token_at
            .map(|t| t.elapsed().as_secs_f64())
            .unwrap_or(0.0);
        let tok_per_sec = if token_chunks > 0 && gen_secs > 0.001 {
            Some(token_chunks as f64 / gen_secs)
        } else {
            None
        };
        let mut log = RequestLogEntry::new(&client_ip, &path, &target.requested, capability);
        log.alias = target.alias_used.clone();
        log.resolved_model = target.canonical_id.clone();
        log.engine = Some(target.engine);
        log.status = status.as_u16();
        log.cold_start_ms = cold_start_ms;
        log.ttft_ms = ttft_ms;
        log.duration_ms = req_start.elapsed().as_millis() as u64;
        log.output_tokens = if token_chunks > 0 {
            Some(token_chunks)
        } else {
            None
        };
        log.tok_per_sec = tok_per_sec;
        log.bytes = total_bytes;
        state.metrics.record(log);
    });

    let out_stream = futures_util::stream::poll_fn(move |cx| rx.poll_recv(cx));
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, ct_header)
        .header(header::CACHE_CONTROL, "no-cache")
        .body(Body::from_stream(out_stream))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn count_sse_data_chunks(chunk: &[u8]) -> u64 {
    let Ok(text) = std::str::from_utf8(chunk) else {
        return 0;
    };
    text.lines()
        .filter(|l| {
            let trimmed = l.trim();
            trimmed.starts_with("data:") && !trimmed.contains("[DONE]")
        })
        .count() as u64
}

fn extract_completion_tokens(bytes: &[u8]) -> Option<u64> {
    let val: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    val.get("usage").and_then(|u| {
        u.get("completion_tokens")
            .or_else(|| u.get("output_tokens"))
            .and_then(|v| v.as_u64())
    })
}

/// Attempts to place a JSON request on an online remote peer via `select_best_node()`.
/// Returns `None` if no peers are enabled or no online peer wins placement.
#[allow(clippy::too_many_arguments)]
async fn try_peer_offload_json(
    state: Arc<GatewayState>,
    path: &str,
    payload: &serde_json::Value,
    client_ip: &str,
    requested_model: &str,
    clean_model: &str,
    capability: Capability,
    est_bytes: u64,
    wants_stream: bool,
) -> Option<Response> {
    let has_enabled_peers = {
        let cfg = state.config.read().await;
        cfg.peers.iter().any(|p| p.enabled)
    };
    if !has_enabled_peers {
        return None;
    }

    let snapshot = state.cluster.cached_or_poll(&state).await;
    let online_peers: Vec<_> = snapshot.peers.iter().filter(|p| p.online).collect();
    if online_peers.is_empty() {
        return None;
    }

    // Score only across the snapshot; if local was the fallback reason, also check if any online peer
    // actually hosts the requested model or capability.
    let decision = select_best_node(
        &snapshot,
        Some(capability),
        est_bytes,
        Some(clean_model),
        None,
    )?;

    let chosen_peer_id = if !decision.is_local {
        decision.node_id
    } else {
        // Local couldn't fulfill the request (NotFound or InsufficientMemory), so pick the highest-scoring
        // online peer that has the model or capability.
        let mut peer_only_snap = snapshot.clone();
        peer_only_snap.local_node.online = false;
        let peer_decision = select_best_node(
            &peer_only_snap,
            Some(capability),
            est_bytes,
            Some(clean_model),
            None,
        )?;
        let peer_node = online_peers
            .iter()
            .find(|p| p.id == peer_decision.node_id)?;
        let has_match = peer_node.models.iter().any(|m| {
            let slash = format!("{}/{}", m.engine.as_str(), m.name);
            m.name.eq_ignore_ascii_case(clean_model)
                || m.id.eq_ignore_ascii_case(clean_model)
                || slash.eq_ignore_ascii_case(clean_model)
                || m.has_capability(capability)
        });
        if !has_match {
            return None;
        }
        peer_decision.node_id
    };

    let (peer, auth) = state.cluster.find_peer(&state, &chosen_peer_id).await?;
    let mut forwarded = payload.clone();
    if let Some(obj) = forwarded.as_object_mut() {
        obj.insert(
            "model".to_string(),
            serde_json::Value::String(clean_model.to_string()),
        );
    }
    let body_bytes = Bytes::from(serde_json::to_vec(&forwarded).ok()?);
    Some(
        state
            .cluster
            .proxy_to_peer(
                Arc::clone(&state),
                &peer,
                auth,
                Method::POST,
                path,
                Some("application/json"),
                body_bytes,
                client_ip,
                requested_model,
                clean_model,
                capability,
                wants_stream,
            )
            .await,
    )
}
