use crate::{
    base_offline_status, build_http_client, extract_port_from_url, find_binary, AdapterError,
    EngineAdapter, EngineHealth, EngineStatus, ManagedWorkerSpec, UnloadResult,
};
use async_trait::async_trait;
use serde::Deserialize;
use std::collections::BTreeMap;
use unifymem_core::{EngineKind, ModelRecord, ModelState, PinPolicy};
use unifymem_monitor::now_epoch_ms;

pub struct MlxAdapter {
    base_url: String,
    port: Option<u16>,
    client: reqwest::Client,
}

impl MlxAdapter {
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
impl EngineAdapter for MlxAdapter {
    fn kind(&self) -> EngineKind {
        EngineKind::Mlx
    }

    fn name(&self) -> &str {
        "MLX (mlx_lm)"
    }

    fn endpoint(&self) -> &str {
        &self.base_url
    }

    fn port(&self) -> Option<u16> {
        self.port
    }

    async fn probe(&self) -> EngineStatus {
        let binary_found = find_binary("mlx_lm.server") || find_binary("python3");
        match self.list_models().await {
            Ok(models) => EngineStatus {
                engine: EngineKind::Mlx,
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
            },
            Err(err) => base_offline_status(
                EngineKind::Mlx,
                self.name(),
                &self.base_url,
                self.port,
                binary_found,
                Some(err.to_string()),
            ),
        }
    }

    async fn list_models(&self) -> Result<Vec<ModelRecord>, AdapterError> {
        let resp = self
            .client
            .get(format!("{}/v1/models", self.base_url))
            .send()
            .await
            .map_err(|e| AdapterError::Unreachable {
                engine: EngineKind::Mlx,
                endpoint: self.base_url.clone(),
                message: e.to_string(),
            })?;
        let body: MlxModelsResp = resp.json().await.map_err(|e| AdapterError::Parse {
            engine: EngineKind::Mlx,
            message: e.to_string(),
        })?;
        let now = now_epoch_ms();
        Ok(body
            .data
            .into_iter()
            .map(|m| ModelRecord {
                id: format!("mlx:{}", m.id),
                name: m.id,
                engine: EngineKind::Mlx,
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
                family: Some("mlx".to_string()),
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
            engine: EngineKind::Mlx,
            model_id: model_id.to_string(),
            reason: "mlx_lm.server keeps loaded weights in process memory; stop the managed worker to reclaim memory".to_string(),
        })
    }

    fn worker_spec(&self) -> Option<ManagedWorkerSpec> {
        Some(ManagedWorkerSpec {
            engine: EngineKind::Mlx,
            name: "mlx_lm.server".to_string(),
            command: "python3".to_string(),
            args: vec![
                "-m".to_string(),
                "mlx_lm.server".to_string(),
                "--host".to_string(),
                "127.0.0.1".to_string(),
                "--port".to_string(),
                self.port.unwrap_or(8082).to_string(),
            ],
            host: "127.0.0.1".to_string(),
            port: self.port.unwrap_or(8082),
            env: BTreeMap::new(),
        })
    }
}

#[derive(Debug, Deserialize)]
struct MlxModelsResp {
    #[serde(default)]
    data: Vec<MlxModelEntry>,
}

#[derive(Debug, Deserialize)]
struct MlxModelEntry {
    id: String,
}
