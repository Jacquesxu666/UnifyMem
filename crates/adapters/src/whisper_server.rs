use crate::{
    base_offline_status, build_http_client, extract_port_from_url, AdapterError, EngineAdapter,
    EngineHealth, EngineStatus, LoadResult, ManagedWorkerSpec, UnloadResult,
};
use async_trait::async_trait;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::process::{Child, Command};
use tokio::sync::Mutex;
use unifymem_core::{Capability, EngineKind, ModelRecord, ModelState, PinPolicy};
use unifymem_monitor::now_epoch_ms;

const DEFAULT_WHISPER_SERVER_BIN: &str = "/opt/homebrew/bin/whisper-server";
const DEFAULT_FFMPEG_BIN: &str = "/opt/homebrew/bin/ffmpeg";

struct ManagedProcess {
    child: Option<Child>,
    last_used: Option<Instant>,
}

/// Managed `whisper-server` STT fallback adapter.
///
/// Supports:
/// - Detecting `/opt/homebrew/bin/whisper-server` & `/opt/homebrew/bin/ffmpeg`
/// - On-demand managed subprocess launch when a `ggml-*.bin` model path is configured
/// - Idle stop (`stop_if_idle`)
/// - Audio normalization (`ffmpeg` -> 16 kHz mono 16-bit PCM WAV)
/// - Direct forwarding when an external or mock server is already reachable on `base_url`
pub struct WhisperServerAdapter {
    base_url: String,
    port: Option<u16>,
    model_path: Option<String>,
    binary_override: Option<Option<PathBuf>>,
    ffmpeg_override: Option<Option<PathBuf>>,
    probe_client: reqwest::Client,
    inference_client: reqwest::Client,
    managed: Mutex<ManagedProcess>,
}

