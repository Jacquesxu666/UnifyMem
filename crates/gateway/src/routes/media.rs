use crate::cluster::parse_node_and_model;
use crate::jobs::{guess_mime_type, JobEvent, JobKind, JobState};
use crate::metrics::RequestLogEntry;
use crate::routes::extract_client_ip;
use crate::GatewayState;
use axum::{
    body::Body,
    extract::{Path, Query, State},
    http::{header, HeaderMap, Method, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use base64::Engine as _;
use bytes::Bytes;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, mpsc};
use unifymem_adapters::comfyui::WorkflowParams;
use unifymem_core::Capability;
use unifymem_monitor::now_epoch_ms;

const SYNC_IMAGE_WAIT_TIMEOUT_SECS: u64 = 120;

#[derive(Debug, Deserialize)]
pub struct ImageGenQuery {
    #[serde(default, rename = "async")]
    pub is_async: bool,
}

#[derive(Debug, Deserialize)]
pub struct ImageGenerationRequest {
    pub prompt: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub negative_prompt: Option<String>,
    /// OpenAI-style size e.g. `"1024x1024"`.
    #[serde(default)]
    pub size: Option<String>,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
    #[serde(default)]
    pub steps: Option<u32>,
    #[serde(default)]
    pub seed: Option<u64>,
    /// `"url"` (default) or `"b64_json"`.
    #[serde(default)]
    pub response_format: Option<String>,
    #[serde(default)]
    pub n: Option<u32>,
    #[serde(default)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Deserialize)]
pub struct VideoGenerationRequest {
    pub prompt: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub negative_prompt: Option<String>,
    /// Either a ComfyUI-side filename or a `data:image/...;base64,...` payload.
    #[serde(default)]
    pub init_image: Option<String>,
    #[serde(default)]
    pub frames: Option<u32>,
    #[serde(default)]
    pub fps: Option<f32>,
    #[serde(default)]
    pub resolution: Option<String>,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
    #[serde(default)]
    pub steps: Option<u32>,
    #[serde(default)]
    pub seed: Option<u64>,
    #[serde(default)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

/// `POST /v1/images/generations`
/// OpenAI-compatible image generation.
/// - Default: waits synchronously up to 120s and returns `{ created, job_id, data: [{ url | b64_json }] }`.
/// - With `?async=true`: returns `202 Accepted` with the created `Job` immediately.
pub async fn handle_image_generations(
    State(state): State<Arc<GatewayState>>,
    headers: HeaderMap,
    Query(query): Query<ImageGenQuery>,
    Json(req): Json<ImageGenerationRequest>,
) -> Response {
    let client_ip = extract_client_ip(&headers);
    let started = Instant::now();
    let requested_model = req.model.clone().unwrap_or_else(|| "image".to_string());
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
            let path = if query.is_async {
                "/v1/images/generations?async=true"
            } else {
                "/v1/images/generations"
            };
            let forward_val = serde_json::json!({
                "prompt": req.prompt,
                "model": clean_model,
                "negative_prompt": req.negative_prompt,
                "size": req.size,
                "width": req.width,
                "height": req.height,
                "steps": req.steps,
                "seed": req.seed,
                "response_format": req.response_format,
                "n": req.n,
                "extra": req.extra,
            });
            let body_bytes = Bytes::from(serde_json::to_vec(&forward_val).unwrap_or_default());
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
                    Capability::ImageGen,
                    false,
                )
                .await;
        }
    }

    let (parsed_w, parsed_h) = parse_dimensions(req.size.as_deref());
    let width = req.width.or(parsed_w);
    let height = req.height.or(parsed_h);

    let params = WorkflowParams {
        prompt: req.prompt,
        negative_prompt: req.negative_prompt,
        width,
        height,
        steps: req.steps,
        seed: req.seed,
        frames: None,
        fps: None,
        init_image: None,
        extra: req.extra,
    };

    let job = match state
        .jobs
        .submit_job(
            Arc::clone(&state),
            JobKind::Image,
            requested_model.clone(),
            req.model,
            params,
            None,
        )
        .await
    {
        Ok(j) => j,
        Err(err) => {
            let mut log = RequestLogEntry::new(
                &client_ip,
                "/v1/images/generations",
                &requested_model,
                Capability::ImageGen,
            );
            log.status = err.status_code().as_u16();
            log.duration_ms = started.elapsed().as_millis() as u64;
            log.error = Some(err.to_string());
            state.metrics.record(log);
            return err.into_http_response();
        }
    };

    if query.is_async {
        let mut log = RequestLogEntry::new(
            &client_ip,
            "/v1/images/generations",
            &requested_model,
            Capability::ImageGen,
        );
        log.resolved_model = job.model.clone();
        log.engine = Some(unifymem_core::EngineKind::ComfyUi);
        log.status = StatusCode::ACCEPTED.as_u16();
        log.duration_ms = started.elapsed().as_millis() as u64;
        state.metrics.record(log);
        return (
            StatusCode::ACCEPTED,
            Json(serde_json::json!({ "job": job })),
        )
            .into_response();
    }

    let finished = state
        .jobs
        .wait_for_job(&job.id, Duration::from_secs(SYNC_IMAGE_WAIT_TIMEOUT_SECS))
        .await
        .unwrap_or(job);

    match &finished.state {
        JobState::Succeeded => {
            let wants_b64 = req
                .response_format
                .as_deref()
                .map(|s| s.eq_ignore_ascii_case("b64_json"))
                .unwrap_or(false);

            let mut data = Vec::new();
            let mut total_bytes: u64 = 0;

            for art in &finished.artifacts {
                total_bytes = total_bytes.saturating_add(art.size_bytes);
                if wants_b64 {
                    if let Some(path) = state.jobs.resolve_artifact_path(&finished.id, &art.filename)
                    {
                        if let Ok(bytes) = tokio::fs::read(&path).await {
                            let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
                            data.push(serde_json::json!({
                                "b64_json": encoded,
                                "url": art.url,
                            }));
                            continue;
                        }
                    }
                }
                data.push(serde_json::json!({
                    "url": art.url,
                    "filename": art.filename,
                }));
            }

            let mut log = RequestLogEntry::new(
                &client_ip,
                "/v1/images/generations",
                &requested_model,
                Capability::ImageGen,
            );
            log.resolved_model = finished.model.clone();
            log.engine = Some(unifymem_core::EngineKind::ComfyUi);
            log.status = StatusCode::OK.as_u16();
            log.duration_ms = started.elapsed().as_millis() as u64;
            log.bytes = total_bytes;
            state.metrics.record(log);

            (
                StatusCode::OK,
                Json(serde_json::json!({
                    "created": now_epoch_ms() / 1000,
                    "job_id": finished.id,
                    "data": data,
                })),
            )
                .into_response()
        }
        JobState::Failed { error } => {
            let mut log = RequestLogEntry::new(
                &client_ip,
                "/v1/images/generations",
                &requested_model,
                Capability::ImageGen,
            );
            log.resolved_model = finished.model.clone();
            log.engine = Some(unifymem_core::EngineKind::ComfyUi);
            log.status = StatusCode::BAD_GATEWAY.as_u16();
            log.duration_ms = started.elapsed().as_millis() as u64;
            log.error = Some(error.clone());
            state.metrics.record(log);

            (
                StatusCode::BAD_GATEWAY,
                Json(serde_json::json!({
                    "error": { "message": error, "job_id": finished.id }
                })),
            )
                .into_response()
        }
        JobState::Cancelled => (
            StatusCode::CONFLICT,
            Json(serde_json::json!({
                "error": { "message": "image generation job was cancelled", "job_id": finished.id }
            })),
        )
            .into_response(),
        _ => (
            StatusCode::ACCEPTED,
            Json(serde_json::json!({
                "job": finished,
                "message": "image generation still running; poll /v1/unify/jobs/{id} or subscribe to /v1/unify/jobs/{id}/events"
            })),
        )
            .into_response(),
    }
}

