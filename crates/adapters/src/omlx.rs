use crate::{
    base_offline_status, build_http_client, extract_port_from_url, strip_engine_prefix,
    AdapterError, EngineAdapter, EngineHealth, EngineStatus, LoadResult, UnloadResult,
};
use async_trait::async_trait;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use unifymem_core::{Capability, EngineKind, ModelRecord, ModelState, PinPolicy, SecretStore};
use unifymem_monitor::now_epoch_ms;

/// Adapter for oMLX (e.g. port 8001) with engine pool status, load/unload API,
/// and macOS Keychain / SecretStore Bearer authentication.
pub struct OmlxAdapter {
    base_url: String,
    port: Option<u16>,
    credential_ref: Option<String>,
    secrets: SecretStore,
    client: reqwest::Client,
}

impl OmlxAdapter {
    pub fn new(base_url: &str, credential_ref: Option<String>, secrets: SecretStore) -> Self {
        let base_url = base_url.trim_end_matches('/').to_string();
        Self {
            port: extract_port_from_url(&base_url),
            base_url,
            credential_ref,
            secrets,
            client: build_http_client(2500),
        }
    }

    pub fn credential_ref(&self) -> Option<&str> {
        self.credential_ref.as_deref()
    }

    fn apply_auth(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        if let Some(header_val) = self.auth_header() {
            req.header(reqwest::header::AUTHORIZATION, header_val)
        } else {
            req
        }
    }

    async fn fetch_health(&self) -> Option<OmlxHealthResp> {
        let resp = self
            .client
            .get(format!("{}/health", self.base_url))
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        resp.json::<OmlxHealthResp>().await.ok()
    }

    async fn fetch_status_models(&self) -> Result<Vec<OmlxStatusModel>, AdapterError> {
        let req = self.apply_auth(
            self.client
                .get(format!("{}/v1/models/status", self.base_url)),
        );
        let resp = req.send().await.map_err(|e| AdapterError::Unreachable {
            engine: EngineKind::Omlx,
            endpoint: self.base_url.clone(),
            message: e.to_string(),
        })?;
        if resp.status().as_u16() == 401 {
            return Err(AdapterError::Http {
                engine: EngineKind::Omlx,
                message: "401 Unauthorized — configure oMLX API key in Routes settings".to_string(),
            });
        }
        if !resp.status().is_success() {
            return Err(AdapterError::Http {
                engine: EngineKind::Omlx,
                message: format!("HTTP {}", resp.status()),
            });
        }
        let body: OmlxStatusResp = resp.json().await.map_err(|e| AdapterError::Parse {
            engine: EngineKind::Omlx,
            message: e.to_string(),
        })?;
        Ok(body.models.into_iter().chain(body.data).collect())
    }

    async fn fetch_openai_models(&self) -> Result<Vec<OmlxOpenAiModel>, AdapterError> {
        let req = self.apply_auth(self.client.get(format!("{}/v1/models", self.base_url)));
        let resp = req.send().await.map_err(|e| AdapterError::Unreachable {
            engine: EngineKind::Omlx,
            endpoint: self.base_url.clone(),
            message: e.to_string(),
        })?;
        if resp.status().as_u16() == 401 {
            return Err(AdapterError::Http {
                engine: EngineKind::Omlx,
                message: "401 Unauthorized — configure oMLX API key in Routes settings".to_string(),
            });
        }
        if !resp.status().is_success() {
            return Err(AdapterError::Http {
                engine: EngineKind::Omlx,
                message: format!("HTTP {}", resp.status()),
            });
        }
        let body: OmlxOpenAiModelsResp = resp.json().await.map_err(|e| AdapterError::Parse {
            engine: EngineKind::Omlx,
            message: e.to_string(),
        })?;
        Ok(body.data)
    }
}

#[async_trait]
impl EngineAdapter for OmlxAdapter {
    fn kind(&self) -> EngineKind {
        EngineKind::Omlx
    }

