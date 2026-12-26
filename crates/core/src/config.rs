use crate::budget::MemoryBudget;
use crate::cluster::{default_peers, PeerNodeConfig};
use crate::models::{EngineKind, PinPolicy};
use crate::profile::{default_profiles, Profile};
use crate::routing::{default_aliases, MemoryInjectMode, RouteAlias};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("failed to read config at {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("failed to write config at {path}: {source}")]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("failed to parse TOML config: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("failed to serialize TOML config: {0}")]
    Serialize(#[from] toml::ser::Error),
}

fn default_host() -> String {
    "127.0.0.1".to_string()
}

fn default_true() -> bool {
    true
}

fn default_worker_kind() -> String {
    "worker".to_string()
}

fn default_idle_evict_seconds() -> u64 {
    600
}

fn default_ignored_ports() -> Vec<u16> {
    vec![8000]
}

fn default_sweeper_interval() -> u64 {
    60
}

fn default_idle_timeout_secs() -> u64 {
    600
}

fn default_screen_capture_interval_secs() -> u64 {
    15
}

fn default_idle_pause_secs() -> u64 {
    60
}

fn default_dedup_similarity_threshold() -> f32 {
    0.85
}

fn default_preferred_background_node() -> Option<String> {
    None
}

fn default_embedding_model() -> String {
    "embed".to_string()
}

fn default_distill_model() -> String {
    "fast".to_string()
}

fn default_raw_retention_days() -> u32 {
    30
}

fn default_excluded_apps() -> Vec<String> {
    vec![
        "1Password".to_string(),
        "Keychain Access".to_string(),
        "Bitwarden".to_string(),
        "System Settings".to_string(),
        "Passwords".to_string(),
        "Private Browsing".to_string(),
        "Incognito".to_string(),
    ]
}

/// Configuration for the Global Memory & Context Hub (Magpie-inspired).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemoryConfig {
    pub enabled: bool,
    pub db_path: Option<String>,
    pub screen_capture_enabled: bool,
    #[serde(default = "default_screen_capture_interval_secs")]
    pub screen_capture_interval_secs: u64,
    #[serde(default = "default_idle_pause_secs")]
    pub idle_pause_secs: u64,
    #[serde(default = "default_dedup_similarity_threshold")]
    pub dedup_similarity_threshold: f32,
    pub capture_gateway_chats: bool,
    pub default_inject_mode: MemoryInjectMode,
    #[serde(default = "default_true")]
    pub mcp_enabled: bool,
    #[serde(default = "default_true")]
    pub prefer_peer_for_background: bool,
    #[serde(default = "default_preferred_background_node")]
    pub preferred_background_node: Option<String>,
    #[serde(default = "default_embedding_model")]
    pub embedding_model: String,
    #[serde(default = "default_distill_model")]
    pub distill_model: String,
    #[serde(default = "default_raw_retention_days")]
    pub raw_retention_days: u32,
    #[serde(default)]
    pub watched_dirs: Vec<String>,
    #[serde(default = "default_excluded_apps")]
    pub excluded_apps: Vec<String>,
}

impl Default for MemoryConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            db_path: None,
            screen_capture_enabled: false,
            screen_capture_interval_secs: default_screen_capture_interval_secs(),
            idle_pause_secs: default_idle_pause_secs(),
            dedup_similarity_threshold: default_dedup_similarity_threshold(),
            capture_gateway_chats: false,
            default_inject_mode: MemoryInjectMode::Off,
            mcp_enabled: true,
            prefer_peer_for_background: true,
            preferred_background_node: default_preferred_background_node(),
            embedding_model: default_embedding_model(),
            distill_model: default_distill_model(),
            raw_retention_days: default_raw_retention_days(),
            watched_dirs: Vec::new(),
            excluded_apps: default_excluded_apps(),
        }
    }
}