/// `POST /v1/videos` — asynchronous video generation (global video semaphore = 1, admission checked).
pub async fn handle_video_generations(
    State(state): State<Arc<GatewayState>>,
    headers: HeaderMap,
    Json(req): Json<VideoGenerationRequest>,
) -> Response {
    let client_ip = extract_client_ip(&headers);
    let started = Instant::now();
    let requested_model = req.model.clone().unwrap_or_else(|| "video".to_string());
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
            let forward_val = serde_json::json!({
                "prompt": req.prompt,
                "model": clean_model,
                "negative_prompt": req.negative_prompt,
                "init_image": req.init_image,
                "frames": req.frames,
                "fps": req.fps,
                "resolution": req.resolution,
                "width": req.width,
                "height": req.height,
                "steps": req.steps,
                "seed": req.seed,
                "extra": req.extra,
            });
            let body_bytes = Bytes::from(serde_json::to_vec(&forward_val).unwrap_or_default());
            return state
                .cluster
                .proxy_to_peer(
                    Arc::clone(&state),
                    &peer,
                    auth,
                    Method::POST,
                    "/v1/videos",
                    Some("application/json"),
                    body_bytes,
                    &client_ip,
                    &requested_model,
                    &clean_model,
                    Capability::VideoGen,
                    false,
                )
                .await;
        }
    }

    let (parsed_w, parsed_h) = parse_dimensions(req.resolution.as_deref());
    let width = req.width.or(parsed_w);
    let height = req.height.or(parsed_h);

    let (init_image_name, init_image_upload) = match req.init_image {
        Some(raw) if raw.starts_with("data:") => match decode_data_url_image(&raw) {
            Some((fname, bytes)) => (None, Some((fname, bytes))),
            None => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({
                        "error": { "message": "invalid base64 data URL in `init_image`" }
                    })),
                )
                    .into_response();
            }
        },
        other => (other, None),
    };

    let params = WorkflowParams {
        prompt: req.prompt,
        negative_prompt: req.negative_prompt,
        width,
        height,
        steps: req.steps,
        seed: req.seed,
        frames: req.frames,
        fps: req.fps,
        init_image: init_image_name,
        extra: req.extra,
    };

    match state
        .jobs
        .submit_job(
            Arc::clone(&state),
            JobKind::Video,
            requested_model.clone(),
            req.model,
            params,
            init_image_upload,
        )
        .await
    {
        Ok(job) => {
            let mut log = RequestLogEntry::new(
                &client_ip,
                "/v1/videos",
                &requested_model,
                Capability::VideoGen,
            );
            log.resolved_model = job.model.clone();
            log.engine = Some(unifymem_core::EngineKind::ComfyUi);
            log.status = StatusCode::ACCEPTED.as_u16();
            log.duration_ms = started.elapsed().as_millis() as u64;
            state.metrics.record(log);
            (
                StatusCode::ACCEPTED,
                Json(serde_json::json!({
                    "job_id": job.id,
                    "job": job,
                })),
            )
                .into_response()
        }
        Err(err) => {
            let mut log = RequestLogEntry::new(
                &client_ip,
                "/v1/videos",
                &requested_model,
                Capability::VideoGen,
            );
            log.status = err.status_code().as_u16();
            log.duration_ms = started.elapsed().as_millis() as u64;
            log.error = Some(err.to_string());
            state.metrics.record(log);
            err.into_http_response()
        }
    }
}

