pub mod assets;
pub mod comfyui;
pub mod custom_worker;
pub mod fingerprint;
pub mod llama_server;
pub mod lmstudio;
pub mod mlx;
pub mod ollama;
pub mod omlx;
pub mod openai_compat;
pub mod screen_capture;
pub mod supervisor;
pub mod whisper_server;

pub use assets::{
    allowed_asset_root_paths, default_asset_roots, delete_model_asset, scan_model_assets,
    scan_roots, AssetInventory, ModelAsset,
};
pub use comfyui::ComfyUiAdapter;
pub use custom_worker::CustomWorkerAdapter;
pub use fingerprint::{
    default_discovery_ports, discover_local_services, fingerprint_url, DiscoveredService,
    ServiceFingerprint,
};
pub use llama_server::LlamaServerAdapter;
pub use lmstudio::LmStudioAdapter;
pub use mlx::MlxAdapter;
pub use ollama::OllamaAdapter;
pub use omlx::OmlxAdapter;
pub use openai_compat::OpenAiCompatAdapter;
pub use supervisor::{ManagedWorkerStatus, ProcessSupervisor};
pub use whisper_server::WhisperServerAdapter;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;
use thiserror::Error;
use tokio::task::JoinSet;
use unifymem_core::{EngineKind, ModelRecord, SecretStore, UnifyMemConfig};

#[derive(Debug, Error)]
pub enum AdapterError {
    #[error("engine `{engine}` is unreachable at {endpoint}: {message}")]
    Unreachable {
        engine: EngineKind,
        endpoint: String,
        message: String,
    },
    #[error("load not supported for engine `{engine}` model `{model_id}`: {reason}")]
    LoadUnsupported {
        engine: EngineKind,
        model_id: String,
        reason: String,
    },
    #[error("unload not supported for engine `{engine}` model `{model_id}`: {reason}")]
    UnloadUnsupported {
        engine: EngineKind,
        model_id: String,
        reason: String,
    },
    #[error("http error for `{engine}`: {message}")]
    Http { engine: EngineKind, message: String },
    #[error("parse error for `{engine}`: {message}")]
    Parse { engine: EngineKind, message: String },
    #[error("no adapter registered for engine `{0}`")]
    NotFound(EngineKind),
}

/// Health classification for a local inference engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EngineHealth {
    Online,
    Degraded,
    #[default]
    Offline,
}

/// Aggregated status reported by probing an engine adapter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EngineStatus {
    pub engine: EngineKind,
    pub name: String,
    pub endpoint: String,
    pub port: Option<u16>,
    pub health: EngineHealth,
    pub version: Option<String>,
    pub binary_found: bool,
    pub process_pid: Option<u32>,
    pub rss_bytes: u64,
    pub loaded_model_count: usize,
    pub available_model_count: usize,
    pub models: Vec<ModelRecord>,
    pub detail: Option<String>,
}

/// Outcome of requesting a model load / preload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoadResult {
    pub engine: EngineKind,
    pub model_id: String,
    pub success: bool,
    pub method: String,
    pub message: String,
}

/// Outcome of requesting a graceful model unload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnloadResult {
    pub engine: EngineKind,
    pub model_id: String,
    pub success: bool,
    pub method: String,
    pub message: String,
}

/// Specification for launching or supervising a managed local engine worker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManagedWorkerSpec {
    pub engine: EngineKind,
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

/// Unified interface implemented by every local model engine adapter.
#[async_trait]
pub trait EngineAdapter: Send + Sync {
    fn kind(&self) -> EngineKind;
    fn name(&self) -> &str;
    fn endpoint(&self) -> &str;
    fn port(&self) -> Option<u16>;

    /// Performs a read-only probe of engine health, version, and models.
    async fn probe(&self) -> EngineStatus;

    /// Lists discovered models (loaded and available) from this engine.
    async fn list_models(&self) -> Result<Vec<ModelRecord>, AdapterError>;

    /// Requests a model load / warm-up on this engine.
    async fn load_model(&self, model_id: &str) -> Result<LoadResult, AdapterError> {
        Err(AdapterError::LoadUnsupported {
            engine: self.kind(),
            model_id: model_id.to_string(),
            reason: format!("{} does not support explicit model loading", self.name()),
        })
    }

    /// Requests a graceful unload of the given model ID.
    async fn unload_model(&self, model_id: &str) -> Result<UnloadResult, AdapterError>;

    /// Returns true if the given model is ready to accept inference requests.
    async fn is_ready(&self, _model_id: &str) -> bool {
        true
    }