/// Configuration for a managed local inference worker subprocess supervised by UnifyMem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManagedWorkerConfig {
    pub id: String,
    pub name: String,
    pub engine: EngineKind,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    pub port: u16,
    #[serde(default)]
    pub model_path: Option<String>,
    #[serde(default)]
    pub auto_start: bool,
    #[serde(default = "default_idle_timeout_secs")]
    pub idle_timeout_secs: u64,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_openai_compat_endpoints() -> Vec<OpenAiCompatEndpointConfig> {
    vec![OpenAiCompatEndpointConfig {
        name: "strata".to_string(),
        url: "http://127.0.0.1:8080".to_string(),
        credential_ref: None,
        enabled: true,
    }]
}

/// Controls how UnifyMem handles resident models under memory pressure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AutoEvictMode {
    #[default]
    Suggest,
    IdleOnly,
}

/// Configuration for a generic OpenAI-compatible inference server (e.g. strata, vLLM-MLX).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenAiCompatEndpointConfig {
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub credential_ref: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

/// Configuration for a user-defined local HTTP worker (TTS, speech, custom API).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomWorkerConfig {
    pub name: String,
    pub port: u16,
    #[serde(default = "default_host")]
    pub host: String,
    #[serde(default)]
    pub health_path: Option<String>,
    #[serde(default)]
    pub models_path: Option<String>,
    #[serde(default)]
    pub unload_path: Option<String>,
    #[serde(default = "default_worker_kind")]
    pub kind: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl CustomWorkerConfig {
    pub fn base_url(&self) -> String {
        format!("http://{}:{}", self.host, self.port)
    }
}

/// Root TOML configuration for UnifyMem.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UnifyMemConfig {
    pub gateway_host: String,
    pub gateway_port: u16,
    pub api_key: Option<String>,
    pub allow_lan: bool,
    pub reserve_os_gb: f64,
    pub auto_evict: bool,
    #[serde(default)]
    pub auto_evict_mode: AutoEvictMode,
    #[serde(default = "default_idle_evict_seconds")]
    pub idle_evict_seconds: u64,
    pub active_profile: String,
    pub ollama_url: String,
    pub omlx_url: String,
    pub omlx_credential_ref: Option<String>,
    #[serde(default = "default_openai_compat_endpoints")]
    pub openai_compat_endpoints: Vec<OpenAiCompatEndpointConfig>,
    pub lmstudio_url: String,
    pub llama_server_url: String,
    pub mlx_url: String,
    pub comfyui_url: String,
    pub whisper_model_path: Option<String>,
    pub custom_workers: Vec<CustomWorkerConfig>,
    #[serde(default)]
    pub aliases: Vec<RouteAlias>,
    #[serde(default = "default_ignored_ports")]
    pub ignored_ports: Vec<u16>,
    #[serde(default = "default_peers")]
    pub peers: Vec<PeerNodeConfig>,
    #[serde(default)]
    pub managed_workers: Vec<ManagedWorkerConfig>,
    #[serde(default = "default_true")]
    pub idle_sweeper_enabled: bool,
    #[serde(default = "default_sweeper_interval")]
    pub idle_sweeper_interval_secs: u64,
    #[serde(default)]
    pub asset_scan_dirs: Vec<String>,
    #[serde(default)]
    pub memory: MemoryConfig,
    pub pinned_models: Vec<String>,
    #[serde(default)]
    pub pin_overrides: BTreeMap<String, PinPolicy>,
    pub profiles: Vec<Profile>,
}

impl Default for UnifyMemConfig {
    fn default() -> Self {
        Self {
            gateway_host: "127.0.0.1".to_string(),
            gateway_port: 11435,
            api_key: None,
            allow_lan: false,
            reserve_os_gb: 24.0,
            auto_evict: true,
            auto_evict_mode: AutoEvictMode::Suggest,
            idle_evict_seconds: default_idle_evict_seconds(),
            active_profile: "coding".to_string(),
            ollama_url: "http://127.0.0.1:11434".to_string(),
            omlx_url: "http://127.0.0.1:8001".to_string(),
            omlx_credential_ref: Some("omlx-8001".to_string()),
            openai_compat_endpoints: default_openai_compat_endpoints(),
            lmstudio_url: "http://127.0.0.1:1234".to_string(),
            llama_server_url: "http://127.0.0.1:8081".to_string(),
            mlx_url: "http://127.0.0.1:8082".to_string(),
            comfyui_url: "http://127.0.0.1:8188".to_string(),
            whisper_model_path: None,
            // Port 8000 (mmds-ai business backend) intentionally excluded and placed in ignored_ports.
            custom_workers: Vec::new(),
            aliases: default_aliases(),
            ignored_ports: default_ignored_ports(),
            peers: default_peers(),
            managed_workers: Vec::new(),
            idle_sweeper_enabled: true,
            idle_sweeper_interval_secs: default_sweeper_interval(),
            asset_scan_dirs: Vec::new(),
            memory: MemoryConfig::default(),
            pinned_models: Vec::new(),
            pin_overrides: BTreeMap::new(),
            profiles: default_profiles(),
        }
    }
}

