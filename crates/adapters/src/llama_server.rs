use crate::{
    base_offline_status, build_http_client, extract_port_from_url, find_binary, AdapterError,
    EngineAdapter, EngineHealth, EngineStatus, ManagedWorkerSpec, UnloadResult,
};
use async_trait::async_trait;
use serde::Deserialize;
use std::collections::BTreeMap;
use unifymem_core::{EngineKind, ModelRecord, ModelState, PinPolicy};
use unifymem_monitor::now_epoch_ms;

pub struct LlamaServerAdapter {
    base_url: String,
    port: Option<u16>,
    client: reqwest::Client,
}

impl LlamaServerAdapter {
    pub fn new(base_url: &str) -> Self {
        let base_url = base_url.trim_end_matches('/').to_string();
        Self {
            port: extract_port_from_url(&base_url),
            base_url,
            client: build_http_client(1500),
        }
    }
}

#[async_trait]
impl EngineAdapter for LlamaServerAdapter {
    fn kind(&self) -> EngineKind {
        EngineKind::LlamaServer
    }

    fn name(&self) -> &str {
        "llama-server"
    }

    fn endpoint(&self) -> &str {
        &self.base_url
    }

    fn port(&self) -> Option<u16> {
        self.port
    }

    async fn probe(&self) -> EngineStatus {
        let binary_found = find_binary("llama-server");
        let health_ok = self
            .client
            .get(format!("{}/health", self.base_url))
            .send()
            .await
            .map(|r| r.status().is_success())
            .unwrap_or(false);

        if !health_ok {
            return base_offline_status(
                EngineKind::LlamaServer,
                self.name(),
                &self.base_url,
                self.port,
                binary_found,
                Some("Health endpoint unreachable".to_string()),
            );
        }

        let models = self.list_models().await.unwrap_or_default();
        EngineStatus {
            engine: EngineKind::LlamaServer,
            name: self.name().to_string(),
            endpoint: self.base_url.clone(),
            port: self.port,
            health: EngineHealth::Online,
            version: None,
            binary_found,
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
            .client
            .get(format!("{}/v1/models", self.base_url))
            .send()
            .await
            .map_err(|e| AdapterError::Unreachable {
                engine: EngineKind::LlamaServer,
                endpoint: self.base_url.clone(),
                message: e.to_string(),
            })?;
        let body: ModelsResp = resp.json().await.map_err(|e| AdapterError::Parse {
            engine: EngineKind::LlamaServer,
            message: e.to_string(),
        })?;
        let now = now_epoch_ms();
        Ok(body
            .data
            .into_iter()
            .map(|m| ModelRecord {
                id: format!("llama_server:{}", m.id),
                name: m.id,
                engine: EngineKind::LlamaServer,
                state: ModelState::Loaded,
                size_bytes: 0,
                vram_bytes: 0,
                ram_bytes: 0,
                pid: None,
                port: self.port,
                endpoint: Some(self.base_url.clone()),
                pin_policy: PinPolicy::Normal,
                last_used_epoch_ms: now,
                context_length: None,
                quantization: None,
                family: None,
                unload_supported: false,
                capabilities: [
                    unifymem_core::Capability::Chat,
                    unifymem_core::Capability::Completion,
                ]
                .into_iter()
                .collect(),
                est_load_bytes: None,
                max_context: None,
                metadata: BTreeMap::new(),
            })
            .collect())
    }

    async fn unload_model(&self, model_id: &str) -> Result<UnloadResult, AdapterError> {
        Err(AdapterError::UnloadUnsupported {
            engine: EngineKind::LlamaServer,
            model_id: model_id.to_string(),
            reason: "llama-server loads a single model per process; stop the managed worker to reclaim memory".to_string(),
        })
    }

    fn worker_spec(&self) -> Option<ManagedWorkerSpec> {
        Some(ManagedWorkerSpec {
            engine: EngineKind::LlamaServer,
            name: "llama-server".to_string(),
            command: "llama-server".to_string(),
            args: vec![
                "--host".to_string(),
                "127.0.0.1".to_string(),
                "--port".to_string(),
                self.port.unwrap_or(8081).to_string(),
            ],
            host: "127.0.0.1".to_string(),
            port: self.port.unwrap_or(8081),
            env: BTreeMap::new(),
        })
    }
}

#[derive(Debug, Deserialize)]
struct ModelsResp {
    #[serde(default)]
    data: Vec<ModelEntry>,
}

#[derive(Debug, Deserialize)]
struct ModelEntry {
    id: String,
}
