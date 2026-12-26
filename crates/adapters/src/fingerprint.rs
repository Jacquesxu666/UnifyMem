use crate::build_http_client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use unifymem_core::EngineKind;

/// Result of fingerprinting a local TCP HTTP port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceFingerprint {
    Ollama,
    Omlx,
    OpenAiCompat,
    ComfyUi,
    WhisperServer,
    NonModelService,
    Offline,
    Unknown,
}

impl ServiceFingerprint {
    pub fn as_engine_kind(self) -> Option<EngineKind> {
        match self {
            ServiceFingerprint::Ollama => Some(EngineKind::Ollama),
            ServiceFingerprint::Omlx => Some(EngineKind::Omlx),
            ServiceFingerprint::OpenAiCompat => Some(EngineKind::OpenAiCompat),
            ServiceFingerprint::ComfyUi => Some(EngineKind::ComfyUi),
            ServiceFingerprint::WhisperServer => Some(EngineKind::WhisperServer),
            ServiceFingerprint::NonModelService
            | ServiceFingerprint::Offline
            | ServiceFingerprint::Unknown => None,
        }
    }

    pub fn is_model_service(self) -> bool {
        self.as_engine_kind().is_some()
    }
}

/// Detailed result returned when scanning/discovering a port.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredService {
    pub port: u16,
    pub url: String,
    pub fingerprint: ServiceFingerprint,
    pub engine_kind: Option<EngineKind>,
    pub name: String,
    pub version: Option<String>,
    pub requires_auth: bool,
    pub ignored: bool,
    pub detail: String,
}

/// Default ports scanned during discovery.
pub fn default_discovery_ports() -> Vec<u16> {
    vec![11434, 8001, 8080, 8188, 1234, 8081, 8082, 8000]
}

