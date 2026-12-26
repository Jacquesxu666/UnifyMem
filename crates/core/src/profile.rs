use crate::models::EngineKind;
use serde::{Deserialize, Serialize};

/// Preset operating profile (e.g. Coding, Media, Quiet).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub description: String,
    pub reserve_os_gb: f64,
    pub auto_evict: bool,
    pub preferred_engines: Vec<EngineKind>,
    #[serde(default)]
    pub pinned_models: Vec<String>,
    #[serde(default)]
    pub preload: Vec<String>,
    #[serde(default)]
    pub unload_others: bool,
    pub idle_unload_seconds: u64,
}

pub fn default_profiles() -> Vec<Profile> {
    vec![
        Profile {
            id: "coding".to_string(),
            name: "Coding".to_string(),
            description: "Keep fast coding LLMs and embeddings resident across Ollama, oMLX, or OpenAI-compatible engines while reclaiming idle media workers.".to_string(),
            reserve_os_gb: 24.0,
            auto_evict: true,
            preferred_engines: vec![
                EngineKind::Ollama,
                EngineKind::Omlx,
                EngineKind::OpenAiCompat,
                EngineKind::Mlx,
                EngineKind::LlamaServer,
                EngineKind::LmStudio,
            ],
            pinned_models: Vec::new(),
            preload: vec!["coder".to_string(), "embed".to_string()],
            unload_others: false,
            idle_unload_seconds: 900,
        },
        Profile {
            id: "media".to_string(),
            name: "Media & ComfyUI".to_string(),
            description: "Maximize unified memory pool for ComfyUI image/video pipelines; unload non-pinned LLMs when switching.".to_string(),
            reserve_os_gb: 16.0,
            auto_evict: true,
            preferred_engines: vec![EngineKind::ComfyUi, EngineKind::WhisperServer],
            pinned_models: Vec::new(),
            preload: Vec::new(),
            unload_others: true,
            idle_unload_seconds: 180,
        },
        Profile {
            id: "quiet".to_string(),
            name: "Quiet".to_string(),
            description: "Conservative memory footprint with larger macOS reserve; unloads all non-pinned models.".to_string(),
            reserve_os_gb: 32.0,
            auto_evict: true,
            preferred_engines: vec![EngineKind::Ollama],
            pinned_models: Vec::new(),
            preload: Vec::new(),
            unload_others: true,
            idle_unload_seconds: 120,
        },
    ]
}

pub fn find_profile<'a>(profiles: &'a [Profile], id: &str) -> Option<&'a Profile> {
    profiles
        .iter()
        .find(|p| p.id.eq_ignore_ascii_case(id) || p.name.eq_ignore_ascii_case(id))
}
