use crate::cluster::parse_node_and_model;
use crate::metrics::RequestLogEntry;
use crate::routes::{extract_client_ip, proxy_raw};
use crate::GatewayState;
use axum::{
    body::Body,
    extract::State,
    http::{header, HeaderMap, Method, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use bytes::Bytes;
use std::sync::Arc;
use std::time::Instant;
use unifymem_adapters::WhisperServerAdapter;
use unifymem_core::{Capability, EngineKind};
use unifymem_monitor::now_epoch_ms;

/// `POST /v1/audio/transcriptions`
/// Raw multipart passthrough preserving exact `Content-Type` (including boundary).
/// Routes via `Capability::Stt` (e.g. oMLX) and falls back to `whisper-server` when primary fails
/// or no STT model is configured/online.
pub async fn handle_audio_transcriptions(
    State(state): State<Arc<GatewayState>>,
    headers: HeaderMap,
    raw_body: Bytes,
) -> Response {
    let client_ip = extract_client_ip(&headers);
    let started = Instant::now();
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(ToString::to_string);

    let extracted_model = content_type
        .as_deref()
        .and_then(|ct| extract_multipart_text_field(&raw_body, ct, "model"))
        .unwrap_or_else(|| "stt".to_string());

    let (explicit_node, clean_model) = parse_node_and_model(&headers, &extracted_model);
    if let Some(ref target_node) = explicit_node {
        if !target_node.eq_ignore_ascii_case("local") {
            let Some((peer, auth)) = state.cluster.find_peer(&state, target_node).await else {
                return (
                    StatusCode::NOT_FOUND,
                    Json(serde_json::json!({
                        "error": { "message": format!("cluster peer `{target_node}` not found or disabled") }
                    })),
                )
                    .into_response();
            };
            return state
                .cluster
                .proxy_to_peer(
                    Arc::clone(&state),
                    &peer,
                    auth,
                    Method::POST,
                    "/v1/audio/transcriptions",
                    content_type.as_deref(),
                    raw_body,
                    &client_ip,
                    &extracted_model,
                    &clean_model,
                    Capability::Stt,
                    false,
                )
                .await;
        }
    }

    // 1. Try orchestrated STT candidates (oMLX, etc.) via raw multipart passthrough.
    if let Ok(plan) = state
        .orchestrator
        .resolve_candidates(&state, &clean_model, Capability::Stt)
        .await
    {
        for target in &plan.candidates {
            if target.engine == EngineKind::WhisperServer {
                // Handled cleanly via WhisperServerAdapter below (posts to /inference).
                continue;
            }

            if let Err(err) = state.orchestrator.admit(&state, target).await {
                if !plan.fallback_on_error {
                    return err.into_http_response();
                }
                continue;
            }

            let _permit = state
                .orchestrator
                .acquire_model_permit(&target.canonical_id)
                .await;
            let cold_start_ms = match state.orchestrator.ensure_loaded(&state, target, None).await {
                Ok(ms) => ms,
                Err(_) if plan.fallback_on_error => {
                    state
                        .orchestrator
                        .circuit_breaker
                        .record_failure(&target.endpoint);
                    continue;
                }
                Err(err) => return err.into_http_response(),
            };

            {
                let mut last_used = state.last_used_map.write().await;
                last_used.insert(target.canonical_id.clone(), now_epoch_ms());
            }

            match proxy_raw(
                &state,
                target,
                Method::POST,
                "/v1/audio/transcriptions",
                content_type.as_deref(),
                raw_body.clone(),
            )
            .await
            {
                Ok(resp) => {
                    let status = StatusCode::from_u16(resp.status().as_u16())
                        .unwrap_or(StatusCode::BAD_GATEWAY);
                    if status.is_server_error() {
                        state
                            .orchestrator
                            .circuit_breaker
                            .record_failure(&target.endpoint);
                        if plan.fallback_on_error {
                            continue;
                        }
                    } else {
                        state
                            .orchestrator
                            .circuit_breaker
                            .record_success(&target.endpoint);
                    }

                    let resp_ct = resp
                        .headers()
                        .get(header::CONTENT_TYPE)
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("application/json")
                        .to_string();
                    let resp_bytes = resp.bytes().await.unwrap_or_default();

                    let mut log = RequestLogEntry::new(
                        &client_ip,
                        "/v1/audio/transcriptions",
                        &extracted_model,
                        Capability::Stt,
                    );
                    log.alias = target.alias_used.clone();
                    log.resolved_model = target.canonical_id.clone();
                    log.engine = Some(target.engine);
                    log.status = status.as_u16();
                    log.cold_start_ms = cold_start_ms;
                    log.duration_ms = started.elapsed().as_millis() as u64;
                    log.bytes = resp_bytes.len() as u64;
                    state.metrics.record(log);

                    return Response::builder()
                        .status(status)
                        .header(header::CONTENT_TYPE, resp_ct)
                        .body(Body::from(resp_bytes))
                        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
                }
                Err(_) => {
                    state
                        .orchestrator
                        .circuit_breaker
                        .record_failure(&target.endpoint);
                    if plan.fallback_on_error {
                        continue;
                    }
                }
            }
        }
    }

    // 2. Fallback to WhisperServerAdapter (`/inference`).
    let (whisper_url, whisper_model_path) = {
        let reg = state.registry.read().await;
        let url = reg
            .endpoint_for(EngineKind::WhisperServer)
            .unwrap_or_else(|| "http://127.0.0.1:8083".to_string());
        let cfg = state.config.read().await;
        (url, cfg.whisper_model_path.clone())
    };

    let (audio_bytes, filename) = content_type
        .as_deref()
        .and_then(|ct| extract_multipart_file_field(&raw_body, ct, "file"))
        .unwrap_or_else(|| (raw_body.to_vec(), "audio.wav".to_string()));

    let adapter = WhisperServerAdapter::new(&whisper_url, whisper_model_path);
    match adapter.transcribe_audio(&audio_bytes, &filename).await {
        Ok(val) => {
            let body = serde_json::to_vec(&val).unwrap_or_default();
            let mut log = RequestLogEntry::new(
                &client_ip,
                "/v1/audio/transcriptions",
                &extracted_model,
                Capability::Stt,
            );
            log.resolved_model = "whisper_server/default".to_string();
            log.engine = Some(EngineKind::WhisperServer);
            log.status = StatusCode::OK.as_u16();
            log.duration_ms = started.elapsed().as_millis() as u64;
            log.bytes = body.len() as u64;
            state.metrics.record(log);

            (StatusCode::OK, Json(val)).into_response()
        }
        Err(err) => {
            let mut log = RequestLogEntry::new(
                &client_ip,
                "/v1/audio/transcriptions",
                &extracted_model,
                Capability::Stt,
            );
            log.status = StatusCode::SERVICE_UNAVAILABLE.as_u16();
            log.duration_ms = started.elapsed().as_millis() as u64;
            log.error = Some(err.to_string());
            state.metrics.record(log);

            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(serde_json::json!({
                    "error": {
                        "message": format!("no STT upstream available (whisper fallback failed: {err})")
                    }
                })),
            )
                .into_response()
        }
    }
}

/// `POST /v1/audio/speech` — binary audio stream passthrough preserving upstream `Content-Type`.
pub async fn handle_audio_speech(
    State(state): State<Arc<GatewayState>>,
    headers: HeaderMap,
    Json(mut payload): Json<serde_json::Value>,
) -> Response {
    let client_ip = extract_client_ip(&headers);
    let started = Instant::now();

    let requested_model = payload
        .get("model")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("tts")
        .to_string();

    let (explicit_node, clean_model) = parse_node_and_model(&headers, &requested_model);
    if let Some(ref target_node) = explicit_node {
        if !target_node.eq_ignore_ascii_case("local") {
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
            let body_bytes = Bytes::from(serde_json::to_vec(&payload).unwrap_or_default());
            return state
                .cluster
                .proxy_to_peer(
                    Arc::clone(&state),
                    &peer,
                    auth,
                    Method::POST,
                    "/v1/audio/speech",
                    Some("application/json"),
                    body_bytes,
                    &client_ip,
                    &requested_model,
                    &clean_model,
                    Capability::Tts,
                    false,
                )
                .await;
        }
    }

    let plan = match state
        .orchestrator
        .resolve_candidates(&state, &clean_model, Capability::Tts)
        .await
    {
        Ok(p) => p,
        Err(err) => {
            let mut log = RequestLogEntry::new(
                &client_ip,
                "/v1/audio/speech",
                &requested_model,
                Capability::Tts,
            );
            log.status = err.status_code().as_u16();
            log.duration_ms = started.elapsed().as_millis() as u64;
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

    for (idx, target) in plan.candidates.iter().take(max_attempts).enumerate() {
        let is_last = idx + 1 >= max_attempts;

        if let Err(err) = state.orchestrator.admit(&state, target).await {
            if !is_last {
                continue;
            }
            return err.into_http_response();
        }

        let _permit = state
            .orchestrator
            .acquire_model_permit(&target.canonical_id)
            .await;
        let cold_start_ms = match state.orchestrator.ensure_loaded(&state, target, None).await {
            Ok(ms) => ms,
            Err(_) if !is_last => {
                state
                    .orchestrator
                    .circuit_breaker
                    .record_failure(&target.endpoint);
                continue;
            }
            Err(err) => return err.into_http_response(),
        };

        {
            let mut last_used = state.last_used_map.write().await;
            last_used.insert(target.canonical_id.clone(), now_epoch_ms());
        }

        if let Some(obj) = payload.as_object_mut() {
            obj.insert(
                "model".to_string(),
                serde_json::Value::String(target.upstream_model.clone()),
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

        match proxy_raw(
            &state,
            target,
            Method::POST,
            "/v1/audio/speech",
            Some("application/json"),
            body_bytes,
        )
        .await
        {
            Ok(resp) => {
                let status =
                    StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
                if status.is_server_error() {
                    state
                        .orchestrator
                        .circuit_breaker
                        .record_failure(&target.endpoint);
                    if !is_last {
                        continue;
                    }
                } else {
                    state
                        .orchestrator
                        .circuit_breaker
                        .record_success(&target.endpoint);
                }

                let ct = resp
                    .headers()
                    .get(header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("audio/mpeg")
                    .to_string();
                let resp_bytes = resp.bytes().await.unwrap_or_default();

                let mut log = RequestLogEntry::new(
                    &client_ip,
                    "/v1/audio/speech",
                    &requested_model,
                    Capability::Tts,
                );
                log.alias = target.alias_used.clone();
                log.resolved_model = target.canonical_id.clone();
                log.engine = Some(target.engine);
                log.status = status.as_u16();
                log.cold_start_ms = cold_start_ms;
                log.duration_ms = started.elapsed().as_millis() as u64;
                log.bytes = resp_bytes.len() as u64;
                state.metrics.record(log);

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
                if !is_last {
                    continue;
                }
                let mut log = RequestLogEntry::new(
                    &client_ip,
                    "/v1/audio/speech",
                    &requested_model,
                    Capability::Tts,
                );
                log.status = StatusCode::BAD_GATEWAY.as_u16();
                log.duration_ms = started.elapsed().as_millis() as u64;
                log.error = Some(err.to_string());
                state.metrics.record(log);
                return (
                    StatusCode::BAD_GATEWAY,
                    Json(serde_json::json!({
                        "error": { "message": format!("TTS upstream unreachable: {err}") }
                    })),
                )
                    .into_response();
            }
        }
    }

    (
        StatusCode::BAD_GATEWAY,
        Json(serde_json::json!({ "error": { "message": "all TTS candidates failed" } })),
    )
        .into_response()
}

/// `GET /v1/audio/voices` — queries TTS upstream (e.g. oMLX) for available voices.
pub async fn handle_audio_voices(State(state): State<Arc<GatewayState>>) -> Response {
    let target_opt = state
        .orchestrator
        .resolve(&state, "tts", Capability::Tts)
        .await
        .ok();

    let (endpoint, auth_header) = if let Some(t) = target_opt {
        (t.endpoint, t.auth_header)
    } else {
        let reg = state.registry.read().await;
        match reg.endpoint_for(EngineKind::Omlx) {
            Some(ep) => (ep, reg.auth_header_for(EngineKind::Omlx, None)),
            None => {
                return (StatusCode::OK, Json(serde_json::json!({ "voices": [] }))).into_response();
            }
        }
    };

    let url = format!("{}/v1/audio/voices", endpoint.trim_end_matches('/'));
    let mut req = state.http.get(&url);
    if let Some(auth) = auth_header {
        req = req.header(header::AUTHORIZATION, auth);
    }

    match req.send().await {
        Ok(resp) if resp.status().is_success() => {
            let ct = resp
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("application/json")
                .to_string();
            let body = resp.bytes().await.unwrap_or_default();
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, ct)
                .body(Body::from(body))
                .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
        }
        _ => (StatusCode::OK, Json(serde_json::json!({ "voices": [] }))).into_response(),
    }
}

fn extract_boundary(content_type: &str) -> Option<String> {
    for part in content_type.split(';') {
        let trimmed = part.trim();
        if let Some(val) = trimmed.strip_prefix("boundary=") {
            return Some(val.trim_matches('"').to_string());
        }
    }
    None
}

/// Non-destructive extraction of a text field (e.g. `model`) from raw `multipart/form-data` bytes.
pub fn extract_multipart_text_field(
    body: &[u8],
    content_type: &str,
    field_name: &str,
) -> Option<String> {
    let boundary = extract_boundary(content_type)?;
    let delim = format!("--{boundary}");
    let delim_bytes = delim.as_bytes();
    let needle = format!("name=\"{field_name}\"");

    for part in split_bytes(body, delim_bytes) {
        let Some(hdr_end) = find_subslice(part, b"\r\n\r\n") else {
            continue;
        };
        let hdr_str = std::str::from_utf8(&part[..hdr_end]).ok()?;
        if hdr_str.contains(&needle) && !hdr_str.contains("filename=") {
            let val = &part[hdr_end + 4..];
            let trimmed = strip_trailing_crlf(val);
            if let Ok(s) = std::str::from_utf8(trimmed) {
                let t = s.trim();
                if !t.is_empty() {
                    return Some(t.to_string());
                }
            }
        }
    }
    None
}

/// Non-destructive extraction of a file part (`(bytes, filename)`) from raw `multipart/form-data`.
pub fn extract_multipart_file_field(
    body: &[u8],
    content_type: &str,
    field_name: &str,
) -> Option<(Vec<u8>, String)> {
    let boundary = extract_boundary(content_type)?;
    let delim = format!("--{boundary}");
    let delim_bytes = delim.as_bytes();
    let needle = format!("name=\"{field_name}\"");

    for part in split_bytes(body, delim_bytes) {
        let Some(hdr_end) = find_subslice(part, b"\r\n\r\n") else {
            continue;
        };
        let Ok(hdr_str) = std::str::from_utf8(&part[..hdr_end]) else {
            continue;
        };
        if hdr_str.contains(&needle) {
            let filename = hdr_str
                .split("filename=\"")
                .nth(1)
                .and_then(|rest| rest.split('"').next())
                .filter(|s| !s.is_empty())
                .unwrap_or("audio.wav")
                .to_string();
            let content = strip_trailing_crlf(&part[hdr_end + 4..]);
            return Some((content.to_vec(), filename));
        }
    }
    None
}

fn split_bytes<'a>(haystack: &'a [u8], needle: &[u8]) -> Vec<&'a [u8]> {
    if needle.is_empty() {
        return vec![haystack];
    }
    let mut out = Vec::new();
    let mut start = 0;
    while let Some(pos) = find_subslice(&haystack[start..], needle) {
        let end = start + pos;
        if end > start {
            out.push(&haystack[start..end]);
        }
        start = end + needle.len();
    }
    if start < haystack.len() {
        out.push(&haystack[start..]);
    }
    out
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn strip_trailing_crlf(slice: &[u8]) -> &[u8] {
    let mut s = slice;
    if let Some(stripped) = s.strip_suffix(b"\r\n") {
        s = stripped;
    } else if let Some(stripped) = s.strip_suffix(b"\n") {
        s = stripped;
    }
    s
}
