use serde::{Deserialize, Serialize};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, State};
use std::collections::BTreeMap;
use std::path::PathBuf;
use unifymem_adapters::assets::{
    allowed_asset_root_paths, delete_model_asset as delete_asset_safe, scan_model_assets,
};
use unifymem_adapters::fingerprint::{
    default_discovery_ports, discover_local_services, ServiceFingerprint,
};
use unifymem_adapters::{AdapterRegistry, EngineHealth, EngineStatus as AdapterEngineStatus};
use unifymem_core::{
    AutoEvictMode, Capability, ClusterSnapshot, EngineKind, NodeRole, PeerNodeConfig,
    PeerNodeStatus, PeerTransport, PinPolicy, PressureLevel, RouteAlias, UnifyMemConfig,
};
use unifymem_gateway::{serve_with_state, GatewayState, UnloadRequest};
use unifymem_monitor::{collect_memory_snapshot, inspect_port_processes};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryTelemetryDto {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub model_pool_bytes: u64,
    pub wired_bytes: u64,
    pub compressed_bytes: u64,
    pub free_bytes: u64,
    pub swap_used_bytes: u64,
    pub swap_total_bytes: u64,
    pub pressure: String,
    pub system_reserve_gb: u64,
    pub model_budget_gb: u64,
    pub auto_evict_mode: String,
    pub idle_evict_seconds: u64,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResidentModelDto {
    pub id: String,
    pub name: String,
    pub engine: String,
    pub quant: Option<String>,
    pub context_length: Option<u32>,
    pub footprint_bytes: u64,
    pub est_load_bytes: Option<u64>,
    pub pin_policy: String,
    pub last_used_ago: String,
    pub active_requests: u32,
    pub resident: bool,
    pub capabilities: Vec<Capability>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineInstanceDto {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub status: String,
    pub port: u16,
    pub endpoint: String,
    pub pid: Option<u32>,
    pub rss_bytes: u64,
    pub vram_bytes: Option<u64>,
    pub supports_graceful_unload: bool,
    pub description: String,
    pub models: Vec<ResidentModelDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfilePresetDto {
    pub id: String,
    pub name: String,
    pub tagline: String,
    pub reserve_gb: u64,
    pub pinned_engines: Vec<String>,
    pub evict_engines: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GatewayModelEntryDto {
    pub id: String,
    pub object: String,
    pub owned_by: String,
    pub engine: String,
    pub port: u16,
    pub resident: bool,
    pub footprint_bytes: Option<u64>,
    pub capabilities: Vec<Capability>,
    pub max_context: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GatewayStatusDto {
    pub running: bool,
    pub host: String,
    pub port: u16,
    pub remote_enabled: bool,
    pub tailscale_ip: Option<String>,
    pub api_key_hint: String,
    pub has_api_key: bool,
    pub last_error: Option<String>,
    pub active_clients: u32,
    pub models: Vec<GatewayModelEntryDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteAliasDto {
    pub alias: String,
    pub capability: Capability,
    pub candidates: Vec<String>,
    pub fallback_on_error: bool,
}

impl From<RouteAlias> for RouteAliasDto {
    fn from(value: RouteAlias) -> Self {
        Self {
            alias: value.alias,
            capability: value.capability,
            candidates: value.candidates,
            fallback_on_error: value.fallback_on_error,
        }
    }
}

impl From<RouteAliasDto> for RouteAlias {
    fn from(value: RouteAliasDto) -> Self {
        Self {
            alias: value.alias,
            capability: value.capability,
            candidates: value.candidates,
            fallback_on_error: value.fallback_on_error,
            inject_memory: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredServiceDto {
    pub port: u16,
    pub endpoint: String,
    pub service_kind: String,
    pub display_name: String,
    pub version: Option<String>,
    pub requires_auth: bool,
    pub is_model_service: bool,
    pub adopted: bool,
    pub ignored: bool,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestLogEntryDto {
    pub id: String,
    pub timestamp: String,
    pub client_ip: String,
    pub alias: String,
    pub resolved_model: String,
    pub capability: Capability,
    pub status: u16,
    pub cold_start_ms: u64,
    pub ttft_ms: u64,
    pub tok_per_sec: f64,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DashboardStateDto {
    pub hostname: String,
    pub chip: String,
    pub memory: MemoryTelemetryDto,
    pub engines: Vec<EngineInstanceDto>,
    pub profiles: Vec<ProfilePresetDto>,
    pub active_profile_id: String,
    pub gateway: GatewayStatusDto,
    pub aliases: Vec<RouteAliasDto>,
    pub is_preview_mode: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnloadResultDto {
    pub ok: bool,
    pub message: String,
    pub freed_bytes: u64,
    pub method: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadResultDto {
    pub ok: bool,
    pub message: String,
    pub engine: String,
    pub model_id: String,
}

pub struct TrayHandles {
    pub status_item: MenuItem<tauri::Wry>,
}

fn engine_kind_to_ui(kind: EngineKind) -> &'static str {
    match kind {
        EngineKind::Ollama => "ollama",
        EngineKind::LmStudio => "lmstudio",
        EngineKind::LlamaServer => "llama_server",
        EngineKind::Mlx => "mlx",
        EngineKind::Omlx => "omlx",
        EngineKind::OpenAiCompat => "openai_compat",
        EngineKind::WhisperServer => "whisper_server",
        EngineKind::ComfyUi => "comfyui",
        EngineKind::CustomWorker => "custom_worker",
    }
}

fn parse_engine_kind(raw: &str) -> EngineKind {
    match raw {
        "ollama" => EngineKind::Ollama,
        "lmstudio" | "lm_studio" => EngineKind::LmStudio,
        "llama_server" => EngineKind::LlamaServer,
        "mlx" => EngineKind::Mlx,
        "omlx" => EngineKind::Omlx,
        "openai_compat" | "open_ai_compat" | "strata" => EngineKind::OpenAiCompat,
        "whisper_server" => EngineKind::WhisperServer,
        "comfyui" | "comfy_ui" => EngineKind::ComfyUi,
        _ => EngineKind::CustomWorker,
    }
}

fn parse_pin_policy(raw: &str) -> PinPolicy {
    match raw {
        "pinned" => PinPolicy::Pinned,
        "high" => PinPolicy::High,
        "idle" => PinPolicy::Idle,
        _ => PinPolicy::Normal,
    }
}

fn parse_auto_evict_mode(raw: &str) -> AutoEvictMode {
    match raw {
        "idle_only" => AutoEvictMode::IdleOnly,
        _ => AutoEvictMode::Suggest,
    }
}

fn auto_evict_mode_to_ui(mode: AutoEvictMode) -> &'static str {
    match mode {
        AutoEvictMode::Suggest => "suggest",
        AutoEvictMode::IdleOnly => "idle_only",
    }
}

fn pressure_to_ui(level: PressureLevel) -> &'static str {
    match level {
        PressureLevel::Normal => "nominal",
        PressureLevel::Warning => "elevated",
        PressureLevel::Critical => "critical",
    }
}

fn pressure_label(level: PressureLevel) -> &'static str {
    match level {
        PressureLevel::Normal => "Nominal",
        PressureLevel::Warning => "Elevated",
        PressureLevel::Critical => "Critical",
    }
}

fn supports_graceful_unload(kind: EngineKind) -> bool {
    matches!(
        kind,
        EngineKind::Ollama
            | EngineKind::ComfyUi
            | EngineKind::LmStudio
            | EngineKind::Mlx
            | EngineKind::Omlx
            | EngineKind::WhisperServer
    )
}

fn engine_description(status: &AdapterEngineStatus) -> String {
    if let Some(detail) = &status.detail {
        if !detail.is_empty() {
            return detail.clone();
        }
    }
    match status.engine {
        EngineKind::Ollama => "Local LLM runtime · capabilities via /api/show".to_string(),
        EngineKind::LmStudio => "GUI & CLI model server (lms)".to_string(),
        EngineKind::LlamaServer => "llama.cpp standalone HTTP inference server".to_string(),
        EngineKind::Mlx => "Apple Silicon native mlx_lm worker".to_string(),
        EngineKind::Omlx => "oMLX engine pool · chat/embed/rerank/STT/TTS".to_string(),
        EngineKind::OpenAiCompat => "OpenAI-compatible local server".to_string(),
        EngineKind::WhisperServer => "whisper-server local STT fallback".to_string(),
        EngineKind::ComfyUi => "Diffusion & video graph server · queue-aware /free".to_string(),
        EngineKind::CustomWorker => "Custom local HTTP / AI worker".to_string(),
    }
}

fn build_engine_id(status: &AdapterEngineStatus) -> String {
    match status.engine {
        EngineKind::CustomWorker | EngineKind::OpenAiCompat => {
            if let Some(port) = status.port {
                format!("{}-{port}", engine_kind_to_ui(status.engine))
            } else {
                status.name.to_lowercase().replace(' ', "-")
            }
        }
        other => engine_kind_to_ui(other).to_string(),
    }
}

fn mask_api_key(key: &str) -> String {
    if key.len() <= 10 {
        return "um-sk-••••••••".to_string();
    }
    let tail = &key[key.len() - 4..];
    format!("um-sk-••••••••••••{tail}")
}

fn fingerprint_kind_to_ui(kind: ServiceFingerprint) -> (&'static str, &'static str, bool) {
    match kind {
        ServiceFingerprint::Omlx => ("omlx", "oMLX Server", true),
        ServiceFingerprint::Ollama => ("ollama", "Ollama", true),
        ServiceFingerprint::ComfyUi => ("comfy_ui", "ComfyUI", true),
        ServiceFingerprint::OpenAiCompat => ("open_ai_compat", "OpenAI Compatible", true),
        ServiceFingerprint::WhisperServer => ("whisper_server", "whisper-server", true),
        ServiceFingerprint::NonModelService => ("non_model_service", "Non-Model Service", false),
        ServiceFingerprint::Unknown => ("unknown", "Unknown Service", false),
        ServiceFingerprint::Offline => ("unknown", "Offline", false),
    }
}

/// Read-only probe for local Tailscale IPv4 address with short timeout and safe fallback.
async fn probe_tailscale_ip() -> Option<String> {
    let task = tokio::task::spawn_blocking(|| {
        let out = Command::new("tailscale")
            .args(["ip", "-4"])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
    });

    tokio::time::timeout(Duration::from_millis(800), task)
        .await
        .ok()
        .and_then(|r| r.ok())
        .flatten()
}

fn format_tray_status() -> String {
    match collect_memory_snapshot() {
        Ok(snap) => {
            let used_gb = snap.used_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
            let total_gb = snap.total_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
            format!(
                "Memory: {:.1} / {:.0} GB · {}",
                used_gb,
                total_gb,
                pressure_label(snap.pressure_level)
            )
        }
        Err(_) => "Memory: Ready".to_string(),
    }
}

async fn build_dashboard_state(gw_state: &GatewayState) -> DashboardStateDto {
    let config = gw_state.config.read().await.clone();
    let pins = gw_state.pin_overrides.read().await.clone();

    let registry = AdapterRegistry::from_config_with_secrets(&config, gw_state.secrets.clone());
    let (statuses, tailscale_ip) = tokio::join!(registry.probe_all(), probe_tailscale_ip());
    let snap = collect_memory_snapshot().ok();

    let mut model_pool_bytes: u64 = 0;
    let mut engines = Vec::with_capacity(statuses.len());
    let mut gateway_models = Vec::new();

    for st in statuses {
        let eng_id = build_engine_id(&st);
        let ui_kind = engine_kind_to_ui(st.engine).to_string();
        let port = st.port.unwrap_or(0);

        let models: Vec<ResidentModelDto> = st
            .models
            .iter()
            .map(|m| {
                let footprint = m.effective_bytes();
                let resident = m.is_resident();
                if resident {
                    model_pool_bytes = model_pool_bytes.saturating_add(footprint);
                }
                let engine_prefix = format!("{}:", st.engine.as_str());
                let bare_id = m.id.strip_prefix(&engine_prefix).unwrap_or(&m.id);
                let canonical_id = format!("{}/{}", st.engine.as_str(), bare_id);
                let pin = pins
                    .get(&canonical_id)
                    .or_else(|| pins.get(&format!("{}:{}", eng_id, m.id)))
                    .or_else(|| pins.get(&m.id))
                    .copied()
                    .unwrap_or(m.pin_policy);
                let caps: Vec<Capability> = m.capabilities.iter().copied().collect();

                gateway_models.push(GatewayModelEntryDto {
                    id: canonical_id.clone(),
                    object: "model".to_string(),
                    owned_by: ui_kind.clone(),
                    engine: ui_kind.clone(),
                    port,
                    resident,
                    footprint_bytes: if footprint > 0 { Some(footprint) } else { None },
                    capabilities: caps.clone(),
                    max_context: m.max_context.or(m.context_length),
                });

                ResidentModelDto {
                    id: m.id.clone(),
                    name: m.name.clone(),
                    engine: ui_kind.clone(),
                    quant: m.quantization.clone(),
                    context_length: m.context_length.or(m.max_context),
                    footprint_bytes: footprint,
                    est_load_bytes: m.est_load_bytes,
                    pin_policy: pin.to_string(),
                    last_used_ago: if resident {
                        "active".to_string()
                    } else {
                        "on-disk".to_string()
                    },
                    active_requests: 0,
                    resident,
                    capabilities: caps,
                }
            })
            .collect();

        if st.rss_bytes > 0 && models.is_empty() {
            model_pool_bytes = model_pool_bytes.saturating_add(st.rss_bytes);
        }

        let ui_status = match st.health {
            EngineHealth::Online => {
                if st.loaded_model_count > 0 || !models.is_empty() {
                    "running"
                } else {
                    "idle"
                }
            }
            EngineHealth::Degraded => "idle",
            EngineHealth::Offline => "offline",
        };

        engines.push(EngineInstanceDto {
            id: eng_id,
            name: st.name.clone(),
            kind: ui_kind,
            status: ui_status.to_string(),
            port,
            endpoint: st.endpoint.clone(),
            pid: st.process_pid,
            rss_bytes: st.rss_bytes,
            vram_bytes: None,
            supports_graceful_unload: supports_graceful_unload(st.engine),
            description: engine_description(&st),
            models,
        });
    }

    let (
        total_bytes,
        used_bytes,
        wired_bytes,
        compressed_bytes,
        free_bytes,
        swap_used,
        swap_total,
        pressure,
    ) = if let Some(s) = snap {
        (
            s.total_bytes,
            s.used_bytes,
            s.wired_bytes,
            s.compressed_bytes,
            s.free_bytes,
            s.swap_used_bytes,
            s.swap_total_bytes,
            pressure_to_ui(s.pressure_level).to_string(),
        )
    } else {
        (0, 0, 0, 0, 0, 0, 0, "nominal".to_string())
    };

    let reserve_gb = config.reserve_os_gb.max(0.0).round() as u64;
    let total_gb = total_bytes / (1024 * 1024 * 1024);
    let model_budget_gb = total_gb.saturating_sub(reserve_gb);

    let profiles = config
        .profiles
        .iter()
        .map(|p| ProfilePresetDto {
            id: p.id.clone(),
            name: p.name.clone(),
            tagline: p.description.clone(),
            reserve_gb: p.reserve_os_gb.max(0.0).round() as u64,
            pinned_engines: p
                .preferred_engines
                .iter()
                .map(|e| engine_kind_to_ui(*e).to_string())
                .collect(),
            evict_engines: Vec::new(),
        })
        .collect();

    let aliases = config
        .aliases
        .iter()
        .cloned()
        .map(RouteAliasDto::from)
        .collect();

    let hostname = std::env::var("HOSTNAME").unwrap_or_else(|_| "Mac Studio".to_string());
    let chip = if total_gb > 0 {
        format!("Apple Silicon · {total_gb} GB Unified")
    } else {
        "Apple Silicon Unified Memory".to_string()
    };

    let has_api_key = config.api_key.as_ref().is_some_and(|k| !k.is_empty());
    let api_key_hint = config
        .api_key
        .as_deref()
        .filter(|k| !k.is_empty())
        .map(mask_api_key)
        .unwrap_or_else(|| "No API key configured".to_string());

    let gateway_running = gw_state.is_running();
    let last_error = gw_state.last_error().await;

    DashboardStateDto {
        hostname,
        chip,
        memory: MemoryTelemetryDto {
            total_bytes,
            used_bytes,
            model_pool_bytes,
            wired_bytes,
            compressed_bytes,
            free_bytes,
            swap_used_bytes: swap_used,
            swap_total_bytes: swap_total,
            pressure,
            system_reserve_gb: reserve_gb,
            model_budget_gb,
            auto_evict_mode: auto_evict_mode_to_ui(config.auto_evict_mode).to_string(),
            idle_evict_seconds: config.idle_evict_seconds,
            updated_at: chrono::Utc::now().to_rfc3339(),
        },
        engines,
        profiles,
        active_profile_id: config.active_profile.clone(),
        gateway: GatewayStatusDto {
            running: gateway_running,
            host: config.bind_host().to_string(),
            port: config.gateway_port,
            remote_enabled: config.allow_lan,
            tailscale_ip,
            api_key_hint,
            has_api_key,
            last_error,
            active_clients: 0,
            models: gateway_models,
        },
        aliases,
        is_preview_mode: false,
    }
}

#[tauri::command]
async fn get_dashboard_state(state: State<'_, Arc<GatewayState>>) -> Result<DashboardStateDto, String> {
    Ok(build_dashboard_state(state.inner()).await)
}

#[tauri::command]
async fn set_memory_reserve(
    reserve_gb: u64,
    state: State<'_, Arc<GatewayState>>,
) -> Result<DashboardStateDto, String> {
    {
        let mut cfg = state.config.write().await;
        cfg.reserve_os_gb = reserve_gb as f64;
    }
    let _ = state.persist_config().await;
    Ok(build_dashboard_state(state.inner()).await)
}

#[tauri::command]
async fn set_auto_evict_mode(
    mode: String,
    state: State<'_, Arc<GatewayState>>,
) -> Result<DashboardStateDto, String> {
    let parsed = parse_auto_evict_mode(&mode);
    {
        let mut cfg = state.config.write().await;
        cfg.auto_evict_mode = parsed;
        cfg.auto_evict = matches!(parsed, AutoEvictMode::IdleOnly);
    }
    let _ = state.persist_config().await;
    Ok(build_dashboard_state(state.inner()).await)
}

#[tauri::command]
async fn set_idle_evict_seconds(
    seconds: u64,
    state: State<'_, Arc<GatewayState>>,
) -> Result<DashboardStateDto, String> {
    {
        let mut cfg = state.config.write().await;
        cfg.idle_evict_seconds = seconds.max(30);
    }
    let _ = state.persist_config().await;
    Ok(build_dashboard_state(state.inner()).await)
}

#[tauri::command]
async fn set_pin_policy(
    engine_id: String,
    model_id: String,
    pin_policy: String,
    state: State<'_, Arc<GatewayState>>,
) -> Result<DashboardStateDto, String> {
    let policy = parse_pin_policy(&pin_policy);
    let kind = parse_engine_kind(&engine_id);
    let canonical_key = format!("{}/{}", kind.as_str(), model_id);
    {
        let mut pins = state.pin_overrides.write().await;
        pins.insert(canonical_key.clone(), policy);
    }
    {
        let mut cfg = state.config.write().await;
        cfg.pin_overrides.insert(canonical_key, policy);
    }
    let _ = state.persist_config().await;
    Ok(build_dashboard_state(state.inner()).await)
}

#[tauri::command]
async fn load_model(
    engine_id: String,
    model_id: String,
    port: Option<u16>,
    state: State<'_, Arc<GatewayState>>,
) -> Result<LoadResultDto, String> {
    let config = state.config.read().await.clone();
    let registry = AdapterRegistry::from_config_with_secrets(&config, state.secrets.clone());
    let kind = parse_engine_kind(&engine_id);

    let res = if let Some(p) = port.filter(|_| matches!(kind, EngineKind::CustomWorker | EngineKind::OpenAiCompat)) {
        registry.load_by_port(p, &model_id).await
    } else {
        registry.load_model(kind, &model_id).await
    };

    match res {
        Ok(ok) => Ok(LoadResultDto {
            ok: ok.success,
            message: ok.message,
            engine: engine_id,
            model_id,
        }),
        Err(err) => Ok(LoadResultDto {
            ok: false,
            message: err.to_string(),
            engine: engine_id,
            model_id,
        }),
    }
}

#[tauri::command]
async fn unload_model(
    engine_id: String,
    model_id: Option<String>,
    force_kill: bool,
    port: Option<u16>,
    state: State<'_, Arc<GatewayState>>,
) -> Result<UnloadResultDto, String> {
    let config = state.config.read().await.clone();
    let registry = AdapterRegistry::from_config_with_secrets(&config, state.secrets.clone());
    let kind = parse_engine_kind(&engine_id);
    let target_model = model_id.clone().unwrap_or_default();

    if force_kill {
        let Some(target_port) = port else {
            return Ok(UnloadResultDto {
                ok: false,
                message: "Cannot force terminate: no verified listening port provided".to_string(),
                freed_bytes: 0,
                method: "force_kill".to_string(),
            });
        };

        // Verify the exact PID currently listening on the target port before sending SIGTERM.
        let procs = inspect_port_processes(&[target_port]).unwrap_or_default();
        let Some(proc_info) = procs.into_iter().find(|p| p.port == target_port) else {
            return Ok(UnloadResultDto {
                ok: false,
                message: format!("No verified process currently listening on port {target_port}"),
                freed_bytes: 0,
                method: "force_kill".to_string(),
            });
        };

        let output = Command::new("kill")
            .args(["-TERM", &proc_info.pid.to_string()])
            .output();

        return match output {
            Ok(out) if out.status.success() => Ok(UnloadResultDto {
                ok: true,
                message: format!(
                    "Sent SIGTERM to verified {} (PID {}) on port {}",
                    proc_info.name, proc_info.pid, target_port
                ),
                freed_bytes: proc_info.rss_bytes,
                method: "force_kill".to_string(),
            }),
            Ok(out) => Ok(UnloadResultDto {
                ok: false,
                message: format!(
                    "SIGTERM failed for PID {}: {}",
                    proc_info.pid,
                    String::from_utf8_lossy(&out.stderr).trim()
                ),
                freed_bytes: 0,
                method: "force_kill".to_string(),
            }),
            Err(err) => Ok(UnloadResultDto {
                ok: false,
                message: format!("Failed to invoke kill for PID {}: {err}", proc_info.pid),
                freed_bytes: 0,
                method: "force_kill".to_string(),
            }),
        };
    }

    let result = if let Some(target_port) = port.filter(|_| kind == EngineKind::CustomWorker) {
        registry.unload_by_port(target_port, &target_model).await
    } else {
        registry.unload_model(kind, &target_model).await
    };

    match result {
        Ok(res) => Ok(UnloadResultDto {
            ok: res.success,
            message: res.message,
            freed_bytes: 0,
            method: res.method,
        }),
        Err(err) => Ok(UnloadResultDto {
            ok: false,
            message: err.to_string(),
            freed_bytes: 0,
            method: "graceful_api".to_string(),
        }),
    }
}

#[tauri::command]
async fn unload_idle_models(state: State<'_, Arc<GatewayState>>) -> Result<UnloadResultDto, String> {
    let config = state.config.read().await.clone();
    let pins = state.pin_overrides.read().await.clone();
    let registry = AdapterRegistry::from_config_with_secrets(&config, state.secrets.clone());
    let statuses = registry.probe_all().await;

    let mut unloaded_count = 0usize;
    let mut freed_est: u64 = 0;

    for st in statuses {
        let eng_id = build_engine_id(&st);
        for m in st.models {
            if !m.is_resident() {
                continue;
            }
            let canonical_key = format!("{}/{}", st.engine.as_str(), m.id);
            let pin = pins
                .get(&canonical_key)
                .or_else(|| pins.get(&format!("{}:{}", eng_id, m.id)))
                .copied()
                .unwrap_or(m.pin_policy);
            if pin == PinPolicy::Idle && supports_graceful_unload(st.engine) {
                let res = if let Some(port) = st.port.filter(|_| st.engine == EngineKind::CustomWorker) {
                    registry.unload_by_port(port, &m.id).await
                } else {
                    registry.unload_model(st.engine, &m.id).await
                };
                if let Ok(ok_res) = res {
                    if ok_res.success {
                        unloaded_count += 1;
                        freed_est = freed_est.saturating_add(m.effective_bytes());
                    }
                }
            }
        }
    }

    Ok(UnloadResultDto {
        ok: true,
        message: if unloaded_count > 0 {
            format!("Unloaded {unloaded_count} idle model(s)")
        } else {
            "No idle models eligible for graceful unload".to_string()
        },
        freed_bytes: freed_est,
        method: if unloaded_count > 0 {
            "graceful_api".to_string()
        } else {
            "noop".to_string()
        },
    })
}

#[tauri::command]
async fn apply_profile(
    profile_id: String,
    state: State<'_, Arc<GatewayState>>,
) -> Result<DashboardStateDto, String> {
    // Executes real unload_others + preload actions via GatewayState::activate_profile.
    let _ = state.activate_profile(&profile_id).await;
    let _ = state.persist_config().await;
    Ok(build_dashboard_state(state.inner()).await)
}

#[tauri::command]
async fn set_gateway_remote(
    enabled: bool,
    state: State<'_, Arc<GatewayState>>,
) -> Result<DashboardStateDto, String> {
    {
        let mut cfg = state.config.write().await;
        cfg.allow_lan = enabled;
        if enabled {
            cfg.ensure_api_key();
        }
    }
    let _ = state.persist_config().await;
    Ok(build_dashboard_state(state.inner()).await)
}

#[tauri::command]
async fn get_api_key(state: State<'_, Arc<GatewayState>>) -> Result<Option<String>, String> {
    let cfg = state.config.read().await;
    Ok(cfg.api_key.clone().filter(|k| !k.is_empty()))
}

#[tauri::command]
async fn regenerate_api_key(state: State<'_, Arc<GatewayState>>) -> Result<String, String> {
    let key = {
        let mut cfg = state.config.write().await;
        cfg.regenerate_api_key()
    };
    let _ = state.persist_config().await;
    Ok(key)
}

#[tauri::command]
async fn discover_services(
    state: State<'_, Arc<GatewayState>>,
) -> Result<Vec<DiscoveredServiceDto>, String> {
    let config = state.config.read().await.clone();
    let ignored = config.ignored_ports.clone();
    let registry = AdapterRegistry::from_config_with_secrets(&config, state.secrets.clone());
    let tracked_ports = registry.tracked_ports();

    let mut ports = default_discovery_ports();
    for p in &ignored {
        if !ports.contains(p) {
            ports.push(*p);
        }
    }
    ports.sort_unstable();
    ports.dedup();

    let found = discover_local_services(&ports, &ignored).await;
    Ok(found
        .into_iter()
        .map(|svc| {
            let (kind_str, display_name, is_model_service) = fingerprint_kind_to_ui(svc.fingerprint);
            let is_ignored = ignored.contains(&svc.port);
            let is_adopted = tracked_ports.contains(&svc.port) && is_model_service;
            DiscoveredServiceDto {
                port: svc.port,
                endpoint: svc.url,
                service_kind: kind_str.to_string(),
                display_name: display_name.to_string(),
                version: svc.version,
                requires_auth: svc.requires_auth,
                is_model_service,
                adopted: is_adopted,
                ignored: is_ignored,
                detail: Some(svc.detail),
            }
        })
        .collect())
}

#[tauri::command]
async fn get_aliases(state: State<'_, Arc<GatewayState>>) -> Result<Vec<RouteAliasDto>, String> {
    let cfg = state.config.read().await;
    Ok(cfg.aliases.iter().cloned().map(RouteAliasDto::from).collect())
}

#[tauri::command]
async fn save_aliases(
    aliases: Vec<RouteAliasDto>,
    state: State<'_, Arc<GatewayState>>,
) -> Result<DashboardStateDto, String> {
    {
        let mut cfg = state.config.write().await;
        cfg.aliases = aliases.into_iter().map(RouteAlias::from).collect();
    }
    let _ = state.persist_config().await;
    Ok(build_dashboard_state(state.inner()).await)
}

#[tauri::command]
async fn set_upstream_credential(
    engine_id: String,
    secret: String,
    state: State<'_, Arc<GatewayState>>,
) -> Result<(), String> {
    state
        .secrets
        .set(&engine_id, &secret)
        .map_err(|e| e.to_string())?;
    state.rebuild_registry().await;
    Ok(())
}

#[tauri::command]
async fn get_request_logs(
    state: State<'_, Arc<GatewayState>>,
) -> Result<Vec<RequestLogEntryDto>, String> {
    let entries = state.metrics.recent(Some(100));
    let now_ms = chrono::Utc::now().timestamp_millis().max(0) as u64;
    Ok(entries
        .into_iter()
        .map(|e| {
            let age_secs = now_ms.saturating_sub(e.timestamp_epoch_ms) / 1000;
            let timestamp = if age_secs < 60 {
                format!("{age_secs}s ago")
            } else if age_secs < 3600 {
                format!("{}m ago", age_secs / 60)
            } else {
                format!("{}h ago", age_secs / 3600)
            };
            RequestLogEntryDto {
                id: e.id.to_string(),
                timestamp,
                client_ip: e.client_ip,
                alias: e.alias.unwrap_or(e.requested_model),
                resolved_model: e.resolved_model,
                capability: e.capability,
                status: e.status,
                cold_start_ms: e.cold_start_ms,
                ttft_ms: e.ttft_ms.unwrap_or(0),
                tok_per_sec: e.tok_per_sec.unwrap_or(0.0),
                bytes: e.bytes,
            }
        })
        .collect())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerNodeConfigDto {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub api_key_ref: Option<String>,
    pub role: NodeRole,
    pub transport: PeerTransport,
    pub enabled: bool,
}

impl From<PeerNodeConfigDto> for PeerNodeConfig {
    fn from(v: PeerNodeConfigDto) -> Self {
        Self {
            id: v.id,
            name: v.name,
            base_url: v.base_url,
            api_key_ref: v.api_key_ref,
            role: v.role,
            transport: v.transport,
            enabled: v.enabled,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerModelSummaryDto {
    pub id: String,
    pub name: String,
    pub engine: String,
    pub size_bytes: u64,
    pub resident: bool,
    pub pin_policy: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerNodeStatusDto {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub role: NodeRole,
    pub transport: PeerTransport,
    pub online: bool,
    pub latency_ms: Option<u64>,
    pub chip: Option<String>,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub free_bytes: u64,
    pub pressure: String,
    pub engine_count: usize,
    pub loaded_model_count: usize,
    pub models: Vec<PeerModelSummaryDto>,
    pub error: Option<String>,
}

impl From<PeerNodeStatus> for PeerNodeStatusDto {
    fn from(s: PeerNodeStatus) -> Self {
        let models = s
            .models
            .into_iter()
            .map(|m| {
                let size_bytes = m.effective_bytes();
                let resident = m.is_resident();
                PeerModelSummaryDto {
                    id: m.id,
                    name: m.name,
                    engine: engine_kind_to_ui(m.engine).to_string(),
                    size_bytes,
                    resident,
                    pin_policy: m.pin_policy.to_string(),
                }
            })
            .collect();
        Self {
            id: s.id,
            name: s.name,
            base_url: s.base_url,
            role: s.role,
            transport: s.transport,
            online: s.online,
            latency_ms: s.latency_ms,
            chip: s.chip,
            total_bytes: s.total_bytes,
            used_bytes: s.used_bytes,
            free_bytes: s.free_bytes,
            pressure: pressure_to_ui(s.pressure_level).to_string(),
            engine_count: s.engine_count,
            loaded_model_count: s.loaded_model_count,
            models,
            error: s.error,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClusterMemorySummaryDto {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub free_bytes: u64,
    pub node_count: usize,
    pub online_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClusterSnapshotDto {
    pub local_node: PeerNodeStatusDto,
    pub peers: Vec<PeerNodeStatusDto>,
    pub summary: ClusterMemorySummaryDto,
}

impl From<ClusterSnapshot> for ClusterSnapshotDto {
    fn from(snap: ClusterSnapshot) -> Self {
        Self {
            local_node: PeerNodeStatusDto::from(snap.local_node),
            peers: snap.peers.into_iter().map(PeerNodeStatusDto::from).collect(),
            summary: ClusterMemorySummaryDto {
                total_bytes: snap.summary.total_bytes,
                used_bytes: snap.summary.used_bytes,
                free_bytes: snap.summary.free_bytes,
                node_count: snap.summary.node_count,
                online_count: snap.summary.online_count,
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelAssetDto {
    pub id: String,
    pub name: String,
    pub path: String,
    pub source: String,
    pub format: String,
    pub size_bytes: u64,
    pub modified_epoch_ms: u64,
    pub duplicate_group: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetInventoryDto {
    pub total_bytes: u64,
    pub total_count: usize,
    pub duplicate_reclaimable_bytes: u64,
    pub by_source: BTreeMap<String, u64>,
    pub assets: Vec<ModelAssetDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedWorkerStatusDto {
    pub id: String,
    pub name: String,
    pub engine: String,
    pub port: u16,
    pub running: bool,
    pub pid: Option<u32>,
    pub uptime_secs: u64,
    pub last_used_epoch_ms: u64,
    pub command: String,
    pub recent_logs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PurgeResultDto {
    pub ok: bool,
    pub unloaded_local: usize,
    pub unloaded_peers: usize,
    pub freed_bytes_est: u64,
    pub skipped_pinned: usize,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerUnloadResultDto {
    pub ok: bool,
    pub message: String,
}

#[tauri::command]
async fn get_cluster_status(
    state: State<'_, Arc<GatewayState>>,
) -> Result<ClusterSnapshotDto, String> {
    let snap = state.cluster.poll_cluster(state.inner()).await;
    Ok(ClusterSnapshotDto::from(snap))
}

#[tauri::command]
async fn upsert_peer_node(
    peer: PeerNodeConfigDto,
    api_key: Option<String>,
    state: State<'_, Arc<GatewayState>>,
) -> Result<ClusterSnapshotDto, String> {
    let mut cfg_peer: PeerNodeConfig = peer.into();
    if let Some(secret) = api_key.filter(|s| !s.trim().is_empty()) {
        let key_ref = cfg_peer
            .api_key_ref
            .clone()
            .unwrap_or_else(|| format!("peer-{}", cfg_peer.id));
        state
            .secrets
            .set(&key_ref, secret.trim())
            .map_err(|e| e.to_string())?;
        cfg_peer.api_key_ref = Some(key_ref);
    }
    {
        let mut cfg = state.config.write().await;
        if let Some(existing) = cfg.peers.iter_mut().find(|p| p.id == cfg_peer.id) {
            *existing = cfg_peer;
        } else {
            cfg.peers.push(cfg_peer);
        }
    }
    let _ = state.persist_config().await;
    state.cluster.invalidate_cache().await;
    let snap = state.cluster.poll_cluster(state.inner()).await;
    Ok(ClusterSnapshotDto::from(snap))
}

#[tauri::command]
async fn remove_peer_node(
    peer_id: String,
    state: State<'_, Arc<GatewayState>>,
) -> Result<ClusterSnapshotDto, String> {
    {
        let mut cfg = state.config.write().await;
        cfg.peers.retain(|p| p.id != peer_id);
    }
    let _ = state.persist_config().await;
    state.cluster.invalidate_cache().await;
    let snap = state.cluster.poll_cluster(state.inner()).await;
    Ok(ClusterSnapshotDto::from(snap))
}

#[tauri::command]
async fn unload_peer_model(
    peer_id: String,
    model_id: String,
    state: State<'_, Arc<GatewayState>>,
) -> Result<PeerUnloadResultDto, String> {
    let req = UnloadRequest {
        engine: None,
        model_id: model_id.clone(),
        port: None,
        force: Some(false),
    };
    match state
        .cluster
        .unload_on_peer(state.inner(), &peer_id, &req)
        .await
    {
        Ok((status, val)) => Ok(PeerUnloadResultDto {
            ok: status.is_success(),
            message: format!("Unload {model_id} on {peer_id} ({status}): {val}"),
        }),
        Err(err) => Ok(PeerUnloadResultDto {
            ok: false,
            message: format!("Peer unload failed: {err}"),
        }),
    }
}

#[tauri::command]
async fn get_model_assets(
    state: State<'_, Arc<GatewayState>>,
) -> Result<AssetInventoryDto, String> {
    let extra_dirs = state.config.read().await.asset_scan_dirs.clone();
    let inv = tokio::task::spawn_blocking(move || scan_model_assets(&extra_dirs))
        .await
        .map_err(|e| e.to_string())?;
    Ok(AssetInventoryDto {
        total_bytes: inv.total_bytes,
        total_count: inv.total_count,
        duplicate_reclaimable_bytes: inv.duplicate_reclaimable_bytes,
        by_source: inv.by_source,
        assets: inv
            .assets
            .into_iter()
            .map(|a| ModelAssetDto {
                id: a.id,
                name: a.name,
                path: a.path,
                source: a.source,
                format: a.format,
                size_bytes: a.size_bytes,
                modified_epoch_ms: a.modified_epoch_ms,
                duplicate_group: a.duplicate_group,
            })
            .collect(),
    })
}

#[tauri::command]
async fn delete_model_asset(
    path: String,
    state: State<'_, Arc<GatewayState>>,
) -> Result<u64, String> {
    let extra_dirs = state.config.read().await.asset_scan_dirs.clone();
    let allowed = allowed_asset_root_paths(&extra_dirs);
    let target = PathBuf::from(path);
    tokio::task::spawn_blocking(move || delete_asset_safe(&target, &allowed))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn list_managed_workers(
    state: State<'_, Arc<GatewayState>>,
) -> Result<Vec<ManagedWorkerStatusDto>, String> {
    let configs = state.config.read().await.managed_workers.clone();
    let list = state.supervisor.list(&configs);
    Ok(list
        .into_iter()
        .map(|w| ManagedWorkerStatusDto {
            id: w.id,
            name: w.name,
            engine: engine_kind_to_ui(w.engine).to_string(),
            port: w.port,
            running: w.running,
            pid: w.pid,
            uptime_secs: w.uptime_secs,
            last_used_epoch_ms: w.last_used_epoch_ms,
            command: w.command,
            recent_logs: w.recent_logs,
        })
        .collect())
}

#[tauri::command]
async fn start_managed_worker(
    id: String,
    state: State<'_, Arc<GatewayState>>,
) -> Result<ManagedWorkerStatusDto, String> {
    let cfg = state
        .config
        .read()
        .await
        .managed_workers
        .iter()
        .find(|w| w.id == id)
        .cloned()
        .ok_or_else(|| format!("Managed worker `{id}` not found"))?;
    let w = state.supervisor.start(&cfg).map_err(|e| e.to_string())?;
    Ok(ManagedWorkerStatusDto {
        id: w.id,
        name: w.name,
        engine: engine_kind_to_ui(w.engine).to_string(),
        port: w.port,
        running: w.running,
        pid: w.pid,
        uptime_secs: w.uptime_secs,
        last_used_epoch_ms: w.last_used_epoch_ms,
        command: w.command,
        recent_logs: w.recent_logs,
    })
}

#[tauri::command]
async fn stop_managed_worker(
    id: String,
    state: State<'_, Arc<GatewayState>>,
) -> Result<bool, String> {
    state.supervisor.stop(&id).map_err(|e| e.to_string())
}

#[tauri::command]
async fn purge_memory(
    include_peers: bool,
    state: State<'_, Arc<GatewayState>>,
) -> Result<PurgeResultDto, String> {
    let resp = state.purge_memory(include_peers).await;
    let unloaded_local = resp.unloaded_local.len();
    let skipped_pinned = resp.skipped_pinned.len();
    let unloaded_peers: usize = resp.peer_results.iter().map(|p| p.unloaded.len()).sum();
    let peer_freed: u64 = resp
        .peer_results
        .iter()
        .map(|p| p.estimated_freed_bytes)
        .sum();
    let total_freed = resp.estimated_freed_bytes.saturating_add(peer_freed);
    let msg = format!(
        "Purged {} local{} model(s), skipped {} Pinned",
        unloaded_local,
        if include_peers {
            format!(" + {unloaded_peers} peer")
        } else {
            String::new()
        },
        skipped_pinned
    );
    Ok(PurgeResultDto {
        ok: true,
        unloaded_local,
        unloaded_peers,
        freed_bytes_est: total_freed,
        skipped_pinned,
        message: msg,
    })
}

async fn format_tray_cluster_status(state: &GatewayState) -> String {
    let snap = state.cluster.cached_or_poll(state).await;
    let online_peers: Vec<&str> = snap
        .peers
        .iter()
        .filter(|p| p.online)
        .map(|p| p.id.as_str())
        .collect();
    if !online_peers.is_empty() {
        let used_gb = snap.summary.used_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        let total_gb = snap.summary.total_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        format!(
            "Cluster: {:.0} / {:.0} GB · {} online",
            used_gb,
            total_gb,
            online_peers.join(", ")
        )
    } else {
        format_tray_status()
    }
}

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn setup_tray(app: &tauri::App) -> tauri::Result<MenuItem<tauri::Wry>> {
    let status_item = MenuItem::with_id(app, "status", format_tray_status(), false, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let open_item = MenuItem::with_id(app, "open", "Open Console", true, None::<&str>)?;

    // Switch Profile submenu
    let prof_coding = MenuItem::with_id(app, "profile:coding", "Coding", true, None::<&str>)?;
    let prof_media = MenuItem::with_id(app, "profile:media", "Media & ComfyUI", true, None::<&str>)?;
    let prof_quiet = MenuItem::with_id(app, "profile:quiet", "Quiet", true, None::<&str>)?;
    let profiles_submenu = Submenu::with_items(
        app,
        "Switch Profile",
        true,
        &[&prof_coding, &prof_media, &prof_quiet],
    )?;

    // Resident Models submenu (quick unload hint; opens console for full model picker)
    let res_purge = MenuItem::with_id(
        app,
        "purge_memory",
        "Instant Memory Purge (Keep Pinned)",
        true,
        Some("CmdOrCtrl+Shift+Alt+M"),
    )?;
    let toggle_capture_item = MenuItem::with_id(
        app,
        "toggle_memory_capture",
        "Pause Memory Capture",
        true,
        None::<&str>,
    )?;
    let res_unload_idle = MenuItem::with_id(
        app,
        "unload_idle",
        "Unload Idle Models",
        true,
        None::<&str>,
    )?;
    let res_open = MenuItem::with_id(app, "open_models", "Manage in Models Tab…", true, None::<&str>)?;
    let resident_submenu = Submenu::with_items(
        app,
        "Resident Models",
        true,
        &[&res_purge, &toggle_capture_item, &res_unload_idle, &res_open],
    )?;

    let sep2 = PredefinedMenuItem::separator(app)?;
    let quit_item = MenuItem::with_id(app, "quit", "Quit UnifyMem", true, None::<&str>)?;

    let menu = Menu::with_items(
        app,
        &[
            &status_item,
            &sep1,
            &open_item,
            &profiles_submenu,
            &resident_submenu,
            &sep2,
            &quit_item,
        ],
    )?;

    let mut builder = TrayIconBuilder::with_id("unifymem-tray")
        .menu(&menu)
        .tooltip("UnifyMem — Unified Memory Control Plane")
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| {
            let id = event.id.as_ref();
            if id == "open" || id == "open_models" {
                show_main_window(app);
            } else if id == "toggle_memory_capture" {
                let handle = app.clone();
                let item = toggle_capture_item.clone();
                tauri::async_runtime::spawn(async move {
                    let state = handle.state::<Arc<GatewayState>>();
                    let next_paused = !state.is_screen_capture_paused();
                    state.set_screen_capture_paused(next_paused);
                    let label = if next_paused {
                        "Resume Memory Capture"
                    } else {
                        "Pause Memory Capture"
                    };
                    let _ = item.set_text(label);
                });
            } else if id == "purge_memory" {
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    let state = handle.state::<Arc<GatewayState>>();
                    let _ = state.purge_memory(false).await;
                });
            } else if id == "unload_idle" {
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    let state = handle.state::<Arc<GatewayState>>();
                    let _ = unload_idle_models(state).await;
                });
            } else if let Some(prof_id) = id.strip_prefix("profile:") {
                let prof_owned = prof_id.to_string();
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    let state = handle.state::<Arc<GatewayState>>();
                    let _ = state.activate_profile(&prof_owned).await;
                    let _ = state.persist_config().await;
                });
            } else if id == "quit" {
                app.exit(0);
            }
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });

    if let Ok(icon) = Image::from_bytes(include_bytes!("../icons/trayTemplate@2x.png")) {
        builder = builder.icon_templated(icon);
    } else if let Some(default_icon) = app.default_window_icon().cloned() {
        builder = builder.icon(default_icon);
    }

    let _tray = builder.build(app)?;
    Ok(status_item)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let config_path = UnifyMemConfig::default_config_path();
    let config = UnifyMemConfig::load_or_default(&config_path);
    let shared_state = Arc::new(GatewayState::new_with_config_path(
        config,
        Some(config_path),
    ));

    tauri::Builder::default()
        .manage(shared_state.clone())
        .setup(move |app| {
            let status_item = setup_tray(app)?;
            app.manage(TrayHandles {
                status_item: status_item.clone(),
            });

            // Spawn embedded OpenAI-compatible gateway sharing the exact same GatewayState.
            let gw_for_task = shared_state.clone();
            tauri::async_runtime::spawn(async move {
                let _ = serve_with_state(gw_for_task, std::future::pending::<()>()).await;
            });

            // 15-second background ticker updating macOS Menu Bar Tray status & tooltip.
            let app_handle = app.handle().clone();
            let ticker_state = app.state::<Arc<GatewayState>>().inner().clone();
            tauri::async_runtime::spawn(async move {
                let mut interval = tokio::time::interval(Duration::from_secs(15));
                loop {
                    interval.tick().await;
                    let text = format_tray_cluster_status(&ticker_state).await;
                    let _ = status_item.set_text(&text);
                    if let Some(tray) = app_handle.tray_by_id("unifymem-tray") {
                        let _ = tray.set_tooltip(Some(format!("UnifyMem · {text}")));
                    }
                }
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_dashboard_state,
            set_memory_reserve,
            set_auto_evict_mode,
            set_idle_evict_seconds,
            set_pin_policy,
            load_model,
            unload_model,
            unload_idle_models,
            apply_profile,
            set_gateway_remote,
            get_api_key,
            regenerate_api_key,
            discover_services,
            get_aliases,
            save_aliases,
            set_upstream_credential,
            get_request_logs,
            get_cluster_status,
            upsert_peer_node,
            remove_peer_node,
            unload_peer_model,
            get_model_assets,
            delete_model_asset,
            list_managed_workers,
            start_managed_worker,
            stop_managed_worker,
            purge_memory
        ])
        .run(tauri::generate_context!())
        .expect("error while running UnifyMem desktop application");
}