/// Fingerprints a single base URL (e.g. `http://127.0.0.1:8001`) using read-only HTTP GETs.
pub async fn fingerprint_url(
    base_url: &str,
    port: u16,
    ignored_ports: &[u16],
) -> DiscoveredService {
    let client = build_http_client(1200);
    let base = base_url.trim_end_matches('/');
    let ignored = ignored_ports.contains(&port);

    // 1. Ollama: /api/version + /api/tags
    if let Ok(resp) = client.get(format!("{base}/api/version")).send().await {
        if resp.status().is_success() {
            if let Ok(val) = resp.json::<Value>().await {
                if let Some(ver) = val.get("version").and_then(|v| v.as_str()) {
                    return DiscoveredService {
                        port,
                        url: base.to_string(),
                        fingerprint: ServiceFingerprint::Ollama,
                        engine_kind: Some(EngineKind::Ollama),
                        name: "Ollama".to_string(),
                        version: Some(ver.to_string()),
                        requires_auth: false,
                        ignored,
                        detail: format!("Ollama {ver} (/api/version)"),
                    };
                }
            }
        }
    }

    // 2. ComfyUI: /system_stats with comfyui_version
    if let Ok(resp) = client.get(format!("{base}/system_stats")).send().await {
        if resp.status().is_success() {
            if let Ok(val) = resp.json::<Value>().await {
                if let Some(ver) = val
                    .get("system")
                    .and_then(|s| s.get("comfyui_version"))
                    .and_then(|v| v.as_str())
                {
                    return DiscoveredService {
                        port,
                        url: base.to_string(),
                        fingerprint: ServiceFingerprint::ComfyUi,
                        engine_kind: Some(EngineKind::ComfyUi),
                        name: "ComfyUI".to_string(),
                        version: Some(ver.to_string()),
                        requires_auth: false,
                        ignored,
                        detail: format!("ComfyUI {ver} (/system_stats)"),
                    };
                }
            }
        }
    }

    // 3. Check /health for oMLX (engine_pool) or strata/OpenAI-compatible services
    let mut reachable = false;
    if let Ok(resp) = client.get(format!("{base}/health")).send().await {
        reachable = true;
        let status = resp.status();
        if status.is_success() {
            if let Ok(val) = resp.json::<Value>().await {
                if val.get("engine_pool").is_some() {
                    let requires_auth = probe_requires_auth(&client, base).await;
                    let version = val
                        .get("version")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                    return DiscoveredService {
                        port,
                        url: base.to_string(),
                        fingerprint: ServiceFingerprint::Omlx,
                        engine_kind: Some(EngineKind::Omlx),
                        name: "oMLX".to_string(),
                        version,
                        requires_auth,
                        ignored,
                        detail: "oMLX engine_pool detected at /health".to_string(),
                    };
                }
                if val.get("service").and_then(|v| v.as_str()) == Some("strata")
                    || (val.get("max_context").is_some() && val.get("model").is_some())
                {
                    let svc_name = val
                        .get("service")
                        .and_then(|v| v.as_str())
                        .unwrap_or("OpenAI Compatible")
                        .to_string();
                    return DiscoveredService {
                        port,
                        url: base.to_string(),
                        fingerprint: ServiceFingerprint::OpenAiCompat,
                        engine_kind: Some(EngineKind::OpenAiCompat),
                        name: svc_name.clone(),
                        version: val
                            .get("version")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string()),
                        requires_auth: false,
                        ignored,
                        detail: format!(
                            "OpenAI-compatible server ({svc_name}) detected at /health"
                        ),
                    };
                }
            }
        }
    }

    // 4. OpenAI-compatible /v1/models (200 or 401 implies a model endpoint)
    if let Ok(resp) = client.get(format!("{base}/v1/models")).send().await {
        reachable = true;
        let code = resp.status().as_u16();
        if code == 200 {
            if let Ok(val) = resp.json::<Value>().await {
                if val.get("data").and_then(|v| v.as_array()).is_some() {
                    return DiscoveredService {
                        port,
                        url: base.to_string(),
                        fingerprint: ServiceFingerprint::OpenAiCompat,
                        engine_kind: Some(EngineKind::OpenAiCompat),
                        name: format!("OpenAI Compatible ({port})"),
                        version: None,
                        requires_auth: false,
                        ignored,
                        detail: "OpenAI-compatible /v1/models endpoint responding".to_string(),
                    };
                }
            }
        } else if code == 401 {
            return DiscoveredService {
                port,
                url: base.to_string(),
                fingerprint: ServiceFingerprint::OpenAiCompat,
                engine_kind: Some(EngineKind::OpenAiCompat),
                name: format!("Protected Model API ({port})"),
                version: None,
                requires_auth: true,
                ignored,
                detail: "/v1/models returned 401 Unauthorized (API key required)".to_string(),
            };
        }
    }

    // 5. Whisper server check (/inference returning 400/405/200 or Server header mentioning whisper)
    if let Ok(resp) = client.get(format!("{base}/inference")).send().await {
        reachable = true;
        let server_hdr = resp
            .headers()
            .get(reqwest::header::SERVER)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        let code = resp.status().as_u16();
        if server_hdr.contains("whisper") || code == 405 {
            return DiscoveredService {
                port,
                url: base.to_string(),
                fingerprint: ServiceFingerprint::WhisperServer,
                engine_kind: Some(EngineKind::WhisperServer),
                name: "whisper-server".to_string(),
                version: None,
                requires_auth: false,
                ignored,
                detail: "whisper.cpp /inference endpoint detected".to_string(),
            };
        }
    }

    // 6. FastAPI / non-model service: has /openapi.json with no /v1/ model endpoints
    if let Ok(resp) = client.get(format!("{base}/openapi.json")).send().await {
        reachable = true;
        if resp.status().is_success() {
            if let Ok(val) = resp.json::<Value>().await {
                let has_model_paths = val
                    .get("paths")
                    .and_then(|p| p.as_object())
                    .map(|paths| {
                        paths.keys().any(|k| {
                            k.starts_with("/v1/models")
                                || k.starts_with("/v1/chat/completions")
                                || k.starts_with("/v1/embeddings")
                        })
                    })
                    .unwrap_or(false);
                if !has_model_paths {
                    let title = val
                        .get("info")
                        .and_then(|i| i.get("title"))
                        .and_then(|t| t.as_str())
                        .unwrap_or("Non-model HTTP Service");
                    return DiscoveredService {
                        port,
                        url: base.to_string(),
                        fingerprint: ServiceFingerprint::NonModelService,
                        engine_kind: None,
                        name: title.to_string(),
                        version: val
                            .get("info")
                            .and_then(|i| i.get("version"))
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string()),
                        requires_auth: false,
                        ignored: true,
                        detail: format!(
                            "Non-model service ({title}) detected via /openapi.json without /v1/* model paths"
                        ),
                    };
                }
            }
        }
    }

    if reachable {
        DiscoveredService {
            port,
            url: base.to_string(),
            fingerprint: ServiceFingerprint::Unknown,
            engine_kind: None,
            name: format!("Unknown Service ({port})"),
            version: None,
            requires_auth: false,
            ignored,
            detail: "HTTP service responded but did not match a known AI engine fingerprint"
                .to_string(),
        }
    } else {
        DiscoveredService {
            port,
            url: base.to_string(),
            fingerprint: ServiceFingerprint::Offline,
            engine_kind: None,
            name: format!("Port {port}"),
            version: None,
            requires_auth: false,
            ignored,
            detail: "No HTTP service listening".to_string(),
        }
    }
}

