use crate::{
    base_offline_status, build_http_client, extract_port_from_url, AdapterError, EngineAdapter,
    EngineHealth, EngineStatus, UnloadResult,
};
use async_trait::async_trait;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use unifymem_core::{Capability, EngineKind, ModelRecord, ModelState, PinPolicy, SecretStore};
use unifymem_monitor::now_epoch_ms;

/// Generic OpenAI-compatible inference server adapter (e.g. strata on 8080, vLLM-MLX, etc.).
pub struct OpenAiCompatAdapter {
    display_name: String,
    base_url: String,
    port: Option<u16>,
    credential_ref: Option<String>,
    secrets: SecretStore,
    client: reqwest::Client,
}

impl OpenAiCompatAdapter {
    pub fn new(
        display_name: &str,
        base_url: &str,
        credential_ref: Option<String>,
        secrets: SecretStore,
    ) -> Self {
        let base_url = base_url.trim_end_matches('/').to_string();
        Self {
            display_name: display_name.to_string(),
            port: extract_port_from_url(&base_url),
            base_url,
            credential_ref,
            secrets,
            client: build_http_client(1800),
        }
    }

    fn apply_auth(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        if let Some(header_val) = self.auth_header() {
            req.header(reqwest::header::AUTHORIZATION, header_val)
        } else {
            req
        }
    }

    async fn fetch_health(&self) -> Option<OpenAiCompatHealth> {
        let resp = self
            .client
            .get(format!("{}/health", self.base_url))
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        resp.json::<OpenAiCompatHealth>().await.ok()
    }
}

#[async_trait]
impl EngineAdapter for OpenAiCompatAdapter {
    fn kind(&self) -> EngineKind {
        EngineKind::OpenAiCompat
    }

    fn name(&self) -> &str {
        &self.display_name
    }

    fn endpoint(&self) -> &str {
        &self.base_url
    }

    fn port(&self) -> Option<u16> {
        self.port
    }

    fn auth_header(&self) -> Option<String> {
        let acct = self.credential_ref.as_deref()?;
        let secret = self.secrets.get(acct)?;
        Some(format!("Bearer {secret}"))
    }

    async fn probe(&self) -> EngineStatus {
        let health = self.fetch_health().await;
        match self.list_models().await {
            Ok(mut models) => {
                if let Some(ref h) = health {
                    for m in &mut models {
                        if m.max_context.is_none() {
                            m.max_context = h.max_context;
                            m.context_length = h.max_context;
                        }
                        if h.images.unwrap_or(false) {
                            m.capabilities.insert(Capability::Vision);
                        }
                        if let Some(loaded) = h.loaded {
                            m.state = if loaded {
                                ModelState::Loaded
                            } else {
                                ModelState::Available
                            };
                        }
                    }
                }
                let loaded_model_count = models.iter().filter(|m| m.is_resident()).count();
                let available_model_count = models.len();
                EngineStatus {
                    engine: EngineKind::OpenAiCompat,
                    name: self.display_name.clone(),
                    endpoint: self.base_url.clone(),
                    port: self.port,
                    health: EngineHealth::Online,
                    version: health.as_ref().and_then(|h| h.version.clone()),
                    binary_found: true,
                    process_pid: None,
                    rss_bytes: 0,
                    loaded_model_count,
                    available_model_count,
                    models,
                    detail: health.and_then(|h| h.service),
                }
            }
            Err(err) => base_offline_status(
                EngineKind::OpenAiCompat,
                &self.display_name,
                &self.base_url,
                self.port,
                health.is_some(),
                Some(err.to_string()),
            ),
        }
    }

    async fn list_models(&self) -> Result<Vec<ModelRecord>, AdapterError> {
        let health = self.fetch_health().await;
        let req = self.apply_auth(self.client.get(format!("{}/v1/models", self.base_url)));
        let resp = req.send().await.map_err(|e| AdapterError::Unreachable {
            engine: EngineKind::OpenAiCompat,
            endpoint: self.base_url.clone(),
            message: e.to_string(),
        })?;
        let body: ModelsResp = resp.json().await.map_err(|e| AdapterError::Parse {
            engine: EngineKind::OpenAiCompat,
            message: e.to_string(),
        })?;

        let now = now_epoch_ms();
        let max_ctx = health.as_ref().and_then(|h| h.max_context);
        let supports_images = health.as_ref().and_then(|h| h.images).unwrap_or(false);
        let loaded = health.as_ref().and_then(|h| h.loaded).unwrap_or(true);

        Ok(body
            .data
            .into_iter()
            .map(|m| {
                let mut caps = BTreeSet::new();
                caps.insert(Capability::Chat);
                caps.insert(Capability::Completion);
                if supports_images {
                    caps.insert(Capability::Vision);
                }
                ModelRecord {
                    id: format!("openai_compat:{}", m.id),
                    name: m.id,
                    engine: EngineKind::OpenAiCompat,
                    state: if loaded {
                        ModelState::Loaded
                    } else {
                        ModelState::Available
                    },
                    size_bytes: 0,
                    vram_bytes: 0,
                    ram_bytes: 0,
                    pid: None,
                    port: self.port,
                    endpoint: Some(self.base_url.clone()),
                    pin_policy: PinPolicy::Normal,
                    last_used_epoch_ms: if loaded { now } else { 0 },
                    context_length: max_ctx,
                    quantization: None,
                    family: m.owned_by.or_else(|| Some(self.display_name.clone())),
                    unload_supported: false,
                    capabilities: caps,
                    est_load_bytes: None,
                    max_context: max_ctx,
                    metadata: BTreeMap::new(),
                }
            })
            .collect())
    }

    async fn unload_model(&self, model_id: &str) -> Result<UnloadResult, AdapterError> {
        Err(AdapterError::UnloadUnsupported {
            engine: EngineKind::OpenAiCompat,
            model_id: model_id.to_string(),
            reason: format!(
                "{} does not expose a remote model unload endpoint",
                self.display_name
            ),
        })
    }
}

#[derive(Debug, Deserialize)]
struct OpenAiCompatHealth {
    #[serde(default)]
    service: Option<String>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    images: Option<bool>,
    #[serde(default)]
    max_context: Option<u32>,
    #[serde(default)]
    loaded: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct ModelsResp {
    #[serde(default)]
    data: Vec<ModelEntry>,
}

#[derive(Debug, Deserialize)]
struct ModelEntry {
    id: String,
    #[serde(default)]
    owned_by: Option<String>,
}
