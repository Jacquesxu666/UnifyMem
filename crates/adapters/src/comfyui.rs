use crate::{
    base_offline_status, build_http_client, extract_port_from_url, AdapterError, EngineAdapter,
    EngineHealth, EngineStatus, UnloadResult,
};
use async_trait::async_trait;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use unifymem_core::{Capability, EngineKind, ModelRecord, ModelState, PinPolicy};
use unifymem_monitor::now_epoch_ms;

/// Built-in ComfyUI workflow template name for MiniMax-H3-Image (GGUF) text-to-image.
pub const TEMPLATE_IMAGE_MINIMAX_H3: &str = "image_minimax_h3";
/// Built-in ComfyUI workflow template name for Wan2.2 TI2V 5B text/image-to-video.
pub const TEMPLATE_VIDEO_WAN22_TI2V: &str = "video_wan22_ti2v";

const EMBEDDED_IMAGE_MINIMAX_H3: &str = include_str!("comfyui_workflows/image_minimax_h3.json");
const EMBEDDED_VIDEO_WAN22_TI2V: &str = include_str!("comfyui_workflows/video_wan22_ti2v.json");

const DEFAULT_POLL_INTERVAL_MS: u64 = 400;
const DEFAULT_WATCH_TIMEOUT_SECS: u64 = 1800;

/// Parameters used to render a ComfyUI API workflow template.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorkflowParams {
    pub prompt: String,
    #[serde(default)]
    pub negative_prompt: Option<String>,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
    #[serde(default)]
    pub steps: Option<u32>,
    #[serde(default)]
    pub seed: Option<u64>,
    #[serde(default)]
    pub frames: Option<u32>,
    #[serde(default)]
    pub fps: Option<f32>,
    #[serde(default)]
    pub init_image: Option<String>,
    #[serde(default)]
    pub extra: BTreeMap<String, Value>,
}

/// A generated output artifact reported by ComfyUI `/history/{prompt_id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComfyOutputFile {
    pub filename: String,
    pub subfolder: String,
    pub output_type: String,
    pub media_kind: String,
}

/// Parsed execution status and output files from ComfyUI `/history/{prompt_id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComfyHistoryResult {
    pub prompt_id: String,
    pub completed: bool,
    pub status_str: Option<String>,
    pub error_message: Option<String>,
    pub outputs: Vec<ComfyOutputFile>,
}

/// Live progress events emitted by `ComfyUiAdapter::watch_progress`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum ComfyProgressEvent {
    Queued,
    Executing { node: Option<String> },
    Progress { value: u32, max: u32, fraction: f32 },
    Completed { outputs: Vec<ComfyOutputFile> },
    Error { message: String },
}

/// Snapshot of ComfyUI `/queue` occupancy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComfyQueueStatus {
    pub running_count: usize,
    pub pending_count: usize,
}

impl ComfyQueueStatus {
    pub fn is_busy(&self) -> bool {
        self.running_count > 0 || self.pending_count > 0
    }
}

/// Returns the user workflow override directory (`~/Library/Application Support/unifymem/workflows`).
pub fn user_workflows_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| {
        PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("unifymem")
            .join("workflows")
    })
}

/// Lists built-in and user-defined workflow template names.
pub fn available_workflows() -> Vec<String> {
    available_workflows_in_dir(user_workflows_dir().as_deref())
}

pub fn available_workflows_in_dir(override_dir: Option<&Path>) -> Vec<String> {
    let mut names = BTreeSet::new();
    names.insert(TEMPLATE_IMAGE_MINIMAX_H3.to_string());
    names.insert(TEMPLATE_VIDEO_WAN22_TI2V.to_string());

    if let Some(dir) = override_dir {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("json") {
                    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                        names.insert(stem.to_string());
                    }
                }
            }
        }
    }

    names.into_iter().collect()
}

/// Renders a ComfyUI API workflow template by name, checking user overrides in
/// `~/Library/Application Support/unifymem/workflows/<name>.json` before built-in templates.
pub fn render_workflow(
    template_name: &str,
    params: &WorkflowParams,
) -> Result<Value, AdapterError> {
    render_workflow_with_override_dir(template_name, params, user_workflows_dir().as_deref())
}

/// Renders a ComfyUI workflow template with an explicit override directory (useful for tests).
pub fn render_workflow_with_override_dir(
    template_name: &str,
    params: &WorkflowParams,
    override_dir: Option<&Path>,
) -> Result<Value, AdapterError> {
    let normalized = normalize_template_name(template_name)?;
    let raw_template = load_template_source(&normalized, override_dir)?;
    let mut root: Value = serde_json::from_str(&raw_template).map_err(|e| AdapterError::Parse {
        engine: EngineKind::ComfyUi,
        message: format!("invalid ComfyUI workflow template `{normalized}`: {e}"),
    })?;

    let is_video = normalized.contains("video") || normalized.contains("wan");
    let placeholders = build_placeholder_map(params, is_video);

    let has_init_image = params
        .init_image
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);

    if !has_init_image {
        prune_optional_init_image_nodes(&mut root);
    }

    substitute_placeholders(&mut root, &placeholders);
    Ok(root)
}

fn normalize_template_name(raw: &str) -> Result<String, AdapterError> {
    let trimmed = raw.trim().trim_end_matches(".json");
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return Err(AdapterError::Parse {
            engine: EngineKind::ComfyUi,
            message: format!("invalid workflow template name `{raw}`"),
        });
    }
    let canonical = match trimmed {
        "image" | "minimax_h3" | "minimax_h3_image" => TEMPLATE_IMAGE_MINIMAX_H3,
        "video" | "wan22" | "wan22_ti2v" => TEMPLATE_VIDEO_WAN22_TI2V,
        other => other,
    };
    Ok(canonical.to_string())
}

fn load_template_source(
    normalized: &str,
    override_dir: Option<&Path>,
) -> Result<String, AdapterError> {
    if let Some(dir) = override_dir {
        let candidate = dir.join(format!("{normalized}.json"));
        if candidate.is_file() {
            return std::fs::read_to_string(&candidate).map_err(|e| AdapterError::Parse {
                engine: EngineKind::ComfyUi,
                message: format!(
                    "failed to read workflow override `{}`: {e}",
                    candidate.display()
                ),
            });
        }
    }

    match normalized {
        TEMPLATE_IMAGE_MINIMAX_H3 => Ok(EMBEDDED_IMAGE_MINIMAX_H3.to_string()),
        TEMPLATE_VIDEO_WAN22_TI2V => Ok(EMBEDDED_VIDEO_WAN22_TI2V.to_string()),
        _ => Err(AdapterError::Parse {
            engine: EngineKind::ComfyUi,
            message: format!(
                "unknown ComfyUI workflow template `{normalized}` (available built-ins: {}, {}; or add `{normalized}.json` to ~/Library/Application Support/unifymem/workflows/)",
                TEMPLATE_IMAGE_MINIMAX_H3, TEMPLATE_VIDEO_WAN22_TI2V
            ),
        }),
    }
}

fn build_placeholder_map(params: &WorkflowParams, is_video: bool) -> BTreeMap<String, Value> {
    let mut map = BTreeMap::new();
    let default_width = if is_video { 832 } else { 1024 };
    let default_height = if is_video { 480 } else { 1024 };
    let default_steps = if is_video { 20 } else { 6 };
    let seed = params.seed.unwrap_or_else(generate_default_seed);
    let fps = params.fps.unwrap_or(24.0) as f64;

    map.insert("prompt".to_string(), Value::String(params.prompt.clone()));
    map.insert(
        "negative_prompt".to_string(),
        Value::String(params.negative_prompt.clone().unwrap_or_default()),
    );
    map.insert(
        "width".to_string(),
        Value::from(params.width.unwrap_or(default_width)),
    );
    map.insert(
        "height".to_string(),
        Value::from(params.height.unwrap_or(default_height)),
    );
    map.insert(
        "steps".to_string(),
        Value::from(params.steps.unwrap_or(default_steps)),
    );
    map.insert("seed".to_string(), Value::from(seed));
    map.insert(
        "frames".to_string(),
        Value::from(params.frames.unwrap_or(49)),
    );
    map.insert("fps".to_string(), Value::from(fps));
    if let Some(init_image) = params
        .init_image
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        map.insert(
            "init_image".to_string(),
            Value::String(init_image.to_string()),
        );
    }
    for (k, v) in &params.extra {
        map.insert(k.clone(), v.clone());
    }
    map
}