    fn name(&self) -> &str {
        "oMLX"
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
        let version = health.as_ref().and_then(|h| h.version.clone());
        match self.list_models().await {
            Ok(models) => {
                let loaded_model_count = models.iter().filter(|m| m.is_resident()).count();
                let available_model_count = models.len();
                let detail = health
                    .as_ref()
                    .and_then(|h| h.engine_pool.as_ref())
                    .map(|pool| {
                        format!(
                            "pool used={:?} max={:?}",
                            pool.used_memory_bytes, pool.max_memory_bytes
                        )
                    });
                EngineStatus {
                    engine: EngineKind::Omlx,
                    name: self.name().to_string(),
                    endpoint: self.base_url.clone(),
                    port: self.port,
                    health: EngineHealth::Online,
                    version,
                    binary_found: true,
                    process_pid: None,
                    rss_bytes: 0,
                    loaded_model_count,
                    available_model_count,
                    models,
                    detail,
                }
            }
            Err(err) => {
                let mut status = base_offline_status(
                    EngineKind::Omlx,
                    self.name(),
                    &self.base_url,
                    self.port,
                    health.is_some(),
                    Some(err.to_string()),
                );
                if health.is_some() {
                    status.health = EngineHealth::Degraded;
                    status.version = version;
                }
                status
            }
        }
    }

    async fn list_models(&self) -> Result<Vec<ModelRecord>, AdapterError> {
        let status_list = self.fetch_status_models().await.ok();
        let openai_list = self.fetch_openai_models().await;

        if status_list.is_none() {
            let list = openai_list?;
            return Ok(list
                .into_iter()
                .map(|m| {
                    let caps = infer_omlx_capabilities(&m.id, m.model_type.as_deref());
                    let is_loaded = m.loaded.unwrap_or(false);
                    ModelRecord {
                        id: format!("omlx:{}", m.id),
                        name: m.id,
                        engine: EngineKind::Omlx,
                        state: if is_loaded {
                            ModelState::Loaded
                        } else {
                            ModelState::Available
                        },
                        size_bytes: m.size_bytes.unwrap_or(0),
                        vram_bytes: if is_loaded {
                            m.memory_bytes.unwrap_or(0)
                        } else {
                            0
                        },
                        ram_bytes: 0,
                        pid: None,
                        port: self.port,
                        endpoint: Some(self.base_url.clone()),
                        pin_policy: PinPolicy::Normal,
                        last_used_epoch_ms: if is_loaded { now_epoch_ms() } else { 0 },
                        context_length: m.max_context,
                        quantization: None,
                        family: Some("omlx".to_string()),
                        unload_supported: true,
                        capabilities: caps,
                        est_load_bytes: m.memory_bytes.or(m.size_bytes),
                        max_context: m.max_context,
                        metadata: BTreeMap::new(),
                    }
                })
                .collect());
        }

        let now = now_epoch_ms();
        let mut records: Vec<ModelRecord> = status_list
            .unwrap_or_default()
            .into_iter()
            .map(|m| {
                let id_str = m.id.or(m.model).unwrap_or_default();
                let state_str = m.state.as_deref().unwrap_or("");
                let is_loaded = m.loaded.unwrap_or(false)
                    || state_str.eq_ignore_ascii_case("loaded")
                    || state_str.eq_ignore_ascii_case("ready");
                let mem = m.memory_bytes.or(m.size_bytes).unwrap_or(0);
                let caps = infer_omlx_capabilities(&id_str, m.model_type.as_deref());
                ModelRecord {
                    id: format!("omlx:{id_str}"),
                    name: id_str,
                    engine: EngineKind::Omlx,
                    state: if is_loaded {
                        ModelState::Loaded
                    } else {
                        ModelState::Available
                    },
                    size_bytes: m.size_bytes.unwrap_or(mem),
                    vram_bytes: if is_loaded { mem } else { 0 },
                    ram_bytes: 0,
                    pid: None,
                    port: self.port,
                    endpoint: Some(self.base_url.clone()),
                    pin_policy: PinPolicy::Normal,
                    last_used_epoch_ms: if is_loaded { now } else { 0 },
                    context_length: m.max_context,
                    quantization: None,
                    family: Some("omlx".to_string()),
                    unload_supported: true,
                    capabilities: caps,
                    est_load_bytes: if mem > 0 { Some(mem) } else { None },
                    max_context: m.max_context,
                    metadata: BTreeMap::new(),
                }
            })
            .filter(|m| !m.name.is_empty())
            .collect();

        records.sort_by(|a, b| {
            b.is_resident()
                .cmp(&a.is_resident())
                .then(a.name.cmp(&b.name))
        });
        Ok(records)
    }