    /// Optional `Authorization` header value for upstream requests (e.g. `Bearer <key>`).
    fn auth_header(&self) -> Option<String> {
        None
    }

    /// Optional managed worker launch specification (for llama-server / MLX / whisper-server).
    fn worker_spec(&self) -> Option<ManagedWorkerSpec> {
        None
    }
}

pub(crate) fn build_http_client(timeout_ms: u64) -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_millis(timeout_ms))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

pub(crate) fn extract_port_from_url(url: &str) -> Option<u16> {
    let without_scheme = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
        .unwrap_or(url);
    let authority = without_scheme.split('/').next()?;
    let port_str = authority.rsplit(':').next()?;
    port_str.parse::<u16>().ok()
}

pub(crate) fn find_binary(bin: &str) -> bool {
    Command::new("which")
        .arg(bin)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub(crate) fn strip_engine_prefix(model_id: &str, engine: EngineKind) -> String {
    let colon_prefix = format!("{}:", engine.as_str());
    let slash_prefix = format!("{}/", engine.as_str());
    model_id
        .strip_prefix(&colon_prefix)
        .or_else(|| model_id.strip_prefix(&slash_prefix))
        .unwrap_or(model_id)
        .to_string()
}

pub(crate) fn base_offline_status(
    engine: EngineKind,
    name: &str,
    endpoint: &str,
    port: Option<u16>,
    binary_found: bool,
    detail: Option<String>,
) -> EngineStatus {
    EngineStatus {
        engine,
        name: name.to_string(),
        endpoint: endpoint.to_string(),
        port,
        health: EngineHealth::Offline,
        version: None,
        binary_found,
        process_pid: None,
        rss_bytes: 0,
        loaded_model_count: 0,
        available_model_count: 0,
        models: Vec::new(),
        detail,
    }
}

/// Registry holding all configured engine adapters.
pub struct AdapterRegistry {
    adapters: Vec<Arc<dyn EngineAdapter>>,
}

impl AdapterRegistry {
    pub fn new(adapters: Vec<Arc<dyn EngineAdapter>>) -> Self {
        Self { adapters }
    }

    pub fn from_config(config: &UnifyMemConfig) -> Self {
        Self::from_config_with_secrets(config, SecretStore::system())
    }

    pub fn from_config_with_secrets(config: &UnifyMemConfig, secrets: SecretStore) -> Self {
        let mut adapters: Vec<Arc<dyn EngineAdapter>> = vec![
            Arc::new(OllamaAdapter::new(&config.ollama_url)),
            Arc::new(OmlxAdapter::new(
                &config.omlx_url,
                config.omlx_credential_ref.clone(),
                secrets.clone(),
            )),
            Arc::new(LmStudioAdapter::new(&config.lmstudio_url)),
            Arc::new(LlamaServerAdapter::new(&config.llama_server_url)),
            Arc::new(MlxAdapter::new(&config.mlx_url)),
            Arc::new(ComfyUiAdapter::new(&config.comfyui_url)),
            Arc::new(WhisperServerAdapter::new(
                "http://127.0.0.1:8083",
                config.whisper_model_path.clone(),
            )),
        ];

        for ep in &config.openai_compat_endpoints {
            if ep.enabled {
                adapters.push(Arc::new(OpenAiCompatAdapter::new(
                    &ep.name,
                    &ep.url,
                    ep.credential_ref.clone(),
                    secrets.clone(),
                )));
            }
        }

        for worker in &config.custom_workers {
            if worker.enabled {
                adapters.push(Arc::new(CustomWorkerAdapter::new(worker.clone())));
            }
        }

        Self { adapters }
    }

    pub fn adapters(&self) -> &[Arc<dyn EngineAdapter>] {
        &self.adapters
    }

    pub fn adapter_for(&self, engine: EngineKind) -> Option<Arc<dyn EngineAdapter>> {
        self.adapters.iter().find(|a| a.kind() == engine).cloned()
    }

    pub fn adapter_for_port(&self, port: u16) -> Option<Arc<dyn EngineAdapter>> {
        self.adapters
            .iter()
            .find(|a| a.port() == Some(port))
            .cloned()
    }

    pub fn tracked_ports(&self) -> Vec<u16> {
        let mut ports: Vec<u16> = self.adapters.iter().filter_map(|a| a.port()).collect();
        ports.sort_unstable();
        ports.dedup();
        ports
    }

    /// Probes all adapters concurrently and enriches statuses with live process RSS.
    pub async fn probe_all(&self) -> Vec<EngineStatus> {
        let mut set = JoinSet::new();
        for (idx, adapter) in self.adapters.iter().cloned().enumerate() {
            set.spawn(async move { (idx, adapter.probe().await) });
        }

        let mut indexed = Vec::with_capacity(self.adapters.len());
        while let Some(res) = set.join_next().await {
            if let Ok(pair) = res {
                indexed.push(pair);
            }
        }
        indexed.sort_by_key(|(idx, _)| *idx);

        let ports = self.tracked_ports();
        let proc_infos = unifymem_monitor::inspect_port_processes(&ports).unwrap_or_default();

        indexed
            .into_iter()
            .map(|(_, mut status)| {
                if let Some(port) = status.port {
                    if let Some(info) = proc_infos.iter().find(|p| p.port == port) {
                        status.process_pid = Some(info.pid);
                        status.rss_bytes = info.rss_bytes;
                        if status.health == EngineHealth::Offline {
                            status.health = EngineHealth::Degraded;
                            status.detail = Some(format!(
                                "Process {} (PID {}) listening on port {} but HTTP probe did not return OK",
                                info.name, info.pid, port
                            ));
                        }
                        for model in &mut status.models {
                            if model.pid.is_none() {
                                model.pid = Some(info.pid);
                            }
                            if model.ram_bytes == 0 && model.vram_bytes == 0 && model.is_resident() {
                                model.ram_bytes = info.rss_bytes;
                            }
                        }
                    }
                }
                status
            })
            .collect()
    }

    /// Collects all discovered models across all engines.
    pub async fn discover_all_models(&self) -> Vec<ModelRecord> {
        self.probe_all()
            .await
            .into_iter()
            .flat_map(|s| s.models)
            .collect()
    }

    /// Dispatches a load/preload request to the matching engine adapter.
    pub async fn load_model(
        &self,
        engine: EngineKind,
        model_id: &str,
    ) -> Result<LoadResult, AdapterError> {
        let adapter = self
            .adapter_for(engine)
            .ok_or(AdapterError::NotFound(engine))?;
        adapter.load_model(model_id).await
    }

    /// Dispatches a load/preload request to the adapter listening on `port`.
    pub async fn load_by_port(
        &self,
        port: u16,
        model_id: &str,
    ) -> Result<LoadResult, AdapterError> {
        let adapter = self
            .adapter_for_port(port)
            .ok_or_else(|| AdapterError::Unreachable {
                engine: EngineKind::CustomWorker,
                endpoint: format!("http://127.0.0.1:{port}"),
                message: format!("no adapter registered for port {port}"),
            })?;
        adapter.load_model(model_id).await
    }

    /// Dispatches a graceful unload request to the matching engine adapter.
    pub async fn unload_model(
        &self,
        engine: EngineKind,
        model_id: &str,
    ) -> Result<UnloadResult, AdapterError> {
        let adapter = self
            .adapter_for(engine)
            .ok_or(AdapterError::NotFound(engine))?;
        adapter.unload_model(model_id).await
    }

    /// Dispatches a graceful unload request to the adapter listening on `port`.
    pub async fn unload_by_port(
        &self,
        port: u16,
        model_id: &str,
    ) -> Result<UnloadResult, AdapterError> {
        let adapter = self
            .adapter_for_port(port)
            .ok_or_else(|| AdapterError::Unreachable {
                engine: EngineKind::CustomWorker,
                endpoint: format!("http://127.0.0.1:{port}"),
                message: format!("no adapter registered for port {port}"),
            })?;
        adapter.unload_model(model_id).await
    }

    pub fn auth_header_for(&self, engine: EngineKind, port: Option<u16>) -> Option<String> {
        if let Some(p) = port {
            if let Some(a) = self.adapter_for_port(p) {
                return a.auth_header();
            }
        }
        self.adapter_for(engine)?.auth_header()
    }

    pub fn endpoint_for(&self, engine: EngineKind) -> Option<String> {
        self.adapters
            .iter()
            .find(|a| a.kind() == engine)
            .map(|a| a.endpoint().to_string())
    }

    pub fn endpoint_for_port(&self, port: u16) -> Option<String> {
        self.adapters
            .iter()
            .find(|a| a.port() == Some(port))
            .map(|a| a.endpoint().to_string())
    }
}

fn parse_engine_prefix(prefix: &str) -> Option<EngineKind> {
    match prefix {
        "ollama" => Some(EngineKind::Ollama),
        "omlx" => Some(EngineKind::Omlx),
        "openai_compat" | "openai-compat" | "strata" => Some(EngineKind::OpenAiCompat),
        "lm_studio" | "lmstudio" => Some(EngineKind::LmStudio),
        "llama_server" | "llama-server" => Some(EngineKind::LlamaServer),
        "mlx" => Some(EngineKind::Mlx),
        "comfy_ui" | "comfyui" => Some(EngineKind::ComfyUi),
        "whisper_server" | "whisper-server" | "whisper" => Some(EngineKind::WhisperServer),
        "custom_worker" | "custom" => Some(EngineKind::CustomWorker),
        _ => None,
    }
}

/// Resolves a client-supplied model identifier into `(engine, upstream_model_name, optional_port)`.
///
/// Supports:
/// - `engine/model` (canonical OpenAI-style ID used by UnifyMem UI, e.g. `ollama/qwen3:8b`, `omlx/Qwen4-35B`, `custom_worker/8000/tts`)
/// - `engine:model` (legacy colon delimiter, e.g. `ollama:qwen3:8b`, `custom_worker:8000:tts`)
/// - unprefixed `model` lookup against `discovered` models (matching `name` or `id`).
pub fn resolve_model_engine(
    model_id: &str,
    discovered: &[ModelRecord],
) -> Option<(EngineKind, String, Option<u16>)> {
    // 1. Slash-delimited: `engine/model` or `custom_worker/port/model`
    if let Some((prefix, rest)) = model_id.split_once('/') {
        if let Some(engine) = parse_engine_prefix(prefix) {
            if engine == EngineKind::CustomWorker || engine == EngineKind::OpenAiCompat {
                if let Some((port_str, inner)) = rest.split_once('/') {
                    if let Ok(port) = port_str.parse::<u16>() {
                        return Some((engine, inner.to_string(), Some(port)));
                    }
                }
                if engine == EngineKind::CustomWorker {
                    if let Ok(port) = rest.parse::<u16>() {
                        return Some((engine, rest.to_string(), Some(port)));
                    }
                }
            }
            let port = discovered
                .iter()
                .find(|m| m.engine == engine && (m.name == rest || m.id == model_id))
                .and_then(|m| m.port);
            return Some((engine, rest.to_string(), port));
        }
    }

    // 2. Colon-delimited: `engine:model` or `custom_worker:port:model`
    if let Some((prefix, rest)) = model_id.split_once(':') {
        if let Some(engine) = parse_engine_prefix(prefix) {
            if engine == EngineKind::CustomWorker {
                if let Some((port_str, inner)) = rest.split_once(':') {
                    if let Ok(port) = port_str.parse::<u16>() {
                        return Some((engine, inner.to_string(), Some(port)));
                    }
                }
                if let Ok(port) = rest.parse::<u16>() {
                    return Some((engine, rest.to_string(), Some(port)));
                }
            }
            let port = discovered
                .iter()
                .find(|m| m.engine == engine && (m.name == rest || m.id == model_id))
                .and_then(|m| m.port);
            return Some((engine, rest.to_string(), port));
        }
    }

    // 3. Unprefixed lookup against discovered models
    if let Some(m) = discovered
        .iter()
        .find(|m| m.name == model_id || m.id == model_id)
    {
        return Some((m.engine, m.name.clone(), m.port));
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use unifymem_core::{ModelState, PinPolicy};

    struct MockPortAdapter {
        port: u16,
        name: String,
    }

    #[async_trait]
    impl EngineAdapter for MockPortAdapter {
        fn kind(&self) -> EngineKind {
            EngineKind::CustomWorker
        }
        fn name(&self) -> &str {
            &self.name
        }
        fn endpoint(&self) -> &str {
            "http://127.0.0.1"
        }
        fn port(&self) -> Option<u16> {
            Some(self.port)
        }
        async fn probe(&self) -> EngineStatus {
            base_offline_status(
                EngineKind::CustomWorker,
                &self.name,
                self.endpoint(),
                Some(self.port),
                true,
                None,
            )
        }
        async fn list_models(&self) -> Result<Vec<ModelRecord>, AdapterError> {
            Ok(Vec::new())
        }
        async fn unload_model(&self, model_id: &str) -> Result<UnloadResult, AdapterError> {
            Ok(UnloadResult {
                engine: EngineKind::CustomWorker,
                model_id: model_id.to_string(),
                success: true,
                method: format!("mock_port_{}", self.port),
                message: format!("unloaded from {}", self.name),
            })
        }
    }

    #[test]
    fn extract_port_works() {
        assert_eq!(extract_port_from_url("http://127.0.0.1:11434"), Some(11434));
        assert_eq!(
            extract_port_from_url("http://localhost:8188/api"),
            Some(8188)
        );
        assert_eq!(extract_port_from_url("https://example.com"), None);
    }

    #[test]
    fn registry_builds_all_default_adapters() {
        let cfg = UnifyMemConfig::default();
        let reg = AdapterRegistry::from_config_with_secrets(&cfg, SecretStore::in_memory());
        // 7 built-in (ollama, omlx, lmstudio, llama-server, mlx, comfyui, whisper-server) + 1 default openai_compat (strata 8080)
        assert_eq!(reg.adapters().len(), 8);
        assert!(reg.tracked_ports().contains(&11434));
        assert!(reg.tracked_ports().contains(&8001));
        assert!(reg.tracked_ports().contains(&8080));
        assert!(reg.tracked_ports().contains(&8188));
        assert!(!reg.tracked_ports().contains(&8000));
    }

    #[test]
    fn resolves_slash_colon_and_unprefixed_model_ids() {
        let discovered = vec![
            ModelRecord {
                id: "ollama:qwen3:8b".to_string(),
                name: "qwen3:8b".to_string(),
                engine: EngineKind::Ollama,
                state: ModelState::Loaded,
                size_bytes: 0,
                vram_bytes: 0,
                ram_bytes: 0,
                pid: None,
                port: Some(11434),
                endpoint: None,
                pin_policy: PinPolicy::Normal,
                last_used_epoch_ms: 0,
                context_length: None,
                quantization: None,
                family: None,
                unload_supported: true,
                capabilities: std::collections::BTreeSet::new(),
                est_load_bytes: None,
                max_context: None,
                metadata: BTreeMap::new(),
            },
            ModelRecord {
                id: "mlx:llama-3.2-3b".to_string(),
                name: "llama-3.2-3b".to_string(),
                engine: EngineKind::Mlx,
                state: ModelState::Loaded,
                size_bytes: 0,
                vram_bytes: 0,
                ram_bytes: 0,
                pid: None,
                port: Some(8082),
                endpoint: None,
                pin_policy: PinPolicy::Normal,
                last_used_epoch_ms: 0,
                context_length: None,
                quantization: None,
                family: None,
                unload_supported: false,
                capabilities: std::collections::BTreeSet::new(),
                est_load_bytes: None,
                max_context: None,
                metadata: BTreeMap::new(),
            },
        ];

        assert_eq!(
            resolve_model_engine("ollama/qwen3:8b", &discovered),
            Some((EngineKind::Ollama, "qwen3:8b".to_string(), Some(11434)))
        );
        assert_eq!(
            resolve_model_engine("omlx/Qwen4-35B", &discovered),
            Some((EngineKind::Omlx, "Qwen4-35B".to_string(), None))
        );
        assert_eq!(
            resolve_model_engine("openai_compat/8080/Qwen3.8-Flash", &discovered),
            Some((
                EngineKind::OpenAiCompat,
                "Qwen3.8-Flash".to_string(),
                Some(8080)
            ))
        );
        assert_eq!(
            resolve_model_engine("whisper_server/large-v3", &discovered),
            Some((EngineKind::WhisperServer, "large-v3".to_string(), None))
        );
        assert_eq!(
            resolve_model_engine("llama-3.2-3b", &discovered),
            Some((EngineKind::Mlx, "llama-3.2-3b".to_string(), Some(8082)))
        );
        assert_eq!(resolve_model_engine("nonexistent-model", &discovered), None);
    }

    #[tokio::test]
    async fn unload_by_port_disambiguates_custom_workers() {
        let reg = AdapterRegistry::new(vec![
            Arc::new(MockPortAdapter {
                port: 8000,
                name: "tts-worker".to_string(),
            }),
            Arc::new(MockPortAdapter {
                port: 8001,
                name: "speech-worker".to_string(),
            }),
        ]);

        let res_8001 = reg.unload_by_port(8001, "whisper").await.unwrap();
        assert_eq!(res_8001.method, "mock_port_8001");
        assert!(res_8001.message.contains("speech-worker"));

        let res_8000 = reg.unload_by_port(8000, "qwen-tts").await.unwrap();
        assert_eq!(res_8000.method, "mock_port_8000");
        assert!(res_8000.message.contains("tts-worker"));

        assert!(reg.unload_by_port(9999, "missing").await.is_err());
    }
}
