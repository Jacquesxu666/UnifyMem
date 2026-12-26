use crate::{
    base_offline_status, build_http_client, extract_port_from_url, find_binary,
    strip_engine_prefix, AdapterError, EngineAdapter, EngineHealth, EngineStatus, LoadResult,
    UnloadResult,
};
use async_trait::async_trait;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use unifymem_core::{Capability, EngineKind, ModelRecord, ModelState, PinPolicy};
use unifymem_monitor::now_epoch_ms;

pub struct OllamaAdapter {
    base_url: String,
    port: Option<u16>,
    client: reqwest::Client,
}

impl OllamaAdapter {
    pub fn new(base_url: &str) -> Self {
        let base_url = base_url.trim_end_matches('/').to_string();
        Self {
            port: extract_port_from_url(&base_url),
            base_url,
            client: build_http_client(1800),
        }
    }

    async fn fetch_version(&self) -> Option<String> {
        let resp = self
            .client
            .get(format!("{}/api/version", self.base_url))
            .send()
            .await
            .ok()?;
        let body: OllamaVersion = resp.json().await.ok()?;
        Some(body.version)
    }

    async fn fetch_tags(&self) -> Result<Vec<OllamaTagModel>, AdapterError> {
        let resp = self
            .client
            .get(format!("{}/api/tags", self.base_url))
            .send()
            .await
            .map_err(|e| AdapterError::Unreachable {
                engine: EngineKind::Ollama,
                endpoint: self.base_url.clone(),
                message: e.to_string(),
            })?;
        let body: OllamaTagsResponse = resp.json().await.map_err(|e| AdapterError::Parse {
            engine: EngineKind::Ollama,
            message: e.to_string(),
        })?;
        Ok(body.models)
    }

    async fn fetch_ps(&self) -> Result<Vec<OllamaRunningModel>, AdapterError> {
        let resp = self
            .client
            .get(format!("{}/api/ps", self.base_url))
            .send()
            .await
            .map_err(|e| AdapterError::Unreachable {
                engine: EngineKind::Ollama,
                endpoint: self.base_url.clone(),
                message: e.to_string(),
            })?;
        let body: OllamaPsResponse = resp.json().await.map_err(|e| AdapterError::Parse {
            engine: EngineKind::Ollama,
            message: e.to_string(),
        })?;
        Ok(body.models)
    }

    async fn fetch_show_capabilities(&self, model_name: &str) -> BTreeSet<Capability> {
        let resp = self
            .client
            .post(format!("{}/api/show", self.base_url))
            .json(&serde_json::json!({ "model": model_name }))
            .send()
            .await;
        let Ok(resp) = resp else {
            return BTreeSet::new();
        };
        if !resp.status().is_success() {
            return BTreeSet::new();
        }
        let Ok(body) = resp.json::<OllamaShowResponse>().await else {
            return BTreeSet::new();
        };
        parse_ollama_capabilities(&body.capabilities)
    }
}

pub fn parse_ollama_capabilities(raw: &[String]) -> BTreeSet<Capability> {
    let mut caps = BTreeSet::new();
    for item in raw {
        match item.trim().to_ascii_lowercase().as_str() {
            "completion" => {
                caps.insert(Capability::Chat);
                caps.insert(Capability::Completion);
            }
            "vision" => {
                caps.insert(Capability::Vision);
            }
            "audio" => {
                caps.insert(Capability::AudioInput);
            }
            "tools" => {
                caps.insert(Capability::Tools);
            }
            "thinking" => {
                caps.insert(Capability::Thinking);
            }
            "embedding" => {
                caps.insert(Capability::Embedding);
            }
            _ => {}
        }
    }
    caps
}

#[async_trait]
impl EngineAdapter for OllamaAdapter {
    fn kind(&self) -> EngineKind {
        EngineKind::Ollama
    }

    fn name(&self) -> &str {
        "Ollama"
    }

    fn endpoint(&self) -> &str {
        &self.base_url
    }

    fn port(&self) -> Option<u16> {
        self.port
    }

    async fn probe(&self) -> EngineStatus {
        let binary_found = find_binary("ollama");
        match self.list_models().await {
            Ok(models) => {
                let loaded_model_count = models.iter().filter(|m| m.is_resident()).count();
                let available_model_count = models.len();
                let version = self.fetch_version().await;
                EngineStatus {
                    engine: EngineKind::Ollama,
                    name: self.name().to_string(),
                    endpoint: self.base_url.clone(),
                    port: self.port,
                    health: EngineHealth::Online,
                    version,
                    binary_found,
                    process_pid: None,
                    rss_bytes: 0,
                    loaded_model_count,
                    available_model_count,
                    models,
                    detail: None,
                }
            }
            Err(err) => base_offline_status(
                EngineKind::Ollama,
                self.name(),
                &self.base_url,
                self.port,
                binary_found,
                Some(err.to_string()),
            ),
        }
    }