/// `GET /v1/unify/jobs`
pub async fn handle_list_jobs(State(state): State<Arc<GatewayState>>) -> Json<serde_json::Value> {
    let jobs = state.jobs.list().await;
    Json(serde_json::json!({
        "count": jobs.len(),
        "jobs": jobs,
    }))
}

/// `GET /v1/unify/jobs/{id}`
pub async fn handle_get_job(
    State(state): State<Arc<GatewayState>>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    match state.jobs.get(&id).await {
        Some(job) => (
            StatusCode::OK,
            Json(serde_json::to_value(job).unwrap_or_default()),
        ),
        None => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": { "message": format!("job `{id}` not found") } })),
        ),
    }
}

/// `GET /v1/unify/jobs/{id}/events` — SSE stream of job progress and completion events.
pub async fn handle_job_events(
    State(state): State<Arc<GatewayState>>,
    Path(id): Path<String>,
) -> Response {
    let Some((initial_job, mut rx)) = state.jobs.subscribe(&id).await else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": { "message": format!("job `{id}` not found") } })),
        )
            .into_response();
    };

    let (tx, mut out_rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(32);
    tokio::spawn(async move {
        let initial_event = JobEvent {
            job_id: initial_job.id.clone(),
            state: initial_job.state.clone(),
            node: None,
            artifacts: initial_job.artifacts.clone(),
            timestamp_epoch_ms: initial_job.updated_at_epoch_ms,
        };
        if let Ok(json) = serde_json::to_string(&initial_event) {
            let _ = tx.send(Ok(Bytes::from(format!("data: {json}\n\n")))).await;
        }
        if initial_job.state.is_terminal() {
            return;
        }

        loop {
            match rx.recv().await {
                Ok(ev) => {
                    let terminal = ev.state.is_terminal();
                    if let Ok(json) = serde_json::to_string(&ev) {
                        if tx
                            .send(Ok(Bytes::from(format!("data: {json}\n\n"))))
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                    if terminal {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    });

    let stream = futures_util::stream::poll_fn(move |cx| out_rx.poll_recv(cx));
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/event-stream; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-cache")
        .body(Body::from_stream(stream))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// `DELETE /v1/unify/jobs/{id}` — cancels job and interrupts ComfyUI.
pub async fn handle_cancel_job(
    State(state): State<Arc<GatewayState>>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    match state.jobs.cancel_job(&state, &id).await {
        Some(job) => (
            StatusCode::OK,
            Json(serde_json::to_value(job).unwrap_or_default()),
        ),
        None => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": { "message": format!("job `{id}` not found") } })),
        ),
    }
}

/// `GET /v1/unify/artifacts/{job_id}/{file}` — serves generated media artifacts.
pub async fn handle_get_artifact(
    State(state): State<Arc<GatewayState>>,
    Path((job_id, file)): Path<(String, String)>,
) -> Response {
    let Some(path) = state.jobs.resolve_artifact_path(&job_id, &file) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": { "message": "invalid artifact path" } })),
        )
            .into_response();
    };

    match tokio::fs::read(&path).await {
        Ok(bytes) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, guess_mime_type(&file))
            .header(header::CACHE_CONTROL, "public, max-age=3600")
            .body(Body::from(bytes))
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()),
        Err(_) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({
                "error": { "message": format!("artifact `{job_id}/{file}` not found") }
            })),
        )
            .into_response(),
    }
}

fn parse_dimensions(raw: Option<&str>) -> (Option<u32>, Option<u32>) {
    let Some(s) = raw else {
        return (None, None);
    };
    let normalized = s.trim().to_ascii_lowercase();
    if let Some((w, h)) = normalized.split_once('x') {
        if let (Ok(wv), Ok(hv)) = (w.trim().parse::<u32>(), h.trim().parse::<u32>()) {
            return (Some(wv), Some(hv));
        }
    }
    match normalized.as_str() {
        "480p" => (Some(832), Some(480)),
        "720p" => (Some(1280), Some(720)),
        "1080p" => (Some(1920), Some(1080)),
        _ => (None, None),
    }
}

fn decode_data_url_image(data_url: &str) -> Option<(String, Vec<u8>)> {
    let rest = data_url.strip_prefix("data:")?;
    let (meta, b64) = rest.split_once(',')?;
    if !meta.contains(";base64") {
        return None;
    }
    let ext = if meta.contains("image/jpeg") {
        "jpg"
    } else if meta.contains("image/webp") {
        "webp"
    } else {
        "png"
    };
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .ok()?;
    Some((format!("init_{}.{ext}", now_epoch_ms()), bytes))
}
