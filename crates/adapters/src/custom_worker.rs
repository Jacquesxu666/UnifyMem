use crate::{
    base_offline_status, build_http_client, AdapterError, EngineAdapter, EngineHealth,
    EngineStatus, UnloadResult,
};
use async_trait::async_trait;
use serde::Deserialize;
use std::collections::BTreeMap;
use unifymem_core::{CustomWorkerConfig, EngineKind, ModelRecord, ModelState, PinPolicy};
use unifymem_monitor::now_epoch_ms;

pub struct CustomWorkerAdapter {
    config: CustomWorkerConfig,
    base_url: String,
    client: reqwest::Client,
}

impl CustomWorkerAdapter {
    pub fn new(config: CustomWorkerConfig) -> Self {
        let base_url = config.base_url();
        Self {
            config,
            base_url,
            client: build_http_client(1200),
        }
    }

    pub fn config(&self) -> &CustomWorkerConfig {
        &self.config
    }
}

#[async_trait]
impl EngineAdapter for CustomWorkerAdapter {
    fn kind(&self) -> EngineKind {
        EngineKind::CustomWorker
    }

    fn name(&self) -> &str {
        &self.config.name
    }

    fn endpoint(&self) -> &str {
        &self.base_url
    }

    fn port(&self) -> Option<u16> {
        Some(self.config.port)
    }

    async fn probe(&self) -> EngineStatus {
        let health_path = self.config.health_path.as_deref().unwrap_or("/health");
        let health_url = format!("{}{health_path}", self.base_url);
        let health_resp = self.client.get(&health_url).send().await;

        let is_online = match health_resp {
            Ok(r) => r.status().is_success(),
            Err(_) => {
                // Fall back to checking root endpoint once before declaring offline.
                self.client
                    .get(&self.base_url)
                    .send()
                    .await
                    .map(|r| r.status().as_u16() < 500)
                    .unwrap_or(false)
            }
        };

        if !is_online {
            return base_offline_status(
                EngineKind::CustomWorker,
                self.name(),
                &self.base_url,
                Some(self.config.port),
                false,
                Some(format!("{} unreachable", self.base_url)),
            );
        }

        let models = self.list_models().await.unwrap_or_else(|_| {
            let mut metadata = BTreeMap::new();
            metadata.insert("worker_kind".to_string(), self.config.kind.clone());
            vec![ModelRecord {
                id: format!("custom_worker:{}", self.config.port),
                name: self.config.name.clone(),
                engine: EngineKind::CustomWorker,
                state: ModelState::Loaded,
                size_bytes: 0,
                vram_bytes: 0,
                ram_bytes: 0,
                pid: None,
                port: Some(self.config.port),
                endpoint: Some(self.base_url.clone()),
                pin_policy: PinPolicy::Normal,
                last_used_epoch_ms: now_epoch_ms(),
                context_length: None,
                quantization: None,
                family: Some(self.config.kind.clone()),
                unload_supported: self.config.unload_path.is_some(),
                capabilities: std::collections::BTreeSet::new(),
                est_load_bytes: None,
                max_context: None,
                metadata,
            }]
        });

        EngineStatus {
            engine: EngineKind::CustomWorker,
            name: self.name().to_string(),
            endpoint: self.base_url.clone(),
            port: Some(self.config.port),
            health: EngineHealth::Online,
            version: None,
            binary_found: true,
            process_pid: None,
            rss_bytes: 0,
            loaded_model_count: models.iter().filter(|m| m.is_resident()).count(),
            available_model_count: models.len(),
            models,
            detail: Some(format!("kind={}", self.config.kind)),
        }
    }

    async fn list_models(&self) -> Result<Vec<ModelRecord>, AdapterError> {
        let Some(models_path) = self.config.models_path.as_deref() else {
            return Err(AdapterError::UnloadUnsupported {
                engine: EngineKind::CustomWorker,
                model_id: self.config.name.clone(),
                reason: "no models_path configured".to_string(),
            });
        };

        let resp = self
            .client
            .get(format!("{}{models_path}", self.base_url))
            .send()
            .await
            .map_err(|e| AdapterError::Unreachable {
                engine: EngineKind::CustomWorker,
                endpoint: self.base_url.clone(),
                message: e.to_string(),
            })?;
        if !resp.status().is_success() {
            return Err(AdapterError::Http {
                engine: EngineKind::CustomWorker,
                message: format!("HTTP {}", resp.status()),
            });
        }
        let body: WorkerModelsResp = resp.json().await.map_err(|e| AdapterError::Parse {
            engine: EngineKind::CustomWorker,
            message: e.to_string(),
        })?;
        if body.data.is_empty() {
            return Err(AdapterError::Parse {
                engine: EngineKind::CustomWorker,
                message: "empty model list".to_string(),
            });
        }
        let now = now_epoch_ms();
        Ok(body
            .data
            .into_iter()
            .map(|m| ModelRecord {
                id: format!("custom_worker:{}:{}", self.config.port, m.id),
                name: m.id,
                engine: EngineKind::CustomWorker,
                state: ModelState::Loaded,
                size_bytes: 0,
                vram_bytes: 0,
                ram_bytes: 0,
                pid: None,
                port: Some(self.config.port),
                endpoint: Some(self.base_url.clone()),
                pin_policy: PinPolicy::Normal,
                last_used_epoch_ms: now,
                context_length: None,
                quantization: None,
                family: Some(self.config.kind.clone()),
                unload_supported: self.config.unload_path.is_some(),
                capabilities: std::collections::BTreeSet::new(),
                est_load_bytes: None,
                max_context: None,
                metadata: BTreeMap::new(),
            })
            .collect())
    }

    async fn unload_model(&self, model_id: &str) -> Result<UnloadResult, AdapterError> {
        let Some(unload_path) = self.config.unload_path.as_deref() else {
            return Err(AdapterError::UnloadUnsupported {
                engine: EngineKind::CustomWorker,
                model_id: model_id.to_string(),
                reason: format!(
                    "worker `{}` has no unload_path configured",
                    self.config.name
                ),
            });
        };
        let resp = self
            .client
            .post(format!("{}{unload_path}", self.base_url))
            .json(&serde_json::json!({ "model_id": model_id }))
            .send()
            .await
            .map_err(|e| AdapterError::Http {
                engine: EngineKind::CustomWorker,
                message: e.to_string(),
            })?;
        let success = resp.status().is_success();
        Ok(UnloadResult {
            engine: EngineKind::CustomWorker,
            model_id: model_id.to_string(),
            success,
            method: format!("custom_post_{unload_path}"),
            message: if success {
                format!("Called {unload_path} on {}", self.config.name)
            } else {
                format!("{} returned HTTP {}", self.config.name, resp.status())
            },
        })
    }
}

#[derive(Debug, Deserialize)]
struct WorkerModelsResp {
    #[serde(default)]
    data: Vec<WorkerModelEntry>,
}

#[derive(Debug, Deserialize)]
struct WorkerModelEntry {
    id: String,
}