impl UnifyMemConfig {
    pub fn default_config_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("unifymem")
            .join("config.toml")
    }

    pub fn default_memory_db_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("unifymem")
            .join("memory.db")
    }

    pub fn from_toml_str(input: &str) -> Result<Self, ConfigError> {
        let cfg: Self = toml::from_str(input)?;
        Ok(cfg)
    }

    pub fn to_toml_string(&self) -> Result<String, ConfigError> {
        Ok(toml::to_string_pretty(self)?)
    }

    pub fn load_from_path(path: &Path) -> Result<Self, ConfigError> {
        let content = fs::read_to_string(path).map_err(|source| ConfigError::Read {
            path: path.to_path_buf(),
            source,
        })?;
        Self::from_toml_str(&content)
    }

    pub fn load_or_default(path: &Path) -> Self {
        if path.exists() {
            Self::load_from_path(path).unwrap_or_default()
        } else {
            Self::default()
        }
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), ConfigError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|source| ConfigError::Write {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let body = self.to_toml_string()?;
        fs::write(path, body).map_err(|source| ConfigError::Write {
            path: path.to_path_buf(),
            source,
        })
    }

    pub fn memory_budget(&self, total_bytes: u64) -> MemoryBudget {
        let mut budget = MemoryBudget::new(total_bytes, self.reserve_os_gb);
        budget.auto_evict = self.auto_evict;
        budget
    }

    pub fn bind_host(&self) -> &str {
        if self.allow_lan && self.gateway_host == "127.0.0.1" {
            "0.0.0.0"
        } else {
            &self.gateway_host
        }
    }

    /// Ensures a non-empty `um-sk-...` API key exists, generating a random one
    /// when missing or blank, and returns it.
    pub fn ensure_api_key(&mut self) -> String {
        if let Some(ref existing) = self.api_key {
            if !existing.trim().is_empty() {
                return existing.clone();
            }
        }
        let generated = generate_api_key();
        self.api_key = Some(generated.clone());
        generated
    }

    /// Forces generation of a new random `um-sk-...` API key and returns it.
    pub fn regenerate_api_key(&mut self) -> String {
        let generated = generate_api_key();
        self.api_key = Some(generated.clone());
        generated
    }
}

