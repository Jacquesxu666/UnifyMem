use crate::{
    base_offline_status, build_http_client, extract_port_from_url, find_binary,
    strip_engine_prefix, AdapterError, EngineAdapter, EngineHealth, EngineStatus, UnloadResult,
};
use async_trait::async_trait;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::process::Command;
use unifymem_core::{EngineKind, ModelRecord, ModelState, PinPolicy};
use unifymem_monitor::now_epoch_ms;

pub struct LmStudioAdapter {
    base_url: String,
    port: Option<u16>,
    client: reqwest::Client,
}

impl LmStudioAdapter {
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
impl EngineAdapter for LmStudioAdapter {
    fn kind(&self) -> EngineKind {
        EngineKind::LmStudio
    }

    fn name(&self) -> &str {
        "LM Studio"
    }

    fn endpoint(&self) -> &str {
        &self.base_url
    }

    fn port(&self) -> Option<u16> {
        self.port
    }

    async fn probe(&self) -> EngineStatus {
        let binary_found = find_binary("lms");
        match self.list_models().await {
            Ok(models) => EngineStatus {
                engine: EngineKind::LmStudio,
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
                EngineKind::LmStudio,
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
                engine: EngineKind::LmStudio,
                endpoint: self.base_url.clone(),
                message: e.to_string(),
            })?;
        let body: OpenAiModelsResp = resp.json().await.map_err(|e| AdapterError::Parse {
            engine: EngineKind::LmStudio,
            message: e.to_string(),
        })?;
        let now = now_epoch_ms();
        let can_unload = find_binary("lms");
        Ok(body
            .data
            .into_iter()
            .map(|m| ModelRecord {
                id: format!("lm_studio:{}", m.id),
                name: m.id,
                engine: EngineKind::LmStudio,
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
                family: m.owned_by,
                unload_supported: can_unload,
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
        if !find_binary("lms") {
            return Err(AdapterError::UnloadUnsupported {
                engine: EngineKind::LmStudio,
                model_id: model_id.to_string(),
                reason: "`lms` CLI not found on PATH".to_string(),
            });
        }
        let raw_name = strip_engine_prefix(model_id, EngineKind::LmStudio);
        let output = Command::new("lms")
            .args(["unload", &raw_name])
            .output()
            .map_err(|e| AdapterError::Http {
                engine: EngineKind::LmStudio,
                message: e.to_string(),
            })?;
        let success = output.status.success();
        let detail = if success {
            format!("Unloaded {raw_name} via `lms unload`")
        } else {
            String::from_utf8_lossy(&output.stderr).trim().to_string()
        };
        Ok(UnloadResult {
            engine: EngineKind::LmStudio,
            model_id: model_id.to_string(),
            success,
            method: "lms_cli_unload".to_string(),
            message: detail,
        })
    }
}

#[derive(Debug, Deserialize)]
struct OpenAiModelsResp {
    #[serde(default)]
    data: Vec<OpenAiModelEntry>,
}

#[derive(Debug, Deserialize)]
struct OpenAiModelEntry {
    id: String,
    #[serde(default)]
    owned_by: Option<String>,
}