async fn probe_requires_auth(client: &reqwest::Client, base: &str) -> bool {
    client
        .get(format!("{base}/v1/models"))
        .send()
        .await
        .map(|r| r.status().as_u16() == 401)
        .unwrap_or(false)
}

/// Scans the given ports concurrently on `127.0.0.1` and returns their fingerprints.
pub async fn discover_local_services(
    ports: &[u16],
    ignored_ports: &[u16],
) -> Vec<DiscoveredService> {
    let mut set = tokio::task::JoinSet::new();
    let ignored = ignored_ports.to_vec();
    for &port in ports {
        let ig = ignored.clone();
        set.spawn(async move {
            let url = format!("http://127.0.0.1:{port}");
            fingerprint_url(&url, port, &ig).await
        });
    }
    let mut out = Vec::with_capacity(ports.len());
    while let Some(res) = set.join_next().await {
        if let Ok(item) = res {
            out.push(item);
        }
    }
    out.sort_by_key(|s| s.port);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{http::StatusCode, routing::get, Json, Router};
    use serde_json::json;

    async fn spawn_mock(app: Router) -> (u16, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (port, handle)
    }

    #[tokio::test]
    async fn fingerprints_omlx_service() {
        let app = Router::new()
            .route(
                "/health",
                get(|| async {
                    Json(json!({
                        "status": "ok",
                        "version": "0.8.6",
                        "engine_pool": { "max_memory_bytes": 1000 }
                    }))
                }),
            )
            .route("/v1/models", get(|| async { StatusCode::UNAUTHORIZED }));
        let (port, h) = spawn_mock(app).await;
        let res = fingerprint_url(&format!("http://127.0.0.1:{port}"), port, &[]).await;
        assert_eq!(res.fingerprint, ServiceFingerprint::Omlx);
        assert_eq!(res.engine_kind, Some(EngineKind::Omlx));
        assert!(res.requires_auth);
        assert_eq!(res.version.as_deref(), Some("0.8.6"));
        h.abort();
    }

    #[tokio::test]
    async fn fingerprints_strata_openai_compat() {
        let app = Router::new().route(
            "/health",
            get(|| async {
                Json(json!({
                    "service": "strata",
                    "model": "Qwen3.8-Flash",
                    "max_context": 131072,
                    "loaded": true
                }))
            }),
        );
        let (port, h) = spawn_mock(app).await;
        let res = fingerprint_url(&format!("http://127.0.0.1:{port}"), port, &[]).await;
        assert_eq!(res.fingerprint, ServiceFingerprint::OpenAiCompat);
        assert_eq!(res.name, "strata");
        h.abort();
    }

    #[tokio::test]
    async fn fingerprints_comfyui_service() {
        let app = Router::new().route(
            "/system_stats",
            get(|| async {
                Json(json!({
                    "system": { "comfyui_version": "0.46.0" }
                }))
            }),
        );
        let (port, h) = spawn_mock(app).await;
        let res = fingerprint_url(&format!("http://127.0.0.1:{port}"), port, &[]).await;
        assert_eq!(res.fingerprint, ServiceFingerprint::ComfyUi);
        assert_eq!(res.version.as_deref(), Some("0.46.0"));
        h.abort();
    }

    #[tokio::test]
    async fn fingerprints_ollama_service() {
        let app = Router::new().route(
            "/api/version",
            get(|| async { Json(json!({ "version": "0.6.5" })) }),
        );
        let (port, h) = spawn_mock(app).await;
        let res = fingerprint_url(&format!("http://127.0.0.1:{port}"), port, &[]).await;
        assert_eq!(res.fingerprint, ServiceFingerprint::Ollama);
        assert_eq!(res.version.as_deref(), Some("0.6.5"));
        h.abort();
    }

    #[tokio::test]
    async fn fingerprints_non_model_fastapi_service() {
        let app = Router::new().route(
            "/openapi.json",
            get(|| async {
                Json(json!({
                    "info": { "title": "mmds-ai", "version": "1.2.0" },
                    "paths": {
                        "/api/patients": {},
                        "/api/orders": {}
                    }
                }))
            }),
        );
        let (port, h) = spawn_mock(app).await;
        let res = fingerprint_url(&format!("http://127.0.0.1:{port}"), port, &[port]).await;
        assert_eq!(res.fingerprint, ServiceFingerprint::NonModelService);
        assert!(!res.fingerprint.is_model_service());
        assert!(res.ignored);
        assert_eq!(res.name, "mmds-ai");
        h.abort();
    }
}
