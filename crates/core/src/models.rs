use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Multimodal and inference capabilities reported by models and required by routes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    Chat,
    Completion,
    Vision,
    AudioInput,
    Tools,
    Thinking,
    Embedding,
    Rerank,
    Stt,
    Tts,
    ImageGen,
    ImageEdit,
    VideoGen,
}

impl Capability {
    pub fn as_str(&self) -> &'static str {
        match self {
            Capability::Chat => "chat",
            Capability::Completion => "completion",
            Capability::Vision => "vision",
            Capability::AudioInput => "audio_input",
            Capability::Tools => "tools",
            Capability::Thinking => "thinking",
            Capability::Embedding => "embedding",
            Capability::Rerank => "rerank",
            Capability::Stt => "stt",
            Capability::Tts => "tts",
            Capability::ImageGen => "image_gen",
            Capability::ImageEdit => "image_edit",
            Capability::VideoGen => "video_gen",
        }
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Local AI engine types supported by UnifyMem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineKind {
    Ollama,
    Omlx,
    OpenAiCompat,
    LmStudio,
    LlamaServer,
    Mlx,
    ComfyUi,
    WhisperServer,
    CustomWorker,
}

impl EngineKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            EngineKind::Ollama => "ollama",
            EngineKind::Omlx => "omlx",
            EngineKind::OpenAiCompat => "openai_compat",
            EngineKind::LmStudio => "lm_studio",
            EngineKind::LlamaServer => "llama_server",
            EngineKind::Mlx => "mlx",
            EngineKind::ComfyUi => "comfy_ui",
            EngineKind::WhisperServer => "whisper_server",
            EngineKind::CustomWorker => "custom_worker",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            EngineKind::Ollama => "Ollama",
            EngineKind::Omlx => "oMLX",
            EngineKind::OpenAiCompat => "OpenAI Compatible",
            EngineKind::LmStudio => "LM Studio",
            EngineKind::LlamaServer => "llama-server",
            EngineKind::Mlx => "MLX",
            EngineKind::ComfyUi => "ComfyUI",
            EngineKind::WhisperServer => "whisper-server",
            EngineKind::CustomWorker => "Custom Worker",
        }
    }
}

impl fmt::Display for EngineKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Eviction protection policy assigned to a resident model.
/// Lower numeric rank = evicted first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PinPolicy {
    Idle,
    #[default]
    Normal,
    High,
    Pinned,
}

impl PinPolicy {
    pub fn is_evictable(&self) -> bool {
        !matches!(self, PinPolicy::Pinned)
    }

    /// Lower score means evicted earlier.
    pub fn eviction_rank(&self) -> u8 {
        match self {
            PinPolicy::Idle => 0,
            PinPolicy::Normal => 1,
            PinPolicy::High => 2,
            PinPolicy::Pinned => 255,
        }
    }
}

impl fmt::Display for PinPolicy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            PinPolicy::Idle => "idle",
            PinPolicy::Normal => "normal",
            PinPolicy::High => "high",
            PinPolicy::Pinned => "pinned",
        };
        f.write_str(s)
    }
}

/// System unified memory pressure classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PressureLevel {
    #[default]
    Normal,
    Warning,
    Critical,
}

/// Lifecycle state of a discovered model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ModelState {
    Loaded,
    Loading,
    #[default]
    Available,
    Unloading,
    Stopped,
}

/// Canonical model registry record aggregated across all local engines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelRecord {
    pub id: String,
    pub name: String,
    pub engine: EngineKind,
    pub state: ModelState,
    pub size_bytes: u64,
    pub vram_bytes: u64,
    pub ram_bytes: u64,
    pub pid: Option<u32>,
    pub port: Option<u16>,
    pub endpoint: Option<String>,
    pub pin_policy: PinPolicy,
    pub last_used_epoch_ms: u64,
    pub context_length: Option<u32>,
    pub quantization: Option<String>,
    pub family: Option<String>,
    pub unload_supported: bool,
    #[serde(default)]
    pub capabilities: BTreeSet<Capability>,
    #[serde(default)]
    pub est_load_bytes: Option<u64>,
    #[serde(default)]
    pub max_context: Option<u32>,
    #[serde(default)]
    pub metadata: BTreeMap<String, String>,
}

impl ModelRecord {
    /// Returns the best estimate of unified memory currently held by this model.
    pub fn effective_bytes(&self) -> u64 {
        if self.vram_bytes > 0 {
            self.vram_bytes
        } else if self.ram_bytes > 0 {
            self.ram_bytes
        } else {
            self.size_bytes
        }
    }

    /// Returns the estimated memory required to load this model (for admission checks).
    pub fn estimated_load_bytes(&self) -> u64 {
        self.est_load_bytes
            .filter(|&v| v > 0)
            .unwrap_or_else(|| self.effective_bytes())
    }

    pub fn is_resident(&self) -> bool {
        matches!(self.state, ModelState::Loaded | ModelState::Loading)
    }

    pub fn has_capability(&self, cap: Capability) -> bool {
        self.capabilities.contains(&cap)
    }
}