fn generate_default_seed() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(42);
    // Keep within JS safe integer range & ComfyUI seed bounds.
    ((nanos ^ (nanos >> 32)) as u64) & 0x0000_FFFF_FFFF_FFFF
}

/// Removes optional `LoadImage` nodes whose input is `"{{init_image}}"` when no init image is provided,
/// and strips references to those nodes (e.g. `start_image: ["12", 0]`) from downstream nodes.
fn prune_optional_init_image_nodes(root: &mut Value) {
    let Some(nodes) = root.as_object_mut() else {
        return;
    };

    let mut pruned_ids = HashSet::new();
    for (node_id, node_val) in nodes.iter() {
        let uses_init_placeholder = node_val
            .get("inputs")
            .and_then(Value::as_object)
            .map(|inputs| {
                inputs
                    .values()
                    .any(|v| v.as_str() == Some("{{init_image}}"))
            })
            .unwrap_or(false);
        if uses_init_placeholder {
            pruned_ids.insert(node_id.clone());
        }
    }

    if pruned_ids.is_empty() {
        return;
    }

    for id in &pruned_ids {
        nodes.remove(id);
    }

    for node_val in nodes.values_mut() {
        if let Some(inputs) = node_val.get_mut("inputs").and_then(Value::as_object_mut) {
            inputs.retain(|_, v| {
                if let Some(arr) = v.as_array() {
                    if let Some(target_id) = arr.first().and_then(Value::as_str) {
                        return !pruned_ids.contains(target_id);
                    }
                }
                true
            });
        }
    }
}

fn substitute_placeholders(value: &mut Value, placeholders: &BTreeMap<String, Value>) {
    match value {
        Value::String(s) => {
            if let Some(key) = s
                .strip_prefix("{{")
                .and_then(|rest| rest.strip_suffix("}}"))
            {
                if let Some(replacement) = placeholders.get(key) {
                    *value = replacement.clone();
                    return;
                }
            }
            if s.contains("{{") {
                let mut rendered = s.clone();
                for (k, v) in placeholders {
                    let token = format!("{{{{{k}}}}}");
                    if rendered.contains(&token) {
                        let as_str = match v {
                            Value::String(inner) => inner.clone(),
                            other => other.to_string(),
                        };
                        rendered = rendered.replace(&token, &as_str);
                    }
                }
                *s = rendered;
            }
        }
        Value::Array(items) => {
            for item in items {
                substitute_placeholders(item, placeholders);
            }
        }
        Value::Object(map) => {
            for val in map.values_mut() {
                substitute_placeholders(val, placeholders);
            }
        }
        _ => {}
    }
}

pub struct ComfyUiAdapter {
    base_url: String,
    port: Option<u16>,
    probe_client: reqwest::Client,
    media_client: reqwest::Client,
    models_dir: Option<PathBuf>,
    watch_poll_interval: Duration,
    watch_timeout: Duration,
}