    async fn load_model(&self, model_id: &str) -> Result<LoadResult, AdapterError> {
        let raw_name = strip_engine_prefix(model_id, EngineKind::Omlx);
        let req = self.apply_auth(
            self.client
                .post(format!("{}/v1/models/{raw_name}/load", self.base_url)),
        );
        let resp = req.send().await.map_err(|e| AdapterError::Http {
            engine: EngineKind::Omlx,
            message: e.to_string(),
        })?;
        let success = resp.status().is_success();
        let status = resp.status();
        Ok(LoadResult {
            engine: EngineKind::Omlx,
            model_id: model_id.to_string(),
            success,
            method: "omlx_post_load".to_string(),
            message: if success {
                format!("Loaded {raw_name} on oMLX")
            } else {
                format!("oMLX returned HTTP {status} when loading {raw_name}")
            },
        })
    }

    async fn unload_model(&self, model_id: &str) -> Result<UnloadResult, AdapterError> {
        let raw_name = strip_engine_prefix(model_id, EngineKind::Omlx);
        let req = self.apply_auth(
            self.client
                .post(format!("{}/v1/models/{raw_name}/unload", self.base_url)),
        );
        let resp = req.send().await.map_err(|e| AdapterError::Http {
            engine: EngineKind::Omlx,
            message: e.to_string(),
        })?;
        let success = resp.status().is_success();
        let status = resp.status();
        Ok(UnloadResult {
            engine: EngineKind::Omlx,
            model_id: model_id.to_string(),
            success,
            method: "omlx_post_unload".to_string(),
            message: if success {
                format!("Unloaded {raw_name} on oMLX")
            } else {
                format!("oMLX returned HTTP {status} when unloading {raw_name}")
            },
        })
    }

    async fn is_ready(&self, model_id: &str) -> bool {
        let raw_name = strip_engine_prefix(model_id, EngineKind::Omlx);
        self.list_models()
            .await
            .map(|models| {
                models
                    .iter()
                    .any(|m| (m.name == raw_name || m.id == model_id) && m.is_resident())
            })
            .unwrap_or(false)
    }
}

pub fn infer_omlx_capabilities(model_name: &str, model_type: Option<&str>) -> BTreeSet<Capability> {
    let mut caps = BTreeSet::new();
    let lower = model_name.to_ascii_lowercase();
    let kind = model_type.unwrap_or("").to_ascii_lowercase();

    if kind.contains("embed")
        || lower.contains("embed")
        || lower.contains("bge-m3")
        || lower.contains("bge-")
    {
        caps.insert(Capability::Embedding);
        return caps;
    }
    if kind.contains("rerank") || lower.contains("rerank") {
        caps.insert(Capability::Rerank);
        return caps;
    }
    if kind.contains("stt")
        || kind.contains("asr")
        || lower.contains("whisper")
        || lower.contains("asr")
        || lower.contains("stt")
    {
        caps.insert(Capability::Stt);
        return caps;
    }
    if kind.contains("tts")
        || lower.contains("tts")
        || lower.contains("kokoro")
        || lower.contains("qwen-tts")
    {
        caps.insert(Capability::Tts);
        return caps;
    }

    caps.insert(Capability::Chat);
    caps.insert(Capability::Completion);
    if lower.contains("vl")
        || lower.contains("vision")
        || lower.contains("gemma")
        || lower.contains("pixtral")
    {
        caps.insert(Capability::Vision);
    }
    if lower.contains("coder") || lower.contains("qwen") || lower.contains("llama") {
        caps.insert(Capability::Tools);
    }
    if lower.contains("thinking") || lower.contains("r1") || lower.contains("reasoning") {
        caps.insert(Capability::Thinking);
    }
    caps
}