    async fn list_models(&self) -> Result<Vec<ModelRecord>, AdapterError> {
        let tags = self.fetch_tags().await?;
        let ps = self.fetch_ps().await.unwrap_or_default();
        let mut records = merge_ollama_models(&self.base_url, self.port, tags, ps);
        for record in &mut records {
            let caps = self.fetch_show_capabilities(&record.name).await;
            if !caps.is_empty() {
                record.capabilities = caps;
            }
        }
        Ok(records)
    }

    async fn load_model(&self, model_id: &str) -> Result<LoadResult, AdapterError> {
        let raw_name = strip_engine_prefix(model_id, EngineKind::Ollama);
        let payload = serde_json::json!({
            "model": raw_name,
            "prompt": "",
            "keep_alive": "10m",
            "stream": false
        });
        let resp = self
            .client
            .post(format!("{}/api/generate", self.base_url))
            .json(&payload)
            .send()
            .await
            .map_err(|e| AdapterError::Http {
                engine: EngineKind::Ollama,
                message: e.to_string(),
            })?;
        let status = resp.status();
        let success = status.is_success();
        Ok(LoadResult {
            engine: EngineKind::Ollama,
            model_id: model_id.to_string(),
            success,
            method: "ollama_keep_alive_10m".to_string(),
            message: if success {
                format!("Preloaded {raw_name} on Ollama (keep_alive=10m)")
            } else {
                format!("Ollama returned HTTP {status} when loading {raw_name}")
            },
        })
    }

    async fn is_ready(&self, model_id: &str) -> bool {
        let raw_name = strip_engine_prefix(model_id, EngineKind::Ollama);
        self.fetch_ps()
            .await
            .map(|ps| ps.iter().any(|m| m.name == raw_name))
            .unwrap_or(false)
    }

    async fn unload_model(&self, model_id: &str) -> Result<UnloadResult, AdapterError> {
        let raw_name = strip_engine_prefix(model_id, EngineKind::Ollama);
        let payload = serde_json::json!({
            "model": raw_name,
            "keep_alive": 0,
            "stream": false
        });
        let resp = self
            .client
            .post(format!("{}/api/generate", self.base_url))
            .json(&payload)
            .send()
            .await
            .map_err(|e| AdapterError::Http {
                engine: EngineKind::Ollama,
                message: e.to_string(),
            })?;

        let status = resp.status();
        let success = status.is_success();
        Ok(UnloadResult {
            engine: EngineKind::Ollama,
            model_id: model_id.to_string(),
            success,
            method: "ollama_keep_alive_0".to_string(),
            message: if success {
                format!("Sent keep_alive=0 unload to Ollama for {raw_name}")
            } else {
                format!("Ollama returned HTTP {status} when unloading {raw_name}")
            },
        })
    }
}

#[derive(Debug, Deserialize)]
struct OllamaVersion {
    version: String,
}