impl ComfyUiAdapter {
    pub fn new(base_url: &str) -> Self {
        let base_url = base_url.trim_end_matches('/').to_string();
        let media_client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .read_timeout(Duration::from_secs(120))
            .pool_idle_timeout(Duration::from_secs(90))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            port: extract_port_from_url(&base_url),
            base_url,
            probe_client: build_http_client(1800),
            media_client,
            models_dir: None,
            watch_poll_interval: Duration::from_millis(DEFAULT_POLL_INTERVAL_MS),
            watch_timeout: Duration::from_secs(DEFAULT_WATCH_TIMEOUT_SECS),
        }
    }

    /// Configures a local ComfyUI models directory fallback used if `/object_info` does not list models.
    pub fn with_models_dir(mut self, dir: PathBuf) -> Self {
        self.models_dir = Some(dir);
        self
    }

    /// Overrides the HTTP polling interval and timeout used by `watch_progress` fallback (useful in tests).
    pub fn with_watch_timing(mut self, poll_interval: Duration, timeout: Duration) -> Self {
        self.watch_poll_interval = poll_interval;
        self.watch_timeout = timeout;
        self
    }

    /// Renders a workflow template by name (convenience method forwarding to `render_workflow`).
    pub fn render_workflow(
        &self,
        template_name: &str,
        params: &WorkflowParams,
    ) -> Result<Value, AdapterError> {
        render_workflow(template_name, params)
    }

    /// Queries `GET /queue` to check whether ComfyUI currently has running or pending jobs.
    pub async fn queue_status(&self) -> Result<ComfyQueueStatus, AdapterError> {
        let resp = self
            .probe_client
            .get(format!("{}/queue", self.base_url))
            .send()
            .await
            .map_err(|e| AdapterError::Unreachable {
                engine: EngineKind::ComfyUi,
                endpoint: self.base_url.clone(),
                message: e.to_string(),
            })?;

        if !resp.status().is_success() {
            return Err(AdapterError::Http {
                engine: EngineKind::ComfyUi,
                message: format!("GET /queue returned HTTP {}", resp.status()),
            });
        }

        let body: ComfyQueueResponse = resp.json().await.map_err(|e| AdapterError::Parse {
            engine: EngineKind::ComfyUi,
            message: format!("failed to parse /queue: {e}"),
        })?;

        Ok(ComfyQueueStatus {
            running_count: body.queue_running.len(),
            pending_count: body.queue_pending.len(),
        })
    }

    /// Unloads ComfyUI cached models via `POST /free`.
    /// When `force` is `false`, checks `GET /queue` first and refuses to unload if jobs are running or pending.
    pub async fn unload_model_with_force(
        &self,
        model_id: &str,
        force: bool,
    ) -> Result<UnloadResult, AdapterError> {
        if !force {
            match self.queue_status().await {
                Ok(queue) if queue.is_busy() => {
                    return Ok(UnloadResult {
                        engine: EngineKind::ComfyUi,
                        model_id: model_id.to_string(),
                        success: false,
                        method: "comfyui_queue_busy".to_string(),
                        message: format!(
                            "Refused /free because ComfyUI queue is busy ({} running, {} pending); interrupt active jobs or retry with force=true",
                            queue.running_count, queue.pending_count
                        ),
                    });
                }
                Ok(_) => {}
                Err(AdapterError::Http { message, .. }) if message.contains("404") => {
                    // Minimal mock or older server without /queue: proceed carefully.
                }
                Err(err) => return Err(err),
            }
        }

        let payload = serde_json::json!({
            "unload_models": true,
            "free_memory": true
        });
        let resp = self
            .probe_client
            .post(format!("{}/free", self.base_url))
            .json(&payload)
            .send()
            .await
            .map_err(|e| AdapterError::Http {
                engine: EngineKind::ComfyUi,
                message: e.to_string(),
            })?;
        let success = resp.status().is_success();
        Ok(UnloadResult {
            engine: EngineKind::ComfyUi,
            model_id: model_id.to_string(),
            success,
            method: if force {
                "comfyui_post_free_forced".to_string()
            } else {
                "comfyui_post_free".to_string()
            },
            message: if success {
                "Sent /free (unload_models=true, free_memory=true) to ComfyUI".to_string()
            } else {
                format!("ComfyUI /free returned HTTP {}", resp.status())
            },
        })
    }

    /// Submits a rendered ComfyUI API workflow to `POST /prompt` and returns `prompt_id`.
    pub async fn submit_prompt(
        &self,
        workflow: &Value,
        client_id: &str,
    ) -> Result<String, AdapterError> {
        let payload = serde_json::json!({
            "prompt": workflow,
            "client_id": client_id,
        });
        let resp = self
            .media_client
            .post(format!("{}/prompt", self.base_url))
            .json(&payload)
            .send()
            .await
            .map_err(|e| AdapterError::Unreachable {
                engine: EngineKind::ComfyUi,
                endpoint: self.base_url.clone(),
                message: e.to_string(),
            })?;

        let status = resp.status();
        let body_text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(AdapterError::Http {
                engine: EngineKind::ComfyUi,
                message: format!("POST /prompt returned HTTP {status}: {body_text}"),
            });
        }

        let parsed: Value = serde_json::from_str(&body_text).map_err(|e| AdapterError::Parse {
            engine: EngineKind::ComfyUi,
            message: format!("invalid /prompt JSON response: {e}"),
        })?;

        if let Some(node_errors) = parsed.get("node_errors").and_then(Value::as_object) {
            if !node_errors.is_empty() {
                return Err(AdapterError::Http {
                    engine: EngineKind::ComfyUi,
                    message: format!("ComfyUI rejected workflow node_errors: {node_errors:?}"),
                });
            }
        }

        parsed
            .get("prompt_id")
            .and_then(Value::as_str)
            .map(ToString::to_string)
            .ok_or_else(|| AdapterError::Parse {
                engine: EngineKind::ComfyUi,
                message: "ComfyUI /prompt response missing `prompt_id`".to_string(),
            })
    }

    /// Uploads an input image (e.g. video init frame) to `POST /upload/image` and returns the stored filename.
    pub async fn upload_image(
        &self,
        filename: &str,
        bytes: Vec<u8>,
    ) -> Result<String, AdapterError> {
        let safe_name = Path::new(filename)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("init_frame.png")
            .to_string();
        let file_part = reqwest::multipart::Part::bytes(bytes).file_name(safe_name.clone());
        let form = reqwest::multipart::Form::new()
            .part("image", file_part)
            .text("overwrite", "true");

        let resp = self
            .media_client
            .post(format!("{}/upload/image", self.base_url))
            .multipart(form)
            .send()
            .await
            .map_err(|e| AdapterError::Unreachable {
                engine: EngineKind::ComfyUi,
                endpoint: self.base_url.clone(),
                message: e.to_string(),
            })?;

        let status = resp.status();
        let body_text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(AdapterError::Http {
                engine: EngineKind::ComfyUi,
                message: format!("POST /upload/image returned HTTP {status}: {body_text}"),
            });
        }

        let parsed: Value = serde_json::from_str(&body_text).unwrap_or(Value::Null);
        let uploaded_name = parsed
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(&safe_name)
            .to_string();
        Ok(uploaded_name)
    }

    /// Requests interruption of the currently executing ComfyUI job via `POST /interrupt`.
    pub async fn interrupt(&self) -> Result<(), AdapterError> {
        let resp = self
            .media_client
            .post(format!("{}/interrupt", self.base_url))
            .send()
            .await
            .map_err(|e| AdapterError::Unreachable {
                engine: EngineKind::ComfyUi,
                endpoint: self.base_url.clone(),
                message: e.to_string(),
            })?;

        if !resp.status().is_success() {
            return Err(AdapterError::Http {
                engine: EngineKind::ComfyUi,
                message: format!("POST /interrupt returned HTTP {}", resp.status()),
            });
        }
        Ok(())
    }

    /// Fetches execution status and generated artifact descriptors from `GET /history/{prompt_id}`.
    pub async fn fetch_history(&self, prompt_id: &str) -> Result<ComfyHistoryResult, AdapterError> {
        let resp = self
            .media_client
            .get(format!("{}/history/{prompt_id}", self.base_url))
            .send()
            .await
            .map_err(|e| AdapterError::Unreachable {
                engine: EngineKind::ComfyUi,
                endpoint: self.base_url.clone(),
                message: e.to_string(),
            })?;

        if !resp.status().is_success() {
            return Err(AdapterError::Http {
                engine: EngineKind::ComfyUi,
                message: format!("GET /history/{prompt_id} returned HTTP {}", resp.status()),
            });
        }

        let raw: Value = resp.json().await.map_err(|e| AdapterError::Parse {
            engine: EngineKind::ComfyUi,
            message: format!("failed to parse /history/{prompt_id}: {e}"),
        })?;

        Ok(parse_history_response(prompt_id, &raw))
    }

    /// Downloads a generated output file from `GET /view`.
    pub async fn download_output(
        &self,
        filename: &str,
        subfolder: &str,
        output_type: &str,
    ) -> Result<Vec<u8>, AdapterError> {
        let out_type = if output_type.is_empty() {
            "output"
        } else {
            output_type
        };
        let resp = self
            .media_client
            .get(format!("{}/view", self.base_url))
            .query(&[
                ("filename", filename),
                ("subfolder", subfolder),
                ("type", out_type),
            ])
            .send()
            .await
            .map_err(|e| AdapterError::Unreachable {
                engine: EngineKind::ComfyUi,
                endpoint: self.base_url.clone(),
                message: e.to_string(),
            })?;

        if !resp.status().is_success() {
            return Err(AdapterError::Http {
                engine: EngineKind::ComfyUi,
                message: format!("GET /view ({filename}) returned HTTP {}", resp.status()),
            });
        }

        let bytes = resp.bytes().await.map_err(|e| AdapterError::Http {
            engine: EngineKind::ComfyUi,
            message: format!("failed reading /view body for `{filename}`: {e}"),
        })?;
        Ok(bytes.to_vec())
    }

    /// Watches prompt execution progress over ComfyUI's WebSocket (`/ws?clientId=...`),
    /// falling back safely to HTTP `/history/{prompt_id}` polling if WS fails to connect or closes early.
    pub async fn watch_progress(
        &self,
        prompt_id: &str,
        client_id: &str,
        tx: mpsc::Sender<ComfyProgressEvent>,
    ) -> Result<ComfyHistoryResult, AdapterError> {
        let ws_url = build_ws_url(&self.base_url, client_id);
        let deadline = tokio::time::Instant::now() + self.watch_timeout;
        let mut ws_saw_terminal = false;
        let mut ws_error_msg: Option<String> = None;

        if let Ok((mut ws_stream, _)) = tokio_tungstenite::connect_async(&ws_url).await {
            let _ = tx.send(ComfyProgressEvent::Queued).await;

            let tick = self
                .watch_poll_interval
                .max(Duration::from_millis(200))
                .min(Duration::from_secs(3));
            while tokio::time::Instant::now() < deadline {
                let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                let wait_for = remaining.min(tick);
                let next_msg = match tokio::time::timeout(wait_for, ws_stream.next()).await {
                    Ok(Some(Ok(msg))) => msg,
                    Ok(Some(Err(_))) | Ok(None) => break, // Fall back to HTTP /history polling
                    Err(_) => {
                        // WS stayed quiet for this tick — check /history so we never miss a finished job.
                        if let Ok(history) = self.fetch_history(prompt_id).await {
                            let is_done = history.completed
                                || !history.outputs.is_empty()
                                || history.error_message.is_some();
                            if is_done {
                                if let Some(err) = &history.error_message {
                                    let _ = tx
                                        .send(ComfyProgressEvent::Error {
                                            message: err.clone(),
                                        })
                                        .await;
                                } else {
                                    let _ = tx
                                        .send(ComfyProgressEvent::Completed {
                                            outputs: history.outputs.clone(),
                                        })
                                        .await;
                                }
                                return Ok(history);
                            }
                        }
                        if tokio::time::Instant::now() >= deadline {
                            let msg = format!("Timed out waiting for ComfyUI prompt `{prompt_id}`");
                            let _ = tx
                                .send(ComfyProgressEvent::Error {
                                    message: msg.clone(),
                                })
                                .await;
                            return Err(AdapterError::Http {
                                engine: EngineKind::ComfyUi,
                                message: msg,
                            });
                        }
                        continue;
                    }
                };

                let text = match next_msg {
                    WsMessage::Text(t) => t.to_string(),
                    WsMessage::Close(_) => break,
                    _ => continue,
                };

                let Ok(val) = serde_json::from_str::<Value>(&text) else {
                    continue;
                };
                let msg_type = val.get("type").and_then(Value::as_str).unwrap_or("");
                let data = val.get("data").unwrap_or(&Value::Null);
                let msg_prompt_id = data.get("prompt_id").and_then(Value::as_str);

                if let Some(pid) = msg_prompt_id {
                    if pid != prompt_id {
                        continue;
                    }
                }

                match msg_type {
                    "execution_start" => {
                        let _ = tx.send(ComfyProgressEvent::Executing { node: None }).await;
                    }
                    "executing" => {
                        let node = data
                            .get("node")
                            .and_then(Value::as_str)
                            .map(ToString::to_string);
                        if node.is_none() && msg_prompt_id == Some(prompt_id) {
                            ws_saw_terminal = true;
                            break;
                        }
                        let _ = tx.send(ComfyProgressEvent::Executing { node }).await;
                    }
                    "progress" => {
                        let value = data.get("value").and_then(Value::as_u64).unwrap_or(0) as u32;
                        let max = data.get("max").and_then(Value::as_u64).unwrap_or(0) as u32;
                        let fraction = if max > 0 {
                            (value as f32 / max as f32).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        let _ = tx
                            .send(ComfyProgressEvent::Progress {
                                value,
                                max,
                                fraction,
                            })
                            .await;
                    }
                    "execution_success" => {
                        ws_saw_terminal = true;
                        break;
                    }
                    "executed" => {
                        // Node finished with output; if WS closes next, fallback checks /history.
                        if let Some(node) = data
                            .get("node")
                            .and_then(Value::as_str)
                            .map(ToString::to_string)
                        {
                            let _ = tx
                                .send(ComfyProgressEvent::Executing { node: Some(node) })
                                .await;
                        }
                    }
                    "execution_error" => {
                        let err = data
                            .get("exception_message")
                            .and_then(Value::as_str)
                            .or_else(|| data.get("message").and_then(Value::as_str))
                            .unwrap_or("ComfyUI execution error")
                            .to_string();
                        ws_error_msg = Some(err);
                        ws_saw_terminal = true;
                        break;
                    }
                    "execution_interrupted" => {
                        ws_error_msg = Some("ComfyUI execution interrupted".to_string());
                        ws_saw_terminal = true;
                        break;
                    }
                    _ => {}
                }
            }
        } else {
            let _ = tx.send(ComfyProgressEvent::Queued).await;
        }

        if let Some(err_msg) = ws_error_msg {
            let _ = tx
                .send(ComfyProgressEvent::Error {
                    message: err_msg.clone(),
                })
                .await;
            let mut result = self
                .fetch_history(prompt_id)
                .await
                .unwrap_or(ComfyHistoryResult {
                    prompt_id: prompt_id.to_string(),
                    completed: true,
                    status_str: Some("error".to_string()),
                    error_message: Some(err_msg.clone()),
                    outputs: Vec::new(),
                });
            result.completed = true;
            if result.error_message.is_none() {
                result.error_message = Some(err_msg);
            }
            if result.status_str.is_none() {
                result.status_str = Some("error".to_string());
            }
            return Ok(result);
        }

        // Poll /history/{prompt_id} until completed (handles both post-WS confirmation and HTTP-only fallback).
        loop {
            match self.fetch_history(prompt_id).await {
                Ok(history) => {
                    let is_done = history.completed
                        || !history.outputs.is_empty()
                        || history.error_message.is_some();
                    if is_done {
                        if let Some(err) = &history.error_message {
                            let _ = tx
                                .send(ComfyProgressEvent::Error {
                                    message: err.clone(),
                                })
                                .await;
                        } else {
                            let _ = tx
                                .send(ComfyProgressEvent::Completed {
                                    outputs: history.outputs.clone(),
                                })
                                .await;
                        }
                        return Ok(history);
                    }
                }
                Err(err) => {
                    if ws_saw_terminal {
                        return Err(err);
                    }
                }
            }

            if tokio::time::Instant::now() >= deadline {
                let msg = format!(
                    "Timed out polling ComfyUI /history/{prompt_id} after {}s",
                    self.watch_timeout.as_secs()
                );
                let _ = tx
                    .send(ComfyProgressEvent::Error {
                        message: msg.clone(),
                    })
                    .await;
                return Err(AdapterError::Http {
                    engine: EngineKind::ComfyUi,
                    message: msg,
                });
            }

            tokio::time::sleep(self.watch_poll_interval).await;
        }
    }

    /// Discovers installed diffusion/checkpoint model filenames via read-only `/object_info/*` queries
    /// with optional local `models_dir` fallback.
    async fn discover_installed_models(&self) -> Vec<String> {
        let mut names = BTreeSet::new();
        let node_queries = [
            ("UnetLoaderGGUF", "unet_name"),
            ("UNETLoader", "unet_name"),
            ("CheckpointLoaderSimple", "ckpt_name"),
        ];

        for (node_name, input_field) in node_queries {
            let url = format!("{}/object_info/{node_name}", self.base_url);
            if let Ok(resp) = self.probe_client.get(&url).send().await {
                if resp.status().is_success() {
                    if let Ok(val) = resp.json::<Value>().await {
                        if let Some(list) = val
                            .get(node_name)
                            .and_then(|n| n.get("input"))
                            .and_then(|i| i.get("required"))
                            .and_then(|r| r.get(input_field))
                            .and_then(Value::as_array)
                            .and_then(|arr| arr.first())
                            .and_then(Value::as_array)
                        {
                            for item in list {
                                if let Some(s) = item.as_str() {
                                    if !s.trim().is_empty() {
                                        names.insert(s.to_string());
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        if names.is_empty() {
            if let Some(dir) = &self.models_dir {
                for sub in ["diffusion_models", "checkpoints", "unet"] {
                    let sub_path = dir.join(sub);
                    if let Ok(entries) = std::fs::read_dir(&sub_path) {
                        for entry in entries.flatten() {
                            let path = entry.path();
                            let ext = path
                                .extension()
                                .and_then(|e| e.to_str())
                                .unwrap_or("")
                                .to_ascii_lowercase();
                            if matches!(ext.as_str(), "gguf" | "safetensors" | "ckpt" | "pt") {
                                if let Some(fname) = path.file_name().and_then(|n| n.to_str()) {
                                    names.insert(fname.to_string());
                                }
                            }
                        }
                    }
                }
            }
        }

        names.into_iter().collect()
    }
}

#[async_trait]
impl EngineAdapter for ComfyUiAdapter {
    fn kind(&self) -> EngineKind {
        EngineKind::ComfyUi
    }

    fn name(&self) -> &str {
        "ComfyUI"
    }

    fn endpoint(&self) -> &str {
        &self.base_url
    }

    fn port(&self) -> Option<u16> {
        self.port
    }

    async fn probe(&self) -> EngineStatus {
        let resp = self
            .probe_client
            .get(format!("{}/system_stats", self.base_url))
            .send()
            .await;

        let Ok(resp) = resp else {
            return base_offline_status(
                EngineKind::ComfyUi,
                self.name(),
                &self.base_url,
                self.port,
                false,
                resp.err().map(|e| e.to_string()),
            );
        };

        if !resp.status().is_success() {
            return base_offline_status(
                EngineKind::ComfyUi,
                self.name(),
                &self.base_url,
                self.port,
                true,
                Some(format!("HTTP {}", resp.status())),
            );
        }

        let stats: ComfySystemStats = resp.json().await.unwrap_or_default();
        let discovered = self.discover_installed_models().await;
        let models = build_comfy_models(&self.base_url, self.port, &stats, &discovered);
        let version = stats.system.and_then(|s| s.comfyui_version);

        EngineStatus {
            engine: EngineKind::ComfyUi,
            name: self.name().to_string(),
            endpoint: self.base_url.clone(),
            port: self.port,
            health: EngineHealth::Online,
            version,
            binary_found: true,
            process_pid: None,
            rss_bytes: 0,
            loaded_model_count: models.iter().filter(|m| m.is_resident()).count(),
            available_model_count: models.len(),
            models,
            detail: None,
        }
    }

    async fn list_models(&self) -> Result<Vec<ModelRecord>, AdapterError> {
        let resp = self
            .probe_client
            .get(format!("{}/system_stats", self.base_url))
            .send()
            .await
            .map_err(|e| AdapterError::Unreachable {
                engine: EngineKind::ComfyUi,
                endpoint: self.base_url.clone(),
                message: e.to_string(),
            })?;
        let stats: ComfySystemStats = resp.json().await.map_err(|e| AdapterError::Parse {
            engine: EngineKind::ComfyUi,
            message: e.to_string(),
        })?;
        let discovered = self.discover_installed_models().await;
        Ok(build_comfy_models(
            &self.base_url,
            self.port,
            &stats,
            &discovered,
        ))
    }

    async fn unload_model(&self, model_id: &str) -> Result<UnloadResult, AdapterError> {
        self.unload_model_with_force(model_id, false).await
    }
}

#[derive(Debug, Default, Deserialize)]
struct ComfyQueueResponse {
    #[serde(default)]
    queue_running: Vec<Value>,
    #[serde(default)]
    queue_pending: Vec<Value>,
}

#[derive(Debug, Default, Deserialize)]
struct ComfySystemStats {
    #[serde(default)]
    system: Option<ComfySystemInfo>,
    #[serde(default)]
    devices: Vec<ComfyDeviceInfo>,
}

#[derive(Debug, Default, Deserialize)]
struct ComfySystemInfo {
    #[serde(default)]
    os: Option<String>,
    #[serde(default)]
    comfyui_version: Option<String>,
    #[serde(default)]
    ram_total: Option<u64>,
    #[serde(default)]
    ram_free: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
struct ComfyDeviceInfo {
    #[serde(default)]
    name: Option<String>,
    #[serde(default, rename = "type")]
    device_type: Option<String>,
    #[serde(default)]
    vram_total: Option<u64>,
    #[serde(default)]
    vram_free: Option<u64>,
    #[serde(default)]
    torch_vram_total: Option<u64>,
}

fn build_ws_url(base_url: &str, client_id: &str) -> String {
    let ws_base = if let Some(rest) = base_url.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = base_url.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        format!("ws://{base_url}")
    };
    format!("{ws_base}/ws?clientId={client_id}")
}

fn classify_comfy_model(filename: &str) -> (BTreeSet<Capability>, u64, &'static str) {
    let lower = filename.to_ascii_lowercase();
    let mut caps = BTreeSet::new();
    let is_audio = lower.contains("ace_step")
        || lower.contains("acestep")
        || lower.contains("audio")
        || lower.contains("music");
    if is_audio {
        // Audio/music diffusion checkpoints are not image generators.
        return (caps, 8 * 1024 * 1024 * 1024, "");
    }

    let is_video = lower.contains("wan")
        || lower.contains("ti2v")
        || lower.contains("t2v")
        || lower.contains("i2v")
        || lower.contains("fl2v")
        || lower.contains("ltx")
        || lower.contains("mochi")
        || lower.contains("cogvideo")
        || lower.contains("svd")
        || lower.contains("video");

    if is_video {
        caps.insert(Capability::VideoGen);
        let est = if lower.contains("wan2.2") || lower.contains("5b") {
            18 * 1024 * 1024 * 1024
        } else {
            24 * 1024 * 1024 * 1024
        };
        (caps, est, TEMPLATE_VIDEO_WAN22_TI2V)
    } else {
        caps.insert(Capability::ImageGen);
        if lower.contains("edit") {
            caps.insert(Capability::ImageEdit);
        }
        let est = if lower.contains("minimax") {
            16 * 1024 * 1024 * 1024
        } else {
            10 * 1024 * 1024 * 1024
        };
        (caps, est, TEMPLATE_IMAGE_MINIMAX_H3)
    }
}

fn build_comfy_models(
    base_url: &str,
    port: Option<u16>,
    stats: &ComfySystemStats,
    discovered_names: &[String],
) -> Vec<ModelRecord> {
    let mut base_meta = BTreeMap::new();
    let is_apple_unified = stats
        .system
        .as_ref()
        .and_then(|s| s.os.as_deref())
        .map(|s| s.eq_ignore_ascii_case("darwin"))
        .unwrap_or(false)
        || stats
            .devices
            .first()
            .and_then(|d| d.device_type.as_deref())
            .map(|s| s.eq_ignore_ascii_case("mps"))
            .unwrap_or(false);

    let vram_used = stats
        .devices
        .first()
        .and_then(|d| {
            if is_apple_unified {
                // On macOS MPS unified memory, `vram_total - vram_free` reports total
                // system RAM used across all apps, not ComfyUI's own allocation.
                match (d.torch_vram_total, d.vram_total) {
                    (Some(torch_tot), Some(tot)) if torch_tot > 0 && torch_tot < tot / 2 => {
                        Some(torch_tot)
                    }
                    _ => Some(0),
                }
            } else {
                match (d.vram_total, d.vram_free) {
                    (Some(total), Some(free)) => Some(total.saturating_sub(free)),
                    _ => None,
                }
            }
        })
        .unwrap_or(0);
    if let Some(dev_name) = stats.devices.first().and_then(|d| d.name.clone()) {
        base_meta.insert("device".to_string(), dev_name);
    }
    if let Some(sys) = &stats.system {
        if let (Some(total), Some(free)) = (sys.ram_total, sys.ram_free) {
            base_meta.insert(
                "system_ram_used_bytes".to_string(),
                total.saturating_sub(free).to_string(),
            );
        }
    }

    let now = now_epoch_ms();
    let mut records = Vec::new();

    // Always include pipeline cache record if VRAM is resident or if no individual model files were discovered.
    if vram_used > 0 || discovered_names.is_empty() {
        let mut cache_caps = BTreeSet::new();
        cache_caps.insert(Capability::ImageGen);
        cache_caps.insert(Capability::VideoGen);
        records.push(ModelRecord {
            id: "comfy_ui:pipeline-cache".to_string(),
            name: "ComfyUI Model Cache".to_string(),
            engine: EngineKind::ComfyUi,
            state: ModelState::Loaded,
            size_bytes: vram_used,
            vram_bytes: vram_used,
            ram_bytes: 0,
            pid: None,
            port,
            endpoint: Some(base_url.to_string()),
            pin_policy: PinPolicy::Normal,
            last_used_epoch_ms: now,
            context_length: None,
            quantization: None,
            family: Some("comfyui".to_string()),
            unload_supported: true,
            capabilities: cache_caps,
            est_load_bytes: Some(if vram_used > 0 {
                vram_used
            } else {
                12 * 1024 * 1024 * 1024
            }),
            max_context: None,
            metadata: base_meta.clone(),
        });
    }

    for fname in discovered_names {
        let (caps, est_bytes, default_template) = classify_comfy_model(fname);
        let mut meta = base_meta.clone();
        if !default_template.is_empty() {
            meta.insert(
                "workflow_template".to_string(),
                default_template.to_string(),
            );
        }
        let quant = if fname.to_ascii_lowercase().ends_with(".gguf") {
            Some("GGUF".to_string())
        } else if fname.to_ascii_lowercase().contains("fp16") {
            Some("FP16".to_string())
        } else {
            None
        };
        records.push(ModelRecord {
            id: format!("comfy_ui:{fname}"),
            name: fname.clone(),
            engine: EngineKind::ComfyUi,
            state: ModelState::Available,
            size_bytes: 0,
            vram_bytes: 0,
            ram_bytes: 0,
            pid: None,
            port,
            endpoint: Some(base_url.to_string()),
            pin_policy: PinPolicy::Normal,
            last_used_epoch_ms: now,
            context_length: None,
            quantization: quant,
            family: Some("comfyui".to_string()),
            unload_supported: true,
            capabilities: caps,
            est_load_bytes: Some(est_bytes),
            max_context: None,
            metadata: meta,
        });
    }

    records
}

fn parse_history_response(prompt_id: &str, raw: &Value) -> ComfyHistoryResult {
    let Some(entry) = raw.get(prompt_id).and_then(Value::as_object) else {
        return ComfyHistoryResult {
            prompt_id: prompt_id.to_string(),
            completed: false,
            status_str: None,
            error_message: None,
            outputs: Vec::new(),
        };
    };

    let status_obj = entry.get("status").and_then(Value::as_object);
    let status_str = status_obj
        .and_then(|s| s.get("status_str"))
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let completed_flag = status_obj
        .and_then(|s| s.get("completed"))
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let mut error_message = extract_history_error(status_obj);
    if error_message.is_none() && status_str.as_deref() == Some("error") {
        error_message = Some("ComfyUI workflow failed".to_string());
    }

    let mut outputs = Vec::new();
    if let Some(outputs_map) = entry.get("outputs").and_then(Value::as_object) {
        for node_out in outputs_map.values() {
            if let Some(obj) = node_out.as_object() {
                for (bucket_key, default_kind) in [
                    ("images", "image"),
                    ("videos", "video"),
                    ("gifs", "video"),
                    ("audio", "audio"),
                ] {
                    if let Some(items) = obj.get(bucket_key).and_then(Value::as_array) {
                        for item in items {
                            if let Some(filename) = item.get("filename").and_then(Value::as_str) {
                                let subfolder = item
                                    .get("subfolder")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_string();
                                let output_type = item
                                    .get("type")
                                    .and_then(Value::as_str)
                                    .unwrap_or("output")
                                    .to_string();
                                let media_kind = infer_media_kind(filename, default_kind);
                                outputs.push(ComfyOutputFile {
                                    filename: filename.to_string(),
                                    subfolder,
                                    output_type,
                                    media_kind,
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    let completed = completed_flag
        || status_str.as_deref() == Some("success")
        || status_str.as_deref() == Some("error")
        || !outputs.is_empty();

    ComfyHistoryResult {
        prompt_id: prompt_id.to_string(),
        completed,
        status_str,
        error_message,
        outputs,
    }
}

fn extract_history_error(status_obj: Option<&Map<String, Value>>) -> Option<String> {
    let messages = status_obj?.get("messages")?.as_array()?;
    for msg in messages {
        if let Some(pair) = msg.as_array() {
            if pair.first().and_then(Value::as_str) == Some("execution_error") {
                if let Some(detail) = pair.get(1) {
                    if let Some(ex) = detail.get("exception_message").and_then(Value::as_str) {
                        return Some(ex.to_string());
                    }
                }
                return Some("ComfyUI execution_error".to_string());
            }
        }
    }
    None
}

fn infer_media_kind(filename: &str, default_kind: &str) -> String {
    let lower = filename.to_ascii_lowercase();
    if lower.ends_with(".mp4")
        || lower.ends_with(".webm")
        || lower.ends_with(".mov")
        || lower.ends_with(".mkv")
        || lower.ends_with(".gif")
    {
        "video".to_string()
    } else if lower.ends_with(".wav")
        || lower.ends_with(".mp3")
        || lower.ends_with(".flac")
        || lower.ends_with(".ogg")
    {
        "audio".to_string()
    } else if lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".webp")
    {
        "image".to_string()
    } else {
        default_kind.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        extract::{Path as AxumPath, Query, State},
        http::StatusCode,
        routing::{get, post},
        Json, Router,
    };
    use futures_util::SinkExt;
    use std::sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[derive(Clone)]
    struct MockComfyState {
        queue_busy: Arc<AtomicBool>,
        free_calls: Arc<AtomicUsize>,
        interrupt_calls: Arc<AtomicUsize>,
        history_ready_after: Arc<AtomicUsize>,
        history_polls: Arc<AtomicUsize>,
        enable_ws_progress: Arc<AtomicBool>,
    }

    impl Default for MockComfyState {
        fn default() -> Self {
            Self {
                queue_busy: Arc::new(AtomicBool::new(false)),
                free_calls: Arc::new(AtomicUsize::new(0)),
                interrupt_calls: Arc::new(AtomicUsize::new(0)),
                history_ready_after: Arc::new(AtomicUsize::new(1)),
                history_polls: Arc::new(AtomicUsize::new(0)),
                enable_ws_progress: Arc::new(AtomicBool::new(true)),
            }
        }
    }

    async fn spawn_mock_comfy(state: MockComfyState) -> String {
        let app = Router::new()
            .route(
                "/system_stats",
                get(|| async {
                    Json(serde_json::json!({
                        "system": { "comfyui_version": "0.46.0", "ram_total": 137438953472u64, "ram_free": 68719476736u64 },
                        "devices": [{ "name": "mps", "vram_total": 68719476736u64, "vram_free": 64424509440u64 }]
                    }))
                }),
            )
            .route(
                "/object_info/UnetLoaderGGUF",
                get(|| async {
                    Json(serde_json::json!({
                        "UnetLoaderGGUF": {
                            "input": { "required": { "unet_name": [["MiniMax-H3-Image-Pruned-Q5_K_M.gguf"]] } }
                        }
                    }))
                }),
            )
            .route(
                "/object_info/UNETLoader",
                get(|| async {
                    Json(serde_json::json!({
                        "UNETLoader": {
                            "input": { "required": { "unet_name": [["wan2.2_ti2v_5B_fp16.safetensors"]] } }
                        }
                    }))
                }),
            )
            .route(
                "/object_info/CheckpointLoaderSimple",
                get(|| async { StatusCode::NOT_FOUND }),
            )
            .route(
                "/queue",
                get(|State(st): State<MockComfyState>| async move {
                    if st.queue_busy.load(Ordering::SeqCst) {
                        Json(serde_json::json!({
                            "queue_running": [["job-1"]],
                            "queue_pending": []
                        }))
                    } else {
                        Json(serde_json::json!({
                            "queue_running": [],
                            "queue_pending": []
                        }))
                    }
                }),
            )
            .route(
                "/free",
                post(|State(st): State<MockComfyState>| async move {
                    st.free_calls.fetch_add(1, Ordering::SeqCst);
                    StatusCode::OK
                }),
            )
            .route(
                "/prompt",
                post(|Json(_body): Json<Value>| async {
                    Json(serde_json::json!({ "prompt_id": "mock-prompt-123" }))
                }),
            )
            .route(
                "/interrupt",
                post(|State(st): State<MockComfyState>| async move {
                    st.interrupt_calls.fetch_add(1, Ordering::SeqCst);
                    StatusCode::OK
                }),
            )
            .route(
                "/history/{id}",
                get(
                    |State(st): State<MockComfyState>, AxumPath(id): AxumPath<String>| async move {
                        let poll_num = st.history_polls.fetch_add(1, Ordering::SeqCst) + 1;
                        if poll_num < st.history_ready_after.load(Ordering::SeqCst) {
                            return Json(serde_json::json!({}));
                        }
                        Json(serde_json::json!({
                            id: {
                                "status": { "status_str": "success", "completed": true, "messages": [] },
                                "outputs": {
                                    "13": {
                                        "images": [{
                                            "filename": "unifymem_h3_00001_.png",
                                            "subfolder": "",
                                            "type": "output"
                                        }]
                                    }
                                }
                            }
                        }))
                    },
                ),
            )
            .route(
                "/view",
                get(|Query(q): Query<BTreeMap<String, String>>| async move {
                    let fname = q.get("filename").cloned().unwrap_or_default();
                    (StatusCode::OK, format!("PNG_BYTES:{fname}").into_bytes())
                }),
            )
            .with_state(state);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        format!("http://{addr}")
    }

    async fn spawn_mock_comfy_ws_server(interrupt_calls: Arc<AtomicUsize>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let interrupt_calls = interrupt_calls.clone();
                tokio::spawn(async move {
                    let mut peek_buf = [0u8; 256];
                    let Ok(n) = stream.peek(&mut peek_buf).await else {
                        return;
                    };
                    let head = String::from_utf8_lossy(&peek_buf[..n]);
                    if head.starts_with("GET /ws") {
                        if let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await {
                            let _ = ws
                                .send(WsMessage::Text(
                                    serde_json::json!({
                                        "type": "progress",
                                        "data": { "prompt_id": "mock-prompt-123", "value": 3, "max": 6 }
                                    })
                                    .to_string()
                                    .into(),
                                ))
                                .await;
                            let _ = ws
                                .send(WsMessage::Text(
                                    serde_json::json!({
                                        "type": "executing",
                                        "data": { "prompt_id": "mock-prompt-123", "node": null }
                                    })
                                    .to_string()
                                    .into(),
                                ))
                                .await;
                            let _ = ws.close(None).await;
                        }
                        return;
                    }

                    // Minimal HTTP/1.1 handler for /prompt, /history/{id}, /view, /interrupt
                    let mut req_buf = vec![0u8; 8192];
                    let Ok(read_n) = stream.read(&mut req_buf).await else {
                        return;
                    };
                    let req = String::from_utf8_lossy(&req_buf[..read_n]);
                    let first_line = req.lines().next().unwrap_or("");
                    let (content_type, body): (&str, Vec<u8>) = if first_line
                        .starts_with("POST /prompt ")
                    {
                        (
                            "application/json",
                            serde_json::json!({ "prompt_id": "mock-prompt-123" })
                                .to_string()
                                .into_bytes(),
                        )
                    } else if first_line.starts_with("GET /history/mock-prompt-123 ") {
                        (
                                "application/json",
                                serde_json::json!({
                                    "mock-prompt-123": {
                                        "status": { "status_str": "success", "completed": true, "messages": [] },
                                        "outputs": {
                                            "13": {
                                                "images": [{
                                                    "filename": "unifymem_h3_00001_.png",
                                                    "subfolder": "",
                                                    "type": "output"
                                                }]
                                            }
                                        }
                                    }
                                })
                                .to_string()
                                .into_bytes(),
                            )
                    } else if first_line.starts_with("GET /view?") {
                        (
                            "application/octet-stream",
                            b"PNG_BYTES:unifymem_h3_00001_.png".to_vec(),
                        )
                    } else if first_line.starts_with("POST /interrupt ") {
                        interrupt_calls.fetch_add(1, Ordering::SeqCst);
                        ("application/json", b"{}".to_vec())
                    } else {
                        ("text/plain", b"not found".to_vec())
                    };

                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(header.as_bytes()).await;
                    let _ = stream.write_all(&body).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        format!("http://{addr}")
    }

    #[test]
    fn renders_image_and_video_templates_with_typed_values() {
        let img = render_workflow_with_override_dir(
            TEMPLATE_IMAGE_MINIMAX_H3,
            &WorkflowParams {
                prompt: "A \"quoted\" sunset over mountains".to_string(),
                width: Some(768),
                height: Some(512),
                steps: Some(4),
                seed: Some(99),
                ..Default::default()
            },
            None,
        )
        .unwrap();

        assert_eq!(img["1"]["class_type"], "UnetLoaderGGUF");
        assert_eq!(
            img["1"]["inputs"]["unet_name"],
            "MiniMax-H3-Image-Pruned-Q5_K_M.gguf"
        );
        assert_eq!(img["2"]["class_type"], "CLIPLoader");
        assert_eq!(
            img["2"]["inputs"]["clip_name"],
            "qwen3vl_32b_minimax_h3_int8_convrot.safetensors"
        );
        assert_eq!(img["2"]["inputs"]["type"], "minimax");
        assert_eq!(
            img["3"]["inputs"]["text"],
            "A \"quoted\" sunset over mountains"
        );
        assert_eq!(
            img["4"]["inputs"]["vae_name"],
            "minimax_h3_image_vae_fp16.safetensors"
        );
        assert_eq!(img["5"]["class_type"], "EmptyFlux2LatentImage");
        assert_eq!(img["5"]["inputs"]["width"], 768);
        assert_eq!(img["5"]["inputs"]["height"], 512);
        assert_eq!(img["6"]["class_type"], "ModelSamplingSD3");
        assert_eq!(img["7"]["inputs"]["noise_seed"], 99);
        assert_eq!(img["8"]["class_type"], "KSamplerSelect");
        assert_eq!(img["9"]["class_type"], "BasicScheduler");
        assert_eq!(img["9"]["inputs"]["steps"], 4);
        assert_eq!(img["10"]["class_type"], "BasicGuider");
        assert_eq!(img["10"]["inputs"]["conditioning"][0], "3");
        assert_eq!(img["11"]["class_type"], "SamplerCustomAdvanced");
        assert_eq!(img["12"]["class_type"], "VAEDecode");
        assert_eq!(img["13"]["class_type"], "SaveImage");

        // Verify defaults (1024x1024, 6 steps) when omitted
        let img_defaults = render_workflow_with_override_dir(
            TEMPLATE_IMAGE_MINIMAX_H3,
            &WorkflowParams {
                prompt: "default check".to_string(),
                ..Default::default()
            },
            None,
        )
        .unwrap();
        assert_eq!(img_defaults["5"]["inputs"]["width"], 1024);
        assert_eq!(img_defaults["5"]["inputs"]["height"], 1024);
        assert_eq!(img_defaults["9"]["inputs"]["steps"], 6);

        // Video without init_image prunes node "12" and removes start_image link
        let vid_t2v = render_workflow_with_override_dir(
            TEMPLATE_VIDEO_WAN22_TI2V,
            &WorkflowParams {
                prompt: "Ocean waves".to_string(),
                frames: Some(25),
                fps: Some(16.0),
                width: Some(640),
                height: Some(384),
                seed: Some(7),
                ..Default::default()
            },
            None,
        )
        .unwrap();
        assert!(vid_t2v.get("12").is_none());
        assert!(vid_t2v["7"]["inputs"].get("start_image").is_none());
        assert_eq!(vid_t2v["7"]["inputs"]["length"], 25);
        assert_eq!(vid_t2v["10"]["inputs"]["fps"], 16.0);

        // Video with init_image keeps LoadImage node "12" and start_image link
        let vid_i2v = render_workflow_with_override_dir(
            TEMPLATE_VIDEO_WAN22_TI2V,
            &WorkflowParams {
                prompt: "Camera pans right".to_string(),
                init_image: Some("first_frame.png".to_string()),
                ..Default::default()
            },
            None,
        )
        .unwrap();
        assert_eq!(vid_i2v["12"]["inputs"]["image"], "first_frame.png");
        assert_eq!(vid_i2v["7"]["inputs"]["start_image"][0], "12");
    }

    #[test]
    fn user_override_directory_takes_precedence() {
        let dir = std::env::temp_dir().join(format!("unifymem-wf-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("custom_flux.json"),
            r#"{"1":{"class_type":"Note","inputs":{"text":"{{prompt}}","steps":"{{steps}}"}}}"#,
        )
        .unwrap();

        let rendered = render_workflow_with_override_dir(
            "custom_flux",
            &WorkflowParams {
                prompt: "custom test".to_string(),
                steps: Some(12),
                ..Default::default()
            },
            Some(&dir),
        )
        .unwrap();
        assert_eq!(rendered["1"]["inputs"]["text"], "custom test");
        assert_eq!(rendered["1"]["inputs"]["steps"], 12);

        let listed = available_workflows_in_dir(Some(&dir));
        assert!(listed.contains(&"custom_flux".to_string()));
        assert!(listed.contains(&TEMPLATE_IMAGE_MINIMAX_H3.to_string()));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn queue_aware_unload_refuses_when_busy_and_allows_force_or_idle() {
        let state = MockComfyState::default();
        state.queue_busy.store(true, Ordering::SeqCst);
        let url = spawn_mock_comfy(state.clone()).await;
        let adapter = ComfyUiAdapter::new(&url);

        let refused = adapter
            .unload_model("comfy_ui:pipeline-cache")
            .await
            .unwrap();
        assert!(!refused.success);
        assert_eq!(refused.method, "comfyui_queue_busy");
        assert_eq!(state.free_calls.load(Ordering::SeqCst), 0);

        let forced = adapter
            .unload_model_with_force("comfy_ui:pipeline-cache", true)
            .await
            .unwrap();
        assert!(forced.success);
        assert_eq!(state.free_calls.load(Ordering::SeqCst), 1);

        state.queue_busy.store(false, Ordering::SeqCst);
        let idle = adapter
            .unload_model("comfy_ui:pipeline-cache")
            .await
            .unwrap();
        assert!(idle.success);
        assert_eq!(state.free_calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn probe_discovers_image_and_video_capabilities() {
        let url = spawn_mock_comfy(MockComfyState::default()).await;
        let adapter = ComfyUiAdapter::new(&url);
        let status = adapter.probe().await;

        assert_eq!(status.health, EngineHealth::Online);
        assert_eq!(status.version.as_deref(), Some("0.46.0"));
        assert!(
            status
                .models
                .iter()
                .any(|m| m.name.contains("MiniMax-H3-Image")
                    && m.has_capability(Capability::ImageGen))
        );
        assert!(status
            .models
            .iter()
            .any(|m| m.name.contains("wan2.2_ti2v") && m.has_capability(Capability::VideoGen)));
    }

    #[tokio::test]
    async fn submit_watch_progress_ws_download_and_interrupt() {
        let interrupt_calls = Arc::new(AtomicUsize::new(0));
        let url = spawn_mock_comfy_ws_server(interrupt_calls.clone()).await;
        let adapter = ComfyUiAdapter::new(&url)
            .with_watch_timing(Duration::from_millis(20), Duration::from_secs(5));

        let wf = adapter
            .render_workflow(
                TEMPLATE_IMAGE_MINIMAX_H3,
                &WorkflowParams {
                    prompt: "test".to_string(),
                    ..Default::default()
                },
            )
            .unwrap();
        let prompt_id = adapter.submit_prompt(&wf, "client-1").await.unwrap();
        assert_eq!(prompt_id, "mock-prompt-123");

        let (tx, mut rx) = mpsc::channel(16);
        let history = adapter
            .watch_progress(&prompt_id, "client-1", tx)
            .await
            .unwrap();
        assert!(history.completed);
        assert_eq!(history.outputs.len(), 1);
        assert_eq!(history.outputs[0].filename, "unifymem_h3_00001_.png");

        let mut saw_progress = false;
        let mut saw_completed = false;
        while let Ok(ev) = rx.try_recv() {
            match ev {
                ComfyProgressEvent::Progress {
                    value: 3, max: 6, ..
                } => saw_progress = true,
                ComfyProgressEvent::Completed { .. } => saw_completed = true,
                _ => {}
            }
        }
        assert!(saw_progress);
        assert!(saw_completed);

        let bytes = adapter
            .download_output(
                &history.outputs[0].filename,
                &history.outputs[0].subfolder,
                &history.outputs[0].output_type,
            )
            .await
            .unwrap();
        assert_eq!(bytes, b"PNG_BYTES:unifymem_h3_00001_.png");

        adapter.interrupt().await.unwrap();
        assert_eq!(interrupt_calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn watch_progress_falls_back_to_http_history_when_ws_unavailable() {
        let state = MockComfyState::default();
        state.enable_ws_progress.store(false, Ordering::SeqCst);
        state.history_ready_after.store(2, Ordering::SeqCst);
        let url = spawn_mock_comfy(state).await;
        let adapter = ComfyUiAdapter::new(&url)
            .with_watch_timing(Duration::from_millis(20), Duration::from_secs(5));

        let (tx, mut rx) = mpsc::channel(16);
        let history = adapter
            .watch_progress("mock-prompt-123", "client-fallback", tx)
            .await
            .unwrap();
        assert!(history.completed);
        assert_eq!(history.outputs.len(), 1);

        let mut saw_completed = false;
        while let Ok(ev) = rx.try_recv() {
            if matches!(ev, ComfyProgressEvent::Completed { .. }) {
                saw_completed = true;
            }
        }
        assert!(saw_completed);
    }

    #[test]
    fn ace_step_audio_model_not_classified_as_image_gen() {
        let (audio_caps, _, tpl) = classify_comfy_model("ace_step_v1_3.5b.safetensors");
        assert!(!audio_caps.contains(&Capability::ImageGen));
        assert!(!audio_caps.contains(&Capability::VideoGen));
        assert!(tpl.is_empty());

        let (img_caps, _, img_tpl) = classify_comfy_model("MiniMax-H3-Image-Pruned-Q5_K_M.gguf");
        assert!(img_caps.contains(&Capability::ImageGen));
        assert_eq!(img_tpl, TEMPLATE_IMAGE_MINIMAX_H3);
    }

    #[tokio::test]
    async fn watch_progress_completes_via_periodic_history_when_ws_silent() {
        use tokio::io::AsyncWriteExt;

        let history_ready = Arc::new(AtomicUsize::new(0));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hr = Arc::clone(&history_ready);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let hr = Arc::clone(&hr);
                tokio::spawn(async move {
                    let mut peek_buf = [0u8; 256];
                    let Ok(n) = stream.peek(&mut peek_buf).await else {
                        return;
                    };
                    let head = String::from_utf8_lossy(&peek_buf[..n]);
                    if head.starts_with("GET /ws") {
                        // Accept WS and stay connected silently without sending execution_success.
                        if let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await {
                            while let Some(Ok(_)) = ws.next().await {}
                        }
                    } else if head.starts_with("GET /history/") {
                        let body = if hr.fetch_add(1, Ordering::SeqCst) >= 1 {
                            serde_json::json!({
                                "silent-prompt-1": {
                                    "status": { "completed": true, "status_str": "success" },
                                    "outputs": {
                                        "13": {
                                            "images": [{ "filename": "silent_ws.png", "subfolder": "", "type": "output" }]
                                        }
                                    }
                                }
                            })
                            .to_string()
                        } else {
                            "{}".to_string()
                        };
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(resp.as_bytes()).await;
                    }
                });
            }
        });

        let adapter = ComfyUiAdapter::new(&format!("http://{addr}"))
            .with_watch_timing(Duration::from_millis(200), Duration::from_secs(5));
        let (tx, mut rx) = mpsc::channel(16);
        let history = tokio::time::timeout(
            Duration::from_secs(3),
            adapter.watch_progress("silent-prompt-1", "client-silent", tx),
        )
        .await
        .expect("should finish via periodic /history polling before timeout")
        .unwrap();
        assert!(history.completed);
        assert_eq!(history.outputs.len(), 1);
        assert_eq!(history.outputs[0].filename, "silent_ws.png");

        let mut saw_completed = false;
        while let Ok(ev) = rx.try_recv() {
            if matches!(ev, ComfyProgressEvent::Completed { .. }) {
                saw_completed = true;
            }
        }
        assert!(saw_completed);
    }
}