impl WhisperServerAdapter {
    pub fn new(base_url: &str, model_path: Option<String>) -> Self {
        let base_url = base_url.trim_end_matches('/').to_string();
        let inference_client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .read_timeout(Duration::from_secs(120))
            .pool_idle_timeout(Duration::from_secs(90))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            port: extract_port_from_url(&base_url),
            base_url,
            model_path: model_path.filter(|s| !s.trim().is_empty()),
            binary_override: None,
            ffmpeg_override: None,
            probe_client: build_http_client(1500),
            inference_client,
            managed: Mutex::new(ManagedProcess {
                child: None,
                last_used: None,
            }),
        }
    }

    /// Overrides whisper-server binary detection (useful for tests).
    pub fn with_binary_path(mut self, path: Option<PathBuf>) -> Self {
        self.binary_override = Some(path);
        self
    }

    /// Overrides ffmpeg binary detection (useful for tests).
    pub fn with_ffmpeg_path(mut self, path: Option<PathBuf>) -> Self {
        self.ffmpeg_override = Some(path);
        self
    }

    pub fn model_path(&self) -> Option<&str> {
        self.model_path.as_deref()
    }

    /// Returns true if a model path is configured and exists on disk.
    pub fn is_configured(&self) -> bool {
        self.model_path
            .as_deref()
            .map(|p| Path::new(p).is_file())
            .unwrap_or(false)
    }

    /// Locates the `whisper-server` binary (checking `/opt/homebrew/bin/whisper-server` first, then `PATH`).
    pub fn binary_path(&self) -> Option<PathBuf> {
        if let Some(over) = &self.binary_override {
            return over.clone();
        }
        detect_binary(DEFAULT_WHISPER_SERVER_BIN, "whisper-server")
    }

    /// Locates the `ffmpeg` binary (checking `/opt/homebrew/bin/ffmpeg` first, then `PATH`).
    pub fn ffmpeg_path(&self) -> Option<PathBuf> {
        if let Some(over) = &self.ffmpeg_override {
            return over.clone();
        }
        detect_binary(DEFAULT_FFMPEG_BIN, "ffmpeg")
    }

    /// Checks whether the configured `base_url` is already responding to HTTP health probes.
    async fn is_http_reachable(&self) -> bool {
        for path in ["/health", "/"] {
            if let Ok(resp) = self
                .probe_client
                .get(format!("{}{path}", self.base_url))
                .send()
                .await
            {
                if resp.status().is_success() {
                    return true;
                }
            }
        }
        false
    }

    /// Ensures `whisper-server` is running and reachable, launching a managed subprocess if needed.
    /// If `base_url` is already reachable (e.g. external service or mock test server), returns immediately.
    pub async fn ensure_started(&self) -> Result<String, AdapterError> {
        if self.is_http_reachable().await {
            let mut guard = self.managed.lock().await;
            guard.last_used = Some(Instant::now());
            return Ok(self.base_url.clone());
        }

        let model_path = self.model_path.as_deref().ok_or_else(|| {
            AdapterError::Unreachable {
                engine: EngineKind::WhisperServer,
                endpoint: self.base_url.clone(),
                message: "No whisper ggml-*.bin model path configured. Download a whisper.cpp model and set `whisper_model_path` in UnifyMem config.".to_string(),
            }
        })?;

        if !Path::new(model_path).is_file() {
            return Err(AdapterError::Unreachable {
                engine: EngineKind::WhisperServer,
                endpoint: self.base_url.clone(),
                message: format!(
                    "Configured whisper model file does not exist: `{model_path}`. Please check `whisper_model_path`."
                ),
            });
        }

        let bin = self
            .binary_path()
            .ok_or_else(|| AdapterError::Unreachable {
                engine: EngineKind::WhisperServer,
                endpoint: self.base_url.clone(),
                message:
                    "whisper-server binary not found (install via `brew install whisper-cpp`)."
                        .to_string(),
            })?;

        let port = self.port.unwrap_or(8083);

        let mut guard = self.managed.lock().await;
        if let Some(child) = guard.child.as_mut() {
            match child.try_wait() {
                Ok(None) => {
                    // Process still alive; wait briefly for HTTP readiness.
                }
                _ => {
                    guard.child = None;
                }
            }
        }

        if guard.child.is_none() {
            let child = Command::new(&bin)
                .args([
                    "--model",
                    model_path,
                    "--host",
                    "127.0.0.1",
                    "--port",
                    &port.to_string(),
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .kill_on_drop(true)
                .spawn()
                .map_err(|e| AdapterError::Unreachable {
                    engine: EngineKind::WhisperServer,
                    endpoint: self.base_url.clone(),
                    message: format!("failed to spawn `{}`: {e}", bin.display()),
                })?;
            guard.child = Some(child);
            guard.last_used = Some(Instant::now());
        }
        drop(guard);

        // Wait up to 10s for HTTP readiness, failing fast if the child exits immediately.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while tokio::time::Instant::now() < deadline {
            if self.is_http_reachable().await {
                let mut guard = self.managed.lock().await;
                guard.last_used = Some(Instant::now());
                return Ok(self.base_url.clone());
            }

            {
                let mut guard = self.managed.lock().await;
                if let Some(child) = guard.child.as_mut() {
                    if let Ok(Some(status)) = child.try_wait() {
                        let exited_child = guard.child.take();
                        let stderr_snippet = if let Some(c) = exited_child {
                            match c.wait_with_output().await {
                                Ok(out) => String::from_utf8_lossy(&out.stderr)
                                    .trim()
                                    .chars()
                                    .take(240)
                                    .collect::<String>(),
                                Err(_) => String::new(),
                            }
                        } else {
                            String::new()
                        };
                        return Err(AdapterError::Unreachable {
                            engine: EngineKind::WhisperServer,
                            endpoint: self.base_url.clone(),
                            message: format!(
                                "whisper-server exited early with {status}{}",
                                if stderr_snippet.is_empty() {
                                    String::new()
                                } else {
                                    format!(": {stderr_snippet}")
                                }
                            ),
                        });
                    }
                }
            }

            tokio::time::sleep(Duration::from_millis(150)).await;
        }

        Err(AdapterError::Unreachable {
            engine: EngineKind::WhisperServer,
            endpoint: self.base_url.clone(),
            message: "Timed out waiting for managed whisper-server to become ready".to_string(),
        })
    }

    /// Stops the managed `whisper-server` subprocess if one is currently running.
    pub async fn stop(&self) -> Result<(), AdapterError> {
        let mut guard = self.managed.lock().await;
        if let Some(mut child) = guard.child.take() {
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
        guard.last_used = None;
        Ok(())
    }

    /// Stops the managed `whisper-server` subprocess if it has been idle for at least `max_idle`.
    /// Returns `Ok(true)` if a managed process was stopped.
    pub async fn stop_if_idle(&self, max_idle: Duration) -> Result<bool, AdapterError> {
        let mut guard = self.managed.lock().await;
        let Some(last) = guard.last_used else {
            return Ok(false);
        };
        if guard.child.is_none() || last.elapsed() < max_idle {
            return Ok(false);
        }
        if let Some(mut child) = guard.child.take() {
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
        guard.last_used = None;
        Ok(true)
    }

    /// Normalizes an input audio file to 16 kHz mono 16-bit PCM WAV using `ffmpeg`.
    pub async fn normalize_audio_to_wav(
        input_path: &Path,
        output_path: &Path,
    ) -> Result<PathBuf, AdapterError> {
        let ffmpeg =
            detect_binary(DEFAULT_FFMPEG_BIN, "ffmpeg").ok_or_else(|| AdapterError::Http {
                engine: EngineKind::WhisperServer,
                message: "ffmpeg not found (install via `brew install ffmpeg`)".to_string(),
            })?;
        normalize_audio_with_ffmpeg(&ffmpeg, input_path, output_path).await
    }

    /// Transcribes uploaded audio bytes via `POST {base_url}/inference`.
    ///
    /// If `base_url` is already reachable (e.g. external service or mock server), posts directly
    /// without requiring the local `whisper-server` binary. If the input is already WAV (or ffmpeg
    /// is unavailable), sends the bytes directly; otherwise normalizes via `ffmpeg` to 16k mono WAV.
    pub async fn transcribe_audio(
        &self,
        audio_bytes: &[u8],
        filename: &str,
    ) -> Result<Value, AdapterError> {
        let base_url = self.ensure_started().await?;

        let (payload_bytes, upload_name) =
            self.prepare_audio_payload(audio_bytes, filename).await?;

        let file_part = reqwest::multipart::Part::bytes(payload_bytes)
            .file_name(upload_name)
            .mime_str("audio/wav")
            .map_err(|e| AdapterError::Http {
                engine: EngineKind::WhisperServer,
                message: e.to_string(),
            })?;
        let form = reqwest::multipart::Form::new()
            .part("file", file_part)
            .text("response_format", "json");

        let resp = self
            .inference_client
            .post(format!("{base_url}/inference"))
            .multipart(form)
            .send()
            .await
            .map_err(|e| AdapterError::Unreachable {
                engine: EngineKind::WhisperServer,
                endpoint: base_url.clone(),
                message: e.to_string(),
            })?;

        {
            let mut guard = self.managed.lock().await;
            guard.last_used = Some(Instant::now());
        }

        let status = resp.status();
        let body_text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(AdapterError::Http {
                engine: EngineKind::WhisperServer,
                message: format!("POST /inference returned HTTP {status}: {body_text}"),
            });
        }

        match serde_json::from_str::<Value>(&body_text) {
            Ok(val) => Ok(val),
            Err(_) => Ok(serde_json::json!({ "text": body_text.trim() })),
        }
    }

    async fn prepare_audio_payload(
        &self,
        audio_bytes: &[u8],
        filename: &str,
    ) -> Result<(Vec<u8>, String), AdapterError> {
        let safe_name = Path::new(filename)
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("audio.wav");

        let is_wav =
            looks_like_wav(audio_bytes) || safe_name.to_ascii_lowercase().ends_with(".wav");

        if is_wav {
            return Ok((audio_bytes.to_vec(), safe_name.to_string()));
        }

        let Some(ffmpeg) = self.ffmpeg_path() else {
            // If ffmpeg is absent, pass through raw bytes rather than hard-failing mock servers.
            return Ok((audio_bytes.to_vec(), safe_name.to_string()));
        };

        let tmp_dir =
            std::env::temp_dir().join(format!("unifymem-whisper-{}", uuid::Uuid::new_v4()));
        tokio::fs::create_dir_all(&tmp_dir)
            .await
            .map_err(|e| AdapterError::Http {
                engine: EngineKind::WhisperServer,
                message: format!("failed to create temp audio dir: {e}"),
            })?;

        let in_path = tmp_dir.join(safe_name);
        let out_path = tmp_dir.join("normalized.wav");
        let write_res = tokio::fs::write(&in_path, audio_bytes).await;
        if let Err(e) = write_res {
            let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
            return Err(AdapterError::Http {
                engine: EngineKind::WhisperServer,
                message: format!("failed to write temp audio input: {e}"),
            });
        }

        let norm_res = normalize_audio_with_ffmpeg(&ffmpeg, &in_path, &out_path).await;
        let bytes_res = match norm_res {
            Ok(wav_path) => tokio::fs::read(&wav_path)
                .await
                .map_err(|e| AdapterError::Http {
                    engine: EngineKind::WhisperServer,
                    message: format!("failed reading normalized wav: {e}"),
                }),
            Err(err) => Err(err),
        };
        let _ = tokio::fs::remove_dir_all(&tmp_dir).await;

        let wav_bytes = bytes_res?;
        Ok((wav_bytes, "normalized.wav".to_string()))
    }

    fn build_model_record(&self, state: ModelState) -> ModelRecord {
        let model_name = self
            .model_path
            .as_deref()
            .and_then(|p| Path::new(p).file_name().and_then(|n| n.to_str()))
            .unwrap_or("whisper-local")
            .to_string();

        let file_size = self
            .model_path
            .as_deref()
            .and_then(|p| std::fs::metadata(p).ok())
            .map(|m| m.len())
            .unwrap_or(0);

        let mut capabilities = BTreeSet::new();
        capabilities.insert(Capability::Stt);

        let mut metadata = BTreeMap::new();
        if let Some(p) = &self.model_path {
            metadata.insert("model_path".to_string(), p.clone());
        }
        metadata.insert(
            "ffmpeg_available".to_string(),
            self.ffmpeg_path().is_some().to_string(),
        );

        ModelRecord {
            id: format!("whisper_server:{model_name}"),
            name: model_name,
            engine: EngineKind::WhisperServer,
            state,
            size_bytes: file_size,
            vram_bytes: 0,
            ram_bytes: if state == ModelState::Loaded {
                file_size
            } else {
                0
            },
            pid: None,
            port: self.port,
            endpoint: Some(self.base_url.clone()),
            pin_policy: PinPolicy::Normal,
            last_used_epoch_ms: now_epoch_ms(),
            context_length: None,
            quantization: None,
            family: Some("whisper.cpp".to_string()),
            unload_supported: true,
            capabilities,
            est_load_bytes: Some(if file_size > 0 {
                file_size
            } else {
                1024 * 1024 * 1024
            }),
            max_context: None,
            metadata,
        }
    }
}

#[async_trait]
impl EngineAdapter for WhisperServerAdapter {
    fn kind(&self) -> EngineKind {
        EngineKind::WhisperServer
    }

    fn name(&self) -> &str {
        "whisper-server"
    }

    fn endpoint(&self) -> &str {
        &self.base_url
    }

    fn port(&self) -> Option<u16> {
        self.port
    }

    async fn probe(&self) -> EngineStatus {
        let binary_found = self.binary_path().is_some();
        let ffmpeg_found = self.ffmpeg_path().is_some();
        let reachable = self.is_http_reachable().await;

        if reachable {
            let model = self.build_model_record(ModelState::Loaded);
            return EngineStatus {
                engine: EngineKind::WhisperServer,
                name: self.name().to_string(),
                endpoint: self.base_url.clone(),
                port: self.port,
                health: EngineHealth::Online,
                version: None,
                binary_found,
                process_pid: None,
                rss_bytes: 0,
                loaded_model_count: 1,
                available_model_count: 1,
                models: vec![model],
                detail: if ffmpeg_found {
                    None
                } else {
                    Some(
                        "ffmpeg not detected; non-WAV uploads will not be auto-converted"
                            .to_string(),
                    )
                },
            };
        }

        match self.model_path.as_deref() {
            None => base_offline_status(
                EngineKind::WhisperServer,
                self.name(),
                &self.base_url,
                self.port,
                binary_found,
                Some(format!(
                    "No whisper model configured. Set `whisper_model_path` to a ggml-*.bin file to enable STT fallback (whisper-server: {}, ffmpeg: {}).",
                    if binary_found { "found" } else { "missing" },
                    if ffmpeg_found { "found" } else { "missing" },
                )),
            ),
            Some(path) if !Path::new(path).is_file() => base_offline_status(
                EngineKind::WhisperServer,
                self.name(),
                &self.base_url,
                self.port,
                binary_found,
                Some(format!(
                    "Configured whisper model file not found at `{path}`. Download a ggml-*.bin file or update `whisper_model_path`."
                )),
            ),
            Some(_) => {
                let model = self.build_model_record(ModelState::Available);
                EngineStatus {
                    engine: EngineKind::WhisperServer,
                    name: self.name().to_string(),
                    endpoint: self.base_url.clone(),
                    port: self.port,
                    health: EngineHealth::Offline,
                    version: None,
                    binary_found,
                    process_pid: None,
                    rss_bytes: 0,
                    loaded_model_count: 0,
                    available_model_count: 1,
                    models: vec![model],
                    detail: Some(if binary_found {
                        "Standby (on-demand): whisper-server will start automatically when STT fallback is invoked.".to_string()
                    } else {
                        "Whisper model configured, but whisper-server binary was not found on PATH.".to_string()
                    }),
                }
            }
        }
    }

    async fn list_models(&self) -> Result<Vec<ModelRecord>, AdapterError> {
        if self.is_http_reachable().await {
            Ok(vec![self.build_model_record(ModelState::Loaded)])
        } else if self.is_configured() {
            Ok(vec![self.build_model_record(ModelState::Available)])
        } else {
            Ok(Vec::new())
        }
    }

    async fn load_model(&self, model_id: &str) -> Result<LoadResult, AdapterError> {
        self.ensure_started().await?;
        Ok(LoadResult {
            engine: EngineKind::WhisperServer,
            model_id: model_id.to_string(),
            success: true,
            method: "whisper_server_managed_start".to_string(),
            message: format!("whisper-server ready at {}", self.base_url),
        })
    }

    async fn unload_model(&self, model_id: &str) -> Result<UnloadResult, AdapterError> {
        let had_child = {
            let guard = self.managed.lock().await;
            guard.child.is_some()
        };
        self.stop().await?;
        Ok(UnloadResult {
            engine: EngineKind::WhisperServer,
            model_id: model_id.to_string(),
            success: true,
            method: "whisper_server_stop".to_string(),
            message: if had_child {
                "Stopped managed whisper-server subprocess".to_string()
            } else {
                "No managed whisper-server subprocess was running".to_string()
            },
        })
    }

    async fn is_ready(&self, _model_id: &str) -> bool {
        self.is_http_reachable().await
    }

    fn worker_spec(&self) -> Option<ManagedWorkerSpec> {
        let bin = self.binary_path()?;
        let model_path = self.model_path.as_ref()?;
        let port = self.port.unwrap_or(8083);
        Some(ManagedWorkerSpec {
            engine: EngineKind::WhisperServer,
            name: self.name().to_string(),
            command: bin.to_string_lossy().to_string(),
            args: vec![
                "--model".to_string(),
                model_path.clone(),
                "--host".to_string(),
                "127.0.0.1".to_string(),
                "--port".to_string(),
                port.to_string(),
            ],
            host: "127.0.0.1".to_string(),
            port,
            env: BTreeMap::new(),
        })
    }
}

fn detect_binary(preferred_path: &str, name: &str) -> Option<PathBuf> {
    let preferred = Path::new(preferred_path);
    if preferred.is_file() {
        return Some(preferred.to_path_buf());
    }
    let output = std::process::Command::new("which")
        .arg(name)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let resolved = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if resolved.is_empty() {
        None
    } else {
        Some(PathBuf::from(resolved))
    }
}

fn looks_like_wav(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE"
}

async fn normalize_audio_with_ffmpeg(
    ffmpeg_bin: &Path,
    input_path: &Path,
    output_path: &Path,
) -> Result<PathBuf, AdapterError> {
    let output = Command::new(ffmpeg_bin)
        .args([
            "-y",
            "-i",
            &input_path.to_string_lossy(),
            "-ar",
            "16000",
            "-ac",
            "1",
            "-c:a",
            "pcm_s16le",
            &output_path.to_string_lossy(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .await
        .map_err(|e| AdapterError::Http {
            engine: EngineKind::WhisperServer,
            message: format!("failed running ffmpeg: {e}"),
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(AdapterError::Http {
            engine: EngineKind::WhisperServer,
            message: format!(
                "ffmpeg audio normalization failed ({}): {}",
                output.status,
                stderr.trim()
            ),
        });
    }

    Ok(output_path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        http::StatusCode,
        routing::{get, post},
        Json, Router,
    };

    async fn spawn_mock_whisper() -> String {
        let app = Router::new()
            .route("/health", get(|| async { (StatusCode::OK, "ok") }))
            .route(
                "/inference",
                post(|body: bytes::Bytes| async move {
                    let has_wav = body.windows(4).any(|w| w == b"RIFF");
                    Json(serde_json::json!({
                        "text": if has_wav { "hello from mock whisper" } else { "raw audio received" }
                    }))
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn unconfigured_whisper_reports_safe_offline_detail() {
        // Use an unreachable ephemeral port (bind & drop).
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);

        let adapter = WhisperServerAdapter::new(&format!("http://127.0.0.1:{port}"), None)
            .with_binary_path(Some(PathBuf::from("/opt/homebrew/bin/whisper-server")))
            .with_ffmpeg_path(Some(PathBuf::from("/opt/homebrew/bin/ffmpeg")));

        let status = adapter.probe().await;
        assert_eq!(status.engine, EngineKind::WhisperServer);
        assert_eq!(status.health, EngineHealth::Offline);
        assert!(status.models.is_empty());
        assert!(status
            .detail
            .as_deref()
            .unwrap_or("")
            .contains("whisper_model_path"));

        let err = adapter.ensure_started().await.unwrap_err();
        assert!(err.to_string().contains("whisper_model_path"));
    }

    #[tokio::test]
    async fn configured_model_file_reports_standby_stt_capability() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);

        let tmp = std::env::temp_dir().join(format!("ggml-tiny-{}.bin", uuid::Uuid::new_v4()));
        std::fs::write(&tmp, vec![0u8; 64]).unwrap();

        let adapter = WhisperServerAdapter::new(
            &format!("http://127.0.0.1:{port}"),
            Some(tmp.to_string_lossy().to_string()),
        )
        .with_binary_path(Some(PathBuf::from("/opt/homebrew/bin/whisper-server")))
        .with_ffmpeg_path(Some(PathBuf::from("/opt/homebrew/bin/ffmpeg")));

        assert!(adapter.is_configured());
        let status = adapter.probe().await;
        assert_eq!(status.health, EngineHealth::Offline);
        assert_eq!(status.models.len(), 1);
        assert_eq!(status.models[0].state, ModelState::Available);
        assert!(status.models[0].has_capability(Capability::Stt));
        assert!(adapter.worker_spec().is_some());

        let _ = std::fs::remove_file(&tmp);
    }

    #[tokio::test]
    async fn transcribe_posts_directly_to_reachable_mock_server() {
        let url = spawn_mock_whisper().await;
        let adapter = WhisperServerAdapter::new(&url, None)
            .with_binary_path(None)
            .with_ffmpeg_path(None);

        let status = adapter.probe().await;
        assert_eq!(status.health, EngineHealth::Online);
        assert_eq!(status.loaded_model_count, 1);
        assert!(status.models[0].has_capability(Capability::Stt));

        let wav_header = b"RIFF\x24\x00\x00\x00WAVEfmt ";
        let result = adapter
            .transcribe_audio(wav_header, "sample.wav")
            .await
            .unwrap();
        assert_eq!(result["text"], "hello from mock whisper");
    }

    #[tokio::test]
    async fn normalize_audio_invokes_ffmpeg_command_correctly() {
        // Use a tiny shell script mock for ffmpeg in tempdir so tests stay hermetically isolated.
        let dir =
            std::env::temp_dir().join(format!("unifymem-ffmpeg-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake_ffmpeg = dir.join("fake_ffmpeg.sh");
        let input = dir.join("input.m4a");
        let output = dir.join("out.wav");

        std::fs::write(&input, b"FAKE_M4A").unwrap();
        std::fs::write(
            &fake_ffmpeg,
            "#!/bin/sh\n# Copy args into last arg output file\nout=\"\"\nfor a in \"$@\"; do out=\"$a\"; done\nprintf 'RIFF0000WAVE:%s' \"$*\" > \"$out\"\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&fake_ffmpeg).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&fake_ffmpeg, perms).unwrap();
        }

        let produced = normalize_audio_with_ffmpeg(&fake_ffmpeg, &input, &output)
            .await
            .unwrap();
        assert_eq!(produced, output);
        let content = std::fs::read_to_string(&output).unwrap();
        assert!(content.contains("-ar 16000"));
        assert!(content.contains("-ac 1"));
        assert!(content.contains("pcm_s16le"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn stop_if_idle_handles_no_managed_child_safely() {
        let adapter = WhisperServerAdapter::new("http://127.0.0.1:8083", None);
        let stopped = adapter.stop_if_idle(Duration::from_secs(0)).await.unwrap();
        assert!(!stopped);
        let unload = adapter.unload_model("whisper_server:local").await.unwrap();
        assert!(unload.success);
    }
}