#[derive(Debug, Deserialize)]
struct OllamaShowResponse {
    #[serde(default)]
    capabilities: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct OllamaTagsResponse {
    #[serde(default)]
    models: Vec<OllamaTagModel>,
}

#[derive(Debug, Deserialize)]
pub struct OllamaTagModel {
    pub name: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub details: Option<OllamaModelDetails>,
}

#[derive(Debug, Deserialize)]
struct OllamaPsResponse {
    #[serde(default)]
    models: Vec<OllamaRunningModel>,
}

#[derive(Debug, Deserialize)]
pub struct OllamaRunningModel {
    pub name: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub size_vram: u64,
    #[serde(default)]
    pub expires_at: Option<String>,
    #[serde(default)]
    pub context_length: Option<u32>,
    #[serde(default)]
    pub details: Option<OllamaModelDetails>,
}

#[derive(Debug, Deserialize)]
pub struct OllamaModelDetails {
    #[serde(default)]
    pub family: Option<String>,
    #[serde(default)]
    pub quantization_level: Option<String>,
    #[serde(default)]
    pub parameter_size: Option<String>,
}

pub fn merge_ollama_models(
    base_url: &str,
    port: Option<u16>,
    tags: Vec<OllamaTagModel>,
    ps: Vec<OllamaRunningModel>,
) -> Vec<ModelRecord> {
    let now = now_epoch_ms();
    let mut running_map: HashMap<String, OllamaRunningModel> =
        ps.into_iter().map(|m| (m.name.clone(), m)).collect();

    let mut records = Vec::new();
    for tag in tags {
        let running = running_map.remove(&tag.name);
        let is_loaded = running.is_some();
        let (vram_bytes, size_bytes, context_length, expires_at) = if let Some(ref r) = running {
            (
                r.size_vram,
                if r.size > 0 { r.size } else { tag.size },
                r.context_length,
                r.expires_at.clone(),
            )
        } else {
            (0, tag.size, None, None)
        };
        let details = running
            .as_ref()
            .and_then(|r| r.details.as_ref())
            .or(tag.details.as_ref());

        let mut metadata = BTreeMap::new();
        if let Some(exp) = expires_at {
            metadata.insert("expires_at".to_string(), exp);
        }
        if let Some(p) = details.and_then(|d| d.parameter_size.clone()) {
            metadata.insert("parameter_size".to_string(), p);
        }

        records.push(ModelRecord {
            id: format!("ollama:{}", tag.name),
            name: tag.name,
            engine: EngineKind::Ollama,
            state: if is_loaded {
                ModelState::Loaded
            } else {
                ModelState::Available
            },
            size_bytes,
            vram_bytes,
            ram_bytes: if is_loaded && vram_bytes == 0 {
                size_bytes
            } else {
                0
            },
            pid: None,
            port,
            endpoint: Some(base_url.to_string()),
            pin_policy: PinPolicy::Normal,
            last_used_epoch_ms: if is_loaded { now } else { 0 },
            context_length,
            quantization: details.and_then(|d| d.quantization_level.clone()),
            family: details.and_then(|d| d.family.clone()),
            unload_supported: true,
            capabilities: infer_fallback_ollama_capabilities(&metadata),
            est_load_bytes: if size_bytes > 0 {
                Some(size_bytes)
            } else {
                None
            },
            max_context: context_length,
            metadata,
        });
    }

    // Include any running model not returned in /api/tags.
    for (name, r) in running_map {
        records.push(ModelRecord {
            id: format!("ollama:{name}"),
            name,
            engine: EngineKind::Ollama,
            state: ModelState::Loaded,
            size_bytes: r.size,
            vram_bytes: r.size_vram,
            ram_bytes: if r.size_vram == 0 { r.size } else { 0 },
            pid: None,
            port,
            endpoint: Some(base_url.to_string()),
            pin_policy: PinPolicy::Normal,
            last_used_epoch_ms: now,
            context_length: r.context_length,
            quantization: r
                .details
                .as_ref()
                .and_then(|d| d.quantization_level.clone()),
            family: r.details.as_ref().and_then(|d| d.family.clone()),
            unload_supported: true,
            capabilities: BTreeSet::new(),
            est_load_bytes: if r.size > 0 { Some(r.size) } else { None },
            max_context: r.context_length,
            metadata: BTreeMap::new(),
        });
    }

    records.sort_by(|a, b| {
        b.is_resident()
            .cmp(&a.is_resident())
            .then(a.name.cmp(&b.name))
    });
    records
}

fn infer_fallback_ollama_capabilities(
    _metadata: &BTreeMap<String, String>,
) -> BTreeSet<Capability> {
    let mut caps = BTreeSet::new();
    caps.insert(Capability::Chat);
    caps.insert(Capability::Completion);
    caps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_ollama_tags_and_ps() {
        let tags = vec![
            OllamaTagModel {
                name: "qwen3:8b".to_string(),
                size: 5_000_000_000,
                details: Some(OllamaModelDetails {
                    family: Some("qwen3".to_string()),
                    quantization_level: Some("Q4_K_M".to_string()),
                    parameter_size: Some("8B".to_string()),
                }),
            },
            OllamaTagModel {
                name: "llama3.2:3b".to_string(),
                size: 2_000_000_000,
                details: None,
            },
        ];
        let ps = vec![OllamaRunningModel {
            name: "qwen3:8b".to_string(),
            size: 5_500_000_000,
            size_vram: 5_200_000_000,
            expires_at: None,
            context_length: Some(8192),
            details: None,
        }];

        let models = merge_ollama_models("http://127.0.0.1:11434", Some(11434), tags, ps);
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "ollama:qwen3:8b");
        assert_eq!(models[0].state, ModelState::Loaded);
        assert_eq!(models[0].vram_bytes, 5_200_000_000);
        assert_eq!(models[1].id, "ollama:llama3.2:3b");
        assert_eq!(models[1].state, ModelState::Available);
    }
}
