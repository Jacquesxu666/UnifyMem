use crate::orchestrator::{RouteError, Target};
use crate::GatewayState;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{broadcast, mpsc, RwLock, Semaphore};
use tokio::task::AbortHandle;
use unifymem_adapters::comfyui::{
    ComfyProgressEvent, ComfyUiAdapter, WorkflowParams, TEMPLATE_IMAGE_MINIMAX_H3,
    TEMPLATE_VIDEO_WAN22_TI2V,
};
use unifymem_core::{Capability, EngineKind};
use unifymem_monitor::now_epoch_ms;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobKind {
    Image,
    Video,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum JobState {
    Queued,
    Admitting,
    Running { progress: f32 },
    Succeeded,
    Failed { error: String },
    Cancelled,
}

impl JobState {
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            JobState::Succeeded | JobState::Failed { .. } | JobState::Cancelled
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artifact {
    pub filename: String,
    pub content_type: String,
    pub size_bytes: u64,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub kind: JobKind,
    pub alias: String,
    pub model: String,
    pub params: serde_json::Value,
    pub state: JobState,
    pub created_at_epoch_ms: u64,
    pub updated_at_epoch_ms: u64,
    pub artifacts: Vec<Artifact>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobEvent {
    pub job_id: String,
    pub state: JobState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    pub artifacts: Vec<Artifact>,
    pub timestamp_epoch_ms: u64,
}

/// Manages asynchronous image and video generation jobs backed by ComfyUI.
pub struct JobManager {
    artifacts_dir: PathBuf,
    jobs: RwLock<HashMap<String, Job>>,
    events: RwLock<HashMap<String, broadcast::Sender<JobEvent>>>,
    abort_handles: RwLock<HashMap<String, AbortHandle>>,
    /// Global concurrency limit of 1 for heavy video generation jobs.
    pub video_semaphore: Arc<Semaphore>,
    /// Concurrency limit for queued image generation jobs.
    pub image_semaphore: Arc<Semaphore>,
    watch_poll_interval: Duration,
    watch_timeout: Duration,
}

impl Default for JobManager {
    fn default() -> Self {
        Self::new(default_artifacts_dir())
    }
}

pub fn default_artifacts_dir() -> PathBuf {
    dirs::data_local_dir()
        .or_else(dirs::config_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("unifymem")
        .join("artifacts")
}

impl JobManager {
    pub fn new(artifacts_dir: PathBuf) -> Self {
        Self {
            artifacts_dir,
            jobs: RwLock::new(HashMap::new()),
            events: RwLock::new(HashMap::new()),
            abort_handles: RwLock::new(HashMap::new()),
            video_semaphore: Arc::new(Semaphore::new(1)),
            image_semaphore: Arc::new(Semaphore::new(2)),
            watch_poll_interval: Duration::from_millis(400),
            watch_timeout: Duration::from_secs(1800),
        }
    }

    pub fn with_watch_timing(mut self, poll_interval: Duration, timeout: Duration) -> Self {
        self.watch_poll_interval = poll_interval;
        self.watch_timeout = timeout;
        self
    }

    pub fn artifacts_dir(&self) -> &Path {
        &self.artifacts_dir
    }

    /// Lists all known jobs ordered newest-first.
    pub async fn list(&self) -> Vec<Job> {
        let guard = self.jobs.read().await;
        let mut jobs: Vec<Job> = guard.values().cloned().collect();
        jobs.sort_by(|a, b| b.created_at_epoch_ms.cmp(&a.created_at_epoch_ms));
        jobs
    }

    pub async fn get(&self, job_id: &str) -> Option<Job> {
        self.jobs.read().await.get(job_id).cloned()
    }

    /// Subscribes to live progress events for `job_id`, also returning the current snapshot.
    pub async fn subscribe(&self, job_id: &str) -> Option<(Job, broadcast::Receiver<JobEvent>)> {
        let job = self.jobs.read().await.get(job_id)?.clone();
        let rx = self.events.read().await.get(job_id)?.subscribe();
        Some((job, rx))
    }

    /// Resolves a safe local file path for a stored artifact, preventing path traversal.
    pub fn resolve_artifact_path(&self, job_id: &str, filename: &str) -> Option<PathBuf> {
        if !is_safe_path_segment(job_id) || !is_safe_path_segment(filename) {
            return None;
        }
        Some(self.artifacts_dir.join(job_id).join(filename))
    }

    /// Submits a new Image or Video job, running memory admission BEFORE launching.
    #[allow(clippy::too_many_arguments)]
    pub async fn submit_job(
        self: &Arc<Self>,
        state: Arc<GatewayState>,
        kind: JobKind,
        alias: String,
        model_override: Option<String>,
        mut workflow_params: WorkflowParams,
        init_image_upload: Option<(String, Vec<u8>)>,
    ) -> Result<Job, RouteError> {
        let capability = match kind {
            JobKind::Image => Capability::ImageGen,
            JobKind::Video => Capability::VideoGen,
        };

        // Determine ComfyUI endpoint & template.
        let comfyui_url = {
            let reg = state.registry.read().await;
            reg.endpoint_for(EngineKind::ComfyUi)
        }
        .unwrap_or_else(|| "http://127.0.0.1:8188".to_string());

        // Resolve target if discovered (so admission knows est_load_bytes); otherwise synthesize a target.
        let target = match state
            .orchestrator
            .resolve(
                &state,
                model_override.as_deref().unwrap_or(&alias),
                capability,
            )
            .await
        {
            Ok(t) => t,
            Err(RouteError::NotFound { .. }) => {
                let default_model = match kind {
                    JobKind::Image => TEMPLATE_IMAGE_MINIMAX_H3.to_string(),
                    JobKind::Video => TEMPLATE_VIDEO_WAN22_TI2V.to_string(),
                };
                Target {
                    requested: alias.clone(),
                    alias_used: Some(alias.clone()),
                    canonical_id: format!("comfy_ui/{default_model}"),
                    engine: EngineKind::ComfyUi,
                    upstream_model: model_override.unwrap_or(default_model),
                    port: None,
                    endpoint: comfyui_url.clone(),
                    capability,
                    est_load_bytes: 0,
                    currently_resident: false,
                    known_in_discovery: false,
                    auth_header: None,
                    fallback_on_error: false,
                }
            }
            Err(err) => return Err(err),
        };

        // Admission check BEFORE launching media job (especially critical for heavy video jobs).
        state.orchestrator.admit(&state, &target).await?;

        let template_name = select_template_name(kind, &target.upstream_model);
        let job_id = Uuid::new_v4().to_string();
        let now = now_epoch_ms();
        let job = Job {
            id: job_id.clone(),
            kind,
            alias,
            model: target.canonical_id.clone(),
            params: serde_json::to_value(&workflow_params).unwrap_or_default(),
            state: JobState::Queued,
            created_at_epoch_ms: now,
            updated_at_epoch_ms: now,
            artifacts: Vec::new(),
        };

        let (tx, _) = broadcast::channel(64);
        {
            self.jobs.write().await.insert(job_id.clone(), job.clone());
            self.events.write().await.insert(job_id.clone(), tx);
        }

        let manager = Arc::clone(self);
        let endpoint = target.endpoint.clone();
        let job_id_clone = job_id.clone();
        let poll_interval = self.watch_poll_interval;
        let watch_timeout = self.watch_timeout;

        let handle = tokio::spawn(async move {
            let _permit = match kind {
                JobKind::Video => manager
                    .video_semaphore
                    .clone()
                    .acquire_owned()
                    .await
                    .expect("video semaphore never closed"),
                JobKind::Image => manager
                    .image_semaphore
                    .clone()
                    .acquire_owned()
                    .await
                    .expect("image semaphore never closed"),
            };

            manager
                .update_state(&job_id_clone, JobState::Admitting, None, None)
                .await;

            // Re-verify admission right before executing (important for queued video jobs).
            if let Err(err) = state.orchestrator.admit(&state, &target).await {
                manager
                    .update_state(
                        &job_id_clone,
                        JobState::Failed {
                            error: err.to_string(),
                        },
                        None,
                        None,
                    )
                    .await;
                manager.cleanup_abort_handle(&job_id_clone).await;
                return;
            }

            manager
                .update_state(
                    &job_id_clone,
                    JobState::Running { progress: 0.0 },
                    None,
                    None,
                )
                .await;

            let adapter =
                ComfyUiAdapter::new(&endpoint).with_watch_timing(poll_interval, watch_timeout);

            // Upload init_image to ComfyUI if provided as raw bytes / data URL.
            if let Some((filename, bytes)) = init_image_upload {
                match adapter.upload_image(&filename, bytes).await {
                    Ok(uploaded_name) => {
                        workflow_params.init_image = Some(uploaded_name);
                    }
                    Err(err) => {
                        manager
                            .update_state(
                                &job_id_clone,
                                JobState::Failed {
                                    error: format!("failed to upload init image: {err}"),
                                },
                                None,
                                None,
                            )
                            .await;
                        manager.cleanup_abort_handle(&job_id_clone).await;
                        return;
                    }
                }
            }

            let workflow = match adapter.render_workflow(&template_name, &workflow_params) {
                Ok(wf) => wf,
                Err(err) => {
                    manager
                        .update_state(
                            &job_id_clone,
                            JobState::Failed {
                                error: err.to_string(),
                            },
                            None,
                            None,
                        )
                        .await;
                    manager.cleanup_abort_handle(&job_id_clone).await;
                    return;
                }
            };

            let client_id = format!("unifymem-{job_id_clone}");
            let prompt_id = match adapter.submit_prompt(&workflow, &client_id).await {
                Ok(pid) => pid,
                Err(err) => {
                    manager
                        .update_state(
                            &job_id_clone,
                            JobState::Failed {
                                error: err.to_string(),
                            },
                            None,
                            None,
                        )
                        .await;
                    manager.cleanup_abort_handle(&job_id_clone).await;
                    return;
                }
            };

            let (prog_tx, mut prog_rx) = mpsc::channel::<ComfyProgressEvent>(32);
            let mgr_prog = Arc::clone(&manager);
            let jid_prog = job_id_clone.clone();
            let prog_task = tokio::spawn(async move {
                while let Some(ev) = prog_rx.recv().await {
                    match ev {
                        ComfyProgressEvent::Queued => {
                            mgr_prog
                                .update_state(&jid_prog, JobState::Queued, None, None)
                                .await;
                        }
                        ComfyProgressEvent::Executing { node } => {
                            let cur_progress = mgr_prog
                                .get(&jid_prog)
                                .await
                                .and_then(|j| match j.state {
                                    JobState::Running { progress } => Some(progress),
                                    _ => None,
                                })
                                .unwrap_or(0.0);
                            mgr_prog
                                .update_state(
                                    &jid_prog,
                                    JobState::Running {
                                        progress: cur_progress,
                                    },
                                    node,
                                    None,
                                )
                                .await;
                        }
                        ComfyProgressEvent::Progress { fraction, .. } => {
                            mgr_prog
                                .update_state(
                                    &jid_prog,
                                    JobState::Running {
                                        progress: fraction.clamp(0.0, 1.0),
                                    },
                                    None,
                                    None,
                                )
                                .await;
                        }
                        ComfyProgressEvent::Error { message } => {
                            mgr_prog
                                .update_state(
                                    &jid_prog,
                                    JobState::Failed { error: message },
                                    None,
                                    None,
                                )
                                .await;
                        }
                        ComfyProgressEvent::Completed { .. } => {}
                    }
                }
            });

            let history_res = adapter
                .watch_progress(&prompt_id, &client_id, prog_tx)
                .await;
            let _ = prog_task.await;

            match history_res {
                Ok(history) => {
                    if let Some(err_msg) = history.error_message {
                        manager
                            .update_state(
                                &job_id_clone,
                                JobState::Failed { error: err_msg },
                                None,
                                None,
                            )
                            .await;
                        manager.cleanup_abort_handle(&job_id_clone).await;
                        return;
                    }

                    let job_dir = manager.artifacts_dir.join(&job_id_clone);
                    if let Err(err) = tokio::fs::create_dir_all(&job_dir).await {
                        manager
                            .update_state(
                                &job_id_clone,
                                JobState::Failed {
                                    error: format!("failed to create artifact directory: {err}"),
                                },
                                None,
                                None,
                            )
                            .await;
                        manager.cleanup_abort_handle(&job_id_clone).await;
                        return;
                    }

                    let mut saved_artifacts = Vec::new();
                    for out in history.outputs {
                        let safe_name = sanitize_filename(&out.filename);
                        match adapter
                            .download_output(&out.filename, &out.subfolder, &out.output_type)
                            .await
                        {
                            Ok(bytes) => {
                                let dest = job_dir.join(&safe_name);
                                if let Err(err) = tokio::fs::write(&dest, &bytes).await {
                                    manager
                                        .update_state(
                                            &job_id_clone,
                                            JobState::Failed {
                                                error: format!(
                                                    "failed to save artifact `{safe_name}`: {err}"
                                                ),
                                            },
                                            None,
                                            None,
                                        )
                                        .await;
                                    manager.cleanup_abort_handle(&job_id_clone).await;
                                    return;
                                }
                                saved_artifacts.push(Artifact {
                                    filename: safe_name.clone(),
                                    content_type: guess_mime_type(&safe_name).to_string(),
                                    size_bytes: bytes.len() as u64,
                                    url: format!("/v1/unify/artifacts/{job_id_clone}/{safe_name}"),
                                });
                            }
                            Err(err) => {
                                manager
                                    .update_state(
                                        &job_id_clone,
                                        JobState::Failed {
                                            error: format!(
                                                "failed to download ComfyUI output `{}`: {err}",
                                                out.filename
                                            ),
                                        },
                                        None,
                                        None,
                                    )
                                    .await;
                                manager.cleanup_abort_handle(&job_id_clone).await;
                                return;
                            }
                        }
                    }

                    manager
                        .update_state(
                            &job_id_clone,
                            JobState::Succeeded,
                            None,
                            Some(saved_artifacts),
                        )
                        .await;
                }
                Err(err) => {
                    manager
                        .update_state(
                            &job_id_clone,
                            JobState::Failed {
                                error: err.to_string(),
                            },
                            None,
                            None,
                        )
                        .await;
                }
            }

            manager.cleanup_abort_handle(&job_id_clone).await;
        });

        self.abort_handles
            .write()
            .await
            .insert(job_id.clone(), handle.abort_handle());

        Ok(job)
    }

    /// Waits for `job_id` to reach a terminal state (`Succeeded`, `Failed`, or `Cancelled`)
    /// up to `timeout`.
    pub async fn wait_for_job(&self, job_id: &str, timeout: Duration) -> Option<Job> {
        let (snapshot, mut rx) = self.subscribe(job_id).await?;
        if snapshot.state.is_terminal() {
            return Some(snapshot);
        }

        let wait_fut = async {
            loop {
                match rx.recv().await {
                    Ok(ev) if ev.state.is_terminal() => {
                        return self.get(job_id).await;
                    }
                    Ok(_) => continue,
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        if let Some(j) = self.get(job_id).await {
                            if j.state.is_terminal() {
                                return Some(j);
                            }
                        }
                    }
                    Err(broadcast::error::RecvError::Closed) => {
                        return self.get(job_id).await;
                    }
                }
            }
        };

        match tokio::time::timeout(timeout, wait_fut).await {
            Ok(res) => res,
            Err(_) => self.get(job_id).await,
        }
    }

    /// Cancels a running/queued job by aborting its background task and sending `POST /interrupt`
    /// to ComfyUI.
    pub async fn cancel_job(&self, state: &GatewayState, job_id: &str) -> Option<Job> {
        let existing = self.get(job_id).await?;
        if existing.state.is_terminal() {
            return Some(existing);
        }

        if let Some(handle) = self.abort_handles.write().await.remove(job_id) {
            handle.abort();
        }

        let comfyui_url = {
            let reg = state.registry.read().await;
            reg.endpoint_for(EngineKind::ComfyUi)
        };
        if let Some(url) = comfyui_url {
            let adapter = ComfyUiAdapter::new(&url);
            if let Err(err) = adapter.interrupt().await {
                tracing::warn!("ComfyUI /interrupt during cancel of job {job_id} failed: {err}");
            }
        }

        self.update_state(job_id, JobState::Cancelled, None, None)
            .await;
        self.get(job_id).await
    }

    async fn update_state(
        &self,
        job_id: &str,
        new_state: JobState,
        node: Option<String>,
        artifacts: Option<Vec<Artifact>>,
    ) {
        let now = now_epoch_ms();
        let event_artifacts = {
            let mut guard = self.jobs.write().await;
            let Some(job) = guard.get_mut(job_id) else {
                return;
            };
            if job.state == JobState::Cancelled && new_state != JobState::Cancelled {
                return;
            }
            job.state = new_state.clone();
            job.updated_at_epoch_ms = now;
            if let Some(arts) = artifacts {
                job.artifacts = arts;
            }
            job.artifacts.clone()
        };

        if let Some(tx) = self.events.read().await.get(job_id) {
            let _ = tx.send(JobEvent {
                job_id: job_id.to_string(),
                state: new_state,
                node,
                artifacts: event_artifacts,
                timestamp_epoch_ms: now,
            });
        }
    }

    async fn cleanup_abort_handle(&self, job_id: &str) {
        self.abort_handles.write().await.remove(job_id);
    }
}

fn has_user_workflow_override(model: &str) -> bool {
    let stem = model.trim().trim_end_matches(".json");
    if stem.is_empty() || !is_safe_path_segment(stem) {
        return false;
    }
    unifymem_adapters::comfyui::user_workflows_dir()
        .map(|dir| dir.join(format!("{stem}.json")).is_file())
        .unwrap_or(false)
}

fn select_template_name(kind: JobKind, model: &str) -> String {
    let lower = model.to_ascii_lowercase();
    if lower.contains("wan") || kind == JobKind::Video {
        if lower == TEMPLATE_VIDEO_WAN22_TI2V || lower.contains("wan22") || lower == "video" {
            TEMPLATE_VIDEO_WAN22_TI2V.to_string()
        } else if has_user_workflow_override(model) {
            model.to_string()
        } else {
            TEMPLATE_VIDEO_WAN22_TI2V.to_string()
        }
    } else if lower == TEMPLATE_IMAGE_MINIMAX_H3 || lower.contains("minimax") || lower == "image" {
        TEMPLATE_IMAGE_MINIMAX_H3.to_string()
    } else if has_user_workflow_override(model) {
        model.to_string()
    } else {
        TEMPLATE_IMAGE_MINIMAX_H3.to_string()
    }
}

#[cfg(test)]
pub(crate) fn select_template_name_for_test(kind: JobKind, model: &str) -> String {
    select_template_name(kind, model)
}

fn is_safe_path_segment(seg: &str) -> bool {
    !seg.is_empty()
        && !seg.contains('/')
        && !seg.contains('\\')
        && !seg.contains("..")
        && !seg.contains('\0')
}

fn sanitize_filename(raw: &str) -> String {
    let base = Path::new(raw)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("output.bin");
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "output.bin".to_string()
    } else {
        cleaned
    }
}

pub fn guess_mime_type(filename: &str) -> &'static str {
    let lower = filename.to_ascii_lowercase();
    if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else if lower.ends_with(".gif") {
        "image/gif"
    } else if lower.ends_with(".mp4") {
        "video/mp4"
    } else if lower.ends_with(".webm") {
        "video/webm"
    } else if lower.ends_with(".mov") {
        "video/quicktime"
    } else {
        "application/octet-stream"
    }
}