#[derive(Debug, Deserialize)]
struct OmlxHealthResp {
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    engine_pool: Option<OmlxPoolInfo>,
}

#[derive(Debug, Deserialize)]
struct OmlxPoolInfo {
    #[serde(default)]
    used_memory_bytes: Option<u64>,
    #[serde(default)]
    max_memory_bytes: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct OmlxStatusResp {
    #[serde(default)]
    models: Vec<OmlxStatusModel>,
    #[serde(default)]
    data: Vec<OmlxStatusModel>,
}

#[derive(Debug, Deserialize)]
struct OmlxStatusModel {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    loaded: Option<bool>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    memory_bytes: Option<u64>,
    #[serde(default)]
    size_bytes: Option<u64>,
    #[serde(default)]
    max_context: Option<u32>,
    #[serde(default, rename = "type")]
    model_type: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OmlxOpenAiModelsResp {
    #[serde(default)]
    data: Vec<OmlxOpenAiModel>,
}

#[derive(Debug, Deserialize)]
struct OmlxOpenAiModel {
    id: String,
    #[serde(default)]
    loaded: Option<bool>,
    #[serde(default)]
    memory_bytes: Option<u64>,
    #[serde(default)]
    size_bytes: Option<u64>,
    #[serde(default)]
    max_context: Option<u32>,
    #[serde(default, rename = "type")]
    model_type: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        http::{header, HeaderMap, StatusCode},
        routing::{get, post},
        Json, Router,
    };
    use serde_json::json;

    #[tokio::test]
    async fn omlx_adapter_injects_secret_store_bearer_header() {
        let app = Router::new()
            .route(
                "/health",
                get(|| async { Json(json!({ "status": "ok", "version": "0.8.6", "engine_pool": {} })) }),
            )
            .route(
                "/v1/models/status",
                get(|headers: HeaderMap| async move {
                    let auth = headers
                        .get(header::AUTHORIZATION)
                        .and_then(|v| v.to_str().ok());
                    if auth == Some("Bearer secret-omlx-key") {
                        (
                            StatusCode::OK,
                            Json(json!({
                                "models": [
                                    { "id": "Qwen4-35B", "loaded": true, "memory_bytes": 38000000000u64 },
                                    { "id": "whisper-large-v3", "loaded": false, "type": "stt" }
                                ]
                            })),
                        )
                    } else {
                        (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauthorized" })))
                    }
                }),
            )
            .route(
                "/v1/models/{id}/load",
                post(|headers: HeaderMap| async move {
                    if headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok())
                        == Some("Bearer secret-omlx-key")
                    {
                        StatusCode::OK
                    } else {
                        StatusCode::UNAUTHORIZED
                    }
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let h = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let store = SecretStore::in_memory();
        let adapter_no_key = OmlxAdapter::new(
            &format!("http://{addr}"),
            Some("omlx-test".into()),
            store.clone(),
        );
        assert!(adapter_no_key.list_models().await.is_err());

        store.set("omlx-test", "secret-omlx-key").unwrap();
        let adapter = OmlxAdapter::new(&format!("http://{addr}"), Some("omlx-test".into()), store);
        let models = adapter.list_models().await.expect("list with key");
        assert_eq!(models.len(), 2);
        assert!(models[0].is_resident());
        assert!(models[0].capabilities.contains(&Capability::Chat));
        assert!(models[1].capabilities.contains(&Capability::Stt));

        let loaded = adapter.load_model("omlx:whisper-large-v3").await.unwrap();
        assert!(loaded.success);
        h.abort();
    }
}