fn generate_api_key() -> String {
    let mut bytes = [0u8; 16];
    let filled = {
        #[cfg(unix)]
        {
            use std::io::Read;
            std::fs::File::open("/dev/urandom")
                .and_then(|mut f| f.read_exact(&mut bytes))
                .is_ok()
        }
        #[cfg(not(unix))]
        {
            false
        }
    };
    if !filled {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pid = std::process::id() as u128;
        let mixed = nanos ^ (pid.rotate_left(32)) ^ 0x9e37_79b9_7f4a_7c15_u128;
        bytes.copy_from_slice(&mixed.to_le_bytes());
    }
    let mut hex = String::with_capacity(32);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    format!("um-sk-{hex}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toml_round_trip() {
        let mut cfg = UnifyMemConfig::default();
        cfg.auto_evict_mode = AutoEvictMode::IdleOnly;
        cfg.idle_evict_seconds = 300;
        cfg.pin_overrides
            .insert("ollama/qwen3:8b".to_string(), PinPolicy::Pinned);
        let serialized = cfg.to_toml_string().expect("serialize");
        let parsed = UnifyMemConfig::from_toml_str(&serialized).expect("parse");
        assert_eq!(parsed.gateway_port, 11435);
        assert_eq!(parsed.profiles.len(), 3);
        assert_eq!(parsed.custom_workers.len(), 0);
        assert_eq!(parsed.ignored_ports, vec![8000]);
        assert_eq!(parsed.omlx_url, "http://127.0.0.1:8001");
        assert_eq!(parsed.openai_compat_endpoints.len(), 1);
        assert_eq!(parsed.aliases.len(), 10);
        assert_eq!(parsed.auto_evict_mode, AutoEvictMode::IdleOnly);
        assert_eq!(parsed.idle_evict_seconds, 300);
        assert_eq!(
            parsed.pin_overrides.get("ollama/qwen3:8b"),
            Some(&PinPolicy::Pinned)
        );
    }

    #[test]
    fn partial_toml_uses_defaults() {
        let parsed = UnifyMemConfig::from_toml_str(
            r#"
gateway_port = 11500
reserve_os_gb = 18.0
active_profile = "media"
"#,
        )
        .expect("parse partial");
        assert_eq!(parsed.gateway_port, 11500);
        assert_eq!(parsed.reserve_os_gb, 18.0);
        assert_eq!(parsed.active_profile, "media");
        assert_eq!(parsed.ollama_url, "http://127.0.0.1:11434");
        assert_eq!(parsed.omlx_url, "http://127.0.0.1:8001");
        assert_eq!(parsed.ignored_ports, vec![8000]);
        assert_eq!(parsed.auto_evict_mode, AutoEvictMode::Suggest);
        assert_eq!(parsed.idle_evict_seconds, 600);
    }

    #[test]
    fn ensure_api_key_generates_and_reuses() {
        let mut cfg = UnifyMemConfig::default();
        assert!(cfg.api_key.is_none());
        let first = cfg.ensure_api_key();
        assert!(first.starts_with("um-sk-"));
        assert_eq!(first.len(), 38);
        let second = cfg.ensure_api_key();
        assert_eq!(first, second);
        let third = cfg.regenerate_api_key();
        assert!(third.starts_with("um-sk-"));
        assert_ne!(first, third);
    }

    #[test]
    fn config_persists_to_temp_file() {
        let dir = std::env::temp_dir().join(format!("unifymem-core-test-{}", std::process::id()));
        let path = dir.join("config.toml");
        let mut cfg = UnifyMemConfig::default();
        cfg.reserve_os_gb = 30.0;
        cfg.auto_evict_mode = AutoEvictMode::IdleOnly;
        cfg.ensure_api_key();
        cfg.save_to_path(&path).expect("save");
        let reloaded = UnifyMemConfig::load_from_path(&path).expect("reload");
        assert_eq!(reloaded.reserve_os_gb, 30.0);
        assert_eq!(reloaded.auto_evict_mode, AutoEvictMode::IdleOnly);
        assert_eq!(reloaded.api_key, cfg.api_key);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn memory_config_defaults_and_round_trip() {
        let defaults = MemoryConfig::default();
        assert!(defaults.enabled);
        assert!(!defaults.screen_capture_enabled);
        assert!(!defaults.capture_gateway_chats);
        assert_eq!(defaults.default_inject_mode, MemoryInjectMode::Off);
        assert!(defaults.mcp_enabled);
        assert!(defaults.prefer_peer_for_background);
        assert_eq!(defaults.preferred_background_node, None);
        assert_eq!(defaults.raw_retention_days, 30);
        assert!(defaults.excluded_apps.iter().any(|a| a == "1Password"));
        assert!(UnifyMemConfig::default_memory_db_path()
            .to_string_lossy()
            .ends_with("unifymem/memory.db"));

        let mut cfg = UnifyMemConfig::default();
        cfg.memory.screen_capture_enabled = true;
        cfg.memory.default_inject_mode = MemoryInjectMode::Auto;
        cfg.memory.watched_dirs = vec!["~/Notes".to_string()];
        let serialized = cfg.to_toml_string().expect("serialize");
        let parsed = UnifyMemConfig::from_toml_str(&serialized).expect("parse");
        assert!(parsed.memory.screen_capture_enabled);
        assert_eq!(parsed.memory.default_inject_mode, MemoryInjectMode::Auto);
        assert_eq!(parsed.memory.watched_dirs, vec!["~/Notes"]);
    }
}
