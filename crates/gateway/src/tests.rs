use crate::jobs::{JobManager, JobState};
use crate::orchestrator::{CircuitBreaker, MemorySnapshotProvider, Orchestrator};
use crate::{build_router, GatewayState};
use async_trait::async_trait;
use axum::{
    body::Body,
    extract::State as AxumState,
    http::{header, HeaderMap, Request as HttpRequest, StatusCode},
    response::Response,
    routing::{get, post},
    Json, Router,
};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc,
};
use std::time::Duration;
use tower::ServiceExt;
use unifymem_adapters::{
    AdapterError, AdapterRegistry, EngineAdapter, EngineHealth, EngineStatus, LoadResult,
    OmlxAdapter, UnloadResult,
};
use unifymem_core::{
    AutoEvictMode, Capability, EngineKind, ManagedWorkerConfig, ModelRecord, ModelState, NodeRole,
    PeerNodeConfig, PeerTransport, PinPolicy, PressureLevel, RouteAlias, SecretStore,
    UnifyMemConfig, GIB,
};
use unifymem_monitor::{now_epoch_ms, MemorySnapshot};

async fn spawn_mock_server(app: Router) -> (String, u16, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{addr}"), addr.port(), handle)
}

fn make_temp_artifacts_dir(label: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "unifymem-gw-artifacts-{label}-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    ))
}

async fn make_test_state_async(
    cfg: UnifyMemConfig,
    adapters: Vec<Arc<dyn EngineAdapter>>,
    orchestrator: Orchestrator,
    artifacts_label: &str,
) -> Arc<GatewayState> {
    let jobs = Arc::new(
        JobManager::new(make_temp_artifacts_dir(artifacts_label))
            .with_watch_timing(Duration::from_millis(25), Duration::from_secs(5)),
    );
    let state = GatewayState::new_with_options(
        cfg,
        None,
        SecretStore::in_memory(),
        Arc::new(orchestrator),
        jobs,
    );
    *state.registry.write().await = AdapterRegistry::new(adapters);
    Arc::new(state)
}

fn make_model(
    engine: EngineKind,
    name: &str,
    endpoint: &str,
    port: u16,
    state: ModelState,
    size_bytes: u64,
    pin_policy: PinPolicy,
    caps: &[Capability],
) -> ModelRecord {
    let mut capabilities = BTreeSet::new();
    for c in caps {
        capabilities.insert(*c);
    }
    ModelRecord {
        id: format!("{}:{name}", engine.as_str()),
        name: name.to_string(),
        engine,
        state,
        size_bytes,
        vram_bytes: if state == ModelState::Loaded {
            size_bytes
        } else {
            0
        },
        ram_bytes: 0,
        pid: None,
        port: Some(port),
        endpoint: Some(endpoint.to_string()),
        pin_policy,
        last_used_epoch_ms: 1000,
        context_length: Some(8192),
        quantization: Some("Q4_K_M".to_string()),
        family: Some("test".to_string()),
        unload_supported: true,
        capabilities,
        est_load_bytes: Some(size_bytes),
        max_context: Some(8192),
        metadata: BTreeMap::new(),
    }
}

fn fake_memory_provider(total_gb: u64, used_gb: u64) -> MemorySnapshotProvider {
    Arc::new(move || {
        let total = total_gb * GIB;
        let used = used_gb * GIB;
        Some(MemorySnapshot {
            timestamp_epoch_ms: now_epoch_ms(),
            total_bytes: total,
            active_bytes: used,
            wired_bytes: 0,
            compressed_bytes: 0,
            free_bytes: total.saturating_sub(used),
            inactive_bytes: 0,
            speculative_bytes: 0,
            used_bytes: used,
            swap_total_bytes: 0,
            swap_used_bytes: 0,
            pressure_level: PressureLevel::Normal,
            pressure_ratio: used as f32 / total.max(1) as f32,
            page_size_bytes: 16384,
            platform: "macos".to_string(),
        })
    })
}

/// Programmable mock adapter for deterministic orchestrator/gateway tests.
struct MockEngineAdapter {
    kind: EngineKind,
    name: String,
    endpoint: String,
    port: u16,
    models: std::sync::RwLock<Vec<ModelRecord>>,
    auth_header: Option<String>,
    load_delay: Duration,
    load_calls: Arc<AtomicUsize>,
    unload_calls: Arc<std::sync::Mutex<Vec<String>>>,
}

impl MockEngineAdapter {
    fn new(
        kind: EngineKind,
        name: &str,
        endpoint: &str,
        port: u16,
        models: Vec<ModelRecord>,
    ) -> Self {
        Self {
            kind,
            name: name.to_string(),
            endpoint: endpoint.to_string(),
            port,
            models: std::sync::RwLock::new(models),
            auth_header: None,
            load_delay: Duration::from_millis(0),
            load_calls: Arc::new(AtomicUsize::new(0)),
            unload_calls: Arc::new(std::sync::Mutex::new(Vec::new())),
        }
    }
}

#[async_trait]
impl EngineAdapter for MockEngineAdapter {
    fn kind(&self) -> EngineKind {
        self.kind
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn endpoint(&self) -> &str {
        &self.endpoint
    }

    fn port(&self) -> Option<u16> {
        Some(self.port)
    }

    fn auth_header(&self) -> Option<String> {
        self.auth_header.clone()
    }

    async fn probe(&self) -> EngineStatus {
        let models = self.models.read().unwrap().clone();
        EngineStatus {
            engine: self.kind,
            name: self.name.clone(),
            endpoint: self.endpoint.clone(),
            port: Some(self.port),
            health: EngineHealth::Online,
            version: Some("mock-1.0".to_string()),
            binary_found: true,
            process_pid: None,
            rss_bytes: 0,
            loaded_model_count: models.iter().filter(|m| m.is_resident()).count(),
            available_model_count: models.len(),
            models,
            detail: None,
        }
    }

    async fn list_models(&self) -> Result<Vec<ModelRecord>, AdapterError> {
        Ok(self.models.read().unwrap().clone())
    }

    async fn load_model(&self, model_id: &str) -> Result<LoadResult, AdapterError> {
        self.load_calls.fetch_add(1, Ordering::SeqCst);
        if !self.load_delay.is_zero() {
            tokio::time::sleep(self.load_delay).await;
        }
        {
            let mut guard = self.models.write().unwrap();
            for m in guard.iter_mut() {
                if m.name == model_id || m.id == model_id {
                    m.state = ModelState::Loaded;
                    m.vram_bytes = m.size_bytes;
                }
            }
        }
        Ok(LoadResult {
            engine: self.kind,
            model_id: model_id.to_string(),
            success: true,
            method: "mock_load".to_string(),
            message: format!("loaded {model_id}"),
        })
    }

    async fn is_ready(&self, model_id: &str) -> bool {
        self.models
            .read()
            .unwrap()
            .iter()
            .any(|m| (m.name == model_id || m.id == model_id) && m.is_resident())
    }

    async fn unload_model(&self, model_id: &str) -> Result<UnloadResult, AdapterError> {
        self.unload_calls.lock().unwrap().push(model_id.to_string());
        {
            let mut guard = self.models.write().unwrap();
            for m in guard.iter_mut() {
                if m.name == model_id || m.id == model_id {
                    m.state = ModelState::Available;
                    m.vram_bytes = 0;
                }
            }
        }
        Ok(UnloadResult {
            engine: self.kind,
            model_id: model_id.to_string(),
            success: true,
            method: "mock_unload".to_string(),
            message: format!("unloaded {model_id}"),
        })
    }
}

#[tokio::test]
async fn health_and_profiles_endpoints_respond() {
    let state = make_test_state_async(
        UnifyMemConfig::default(),
        vec![],
        Orchestrator::new(),
        "health-profiles",
    )
    .await;
    let app = build_router(state);

    let resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .uri("/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .uri("/v1/unify/profiles")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let resp = app
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/unify/profiles/media/activate")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn budget_update_validates_thresholds() {
    let state = make_test_state_async(
        UnifyMemConfig::default(),
        vec![],
        Orchestrator::new(),
        "budget-validate",
    )
    .await;
    let app = build_router(state);

    let resp = app
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/unify/budget")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"soft_pressure_threshold":0.95,"critical_pressure_threshold":0.90}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn bearer_auth_enforced_when_api_key_or_lan_set() {
    let mut cfg = UnifyMemConfig::default();
    cfg.allow_lan = true;
    let key = cfg.ensure_api_key();
    let state = make_test_state_async(cfg, vec![], Orchestrator::new(), "bearer-auth").await;
    let app = build_router(state);

    let health = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .uri("/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(health.status(), StatusCode::OK);

    let unauth = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .uri("/v1/unify/profiles")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    let wrong = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .uri("/v1/unify/profiles")
                .header("authorization", "Bearer um-sk-wrong")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);

    let ok = app
        .oneshot(
            HttpRequest::builder()
                .uri("/v1/unify/profiles")
                .header("authorization", format!("Bearer {key}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok.status(), StatusCode::OK);
}

#[tokio::test]
async fn sse_streaming_proxy_forwards_chunks() {
    async fn mock_sse() -> Response {
        let payload = concat!(
            "data: {\"id\":\"1\",\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\n",
            "data: {\"id\":\"1\",\"choices\":[{\"delta\":{\"content\":\"lo\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "text/event-stream")
            .body(Body::from(payload))
            .unwrap()
    }

    let (base_url, port, server) =
        spawn_mock_server(Router::new().route("/v1/chat/completions", post(mock_sse))).await;

    let adapter = Arc::new(MockEngineAdapter::new(
        EngineKind::Ollama,
        "Ollama",
        &base_url,
        port,
        vec![make_model(
            EngineKind::Ollama,
            "qwen3:8b",
            &base_url,
            port,
            ModelState::Loaded,
            5 * GIB,
            PinPolicy::Normal,
            &[Capability::Chat, Capability::Completion],
        )],
    ));

    let state = make_test_state_async(
        UnifyMemConfig::default(),
        vec![adapter],
        Orchestrator::new(),
        "sse-chunks",
    )
    .await;
    let app = build_router(state);

    let resp = app
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/chat/completions")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"model":"ollama/qwen3:8b","stream":true,"messages":[{"role":"user","content":"hi"}]}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let ct = resp
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(ct.contains("text/event-stream"));

    let body_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    let text = String::from_utf8(body_bytes.to_vec()).unwrap();
    assert!(text.contains("\"Hel\""));
    assert!(text.contains("\"lo\""));
    assert!(text.contains("[DONE]"));

    server.abort();
}

#[tokio::test]
async fn persist_config_writes_budget_changes() {
    let dir = std::env::temp_dir().join(format!(
        "unifymem-gw-persist-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    let cfg_path = dir.join("config.toml");
    let state = Arc::new(GatewayState::new_with_options(
        UnifyMemConfig::default(),
        Some(cfg_path.clone()),
        SecretStore::in_memory(),
        Arc::new(Orchestrator::new()),
        Arc::new(JobManager::new(dir.join("artifacts"))),
    ));
    *state.registry.write().await = AdapterRegistry::new(vec![]);
    let app = build_router(state);

    let resp = app
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/unify/budget")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"reserve_os_gb":1.5,"auto_evict_mode":"idle_only","idle_evict_seconds":420}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let reloaded = UnifyMemConfig::load_from_path(&cfg_path).expect("reload");
    // Reserve kept small so the test passes on CI runners with little RAM
    // (validation rejects a reserve >= physical memory).
    assert_eq!(reloaded.reserve_os_gb, 1.5);
    assert_eq!(reloaded.auto_evict_mode, AutoEvictMode::IdleOnly);
    assert_eq!(reloaded.idle_evict_seconds, 420);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn alias_and_capability_filtering_skips_incapable_models() {
    let (base_url, port, server) = spawn_mock_server(Router::new().route(
        "/v1/chat/completions",
        post(|Json(body): Json<serde_json::Value>| async move {
            let model = body["model"].as_str().unwrap_or("").to_string();
            Json(json!({
                "id": "chatcmpl-1",
                "model": model,
                "choices": [{ "message": { "role": "assistant", "content": "saw image" } }]
            }))
        }),
    ))
    .await;

    let adapter = Arc::new(MockEngineAdapter::new(
        EngineKind::Ollama,
        "Ollama",
        &base_url,
        port,
        vec![
            make_model(
                EngineKind::Ollama,
                "coder30",
                &base_url,
                port,
                ModelState::Loaded,
                18 * GIB,
                PinPolicy::Normal,
                &[Capability::Chat, Capability::Completion, Capability::Tools],
            ),
            make_model(
                EngineKind::Ollama,
                "gemma4",
                &base_url,
                port,
                ModelState::Loaded,
                10 * GIB,
                PinPolicy::Normal,
                &[
                    Capability::Chat,
                    Capability::Completion,
                    Capability::Vision,
                    Capability::AudioInput,
                ],
            ),
        ],
    ));

    let mut cfg = UnifyMemConfig::default();
    cfg.aliases = vec![RouteAlias {
        alias: "vision".to_string(),
        capability: Capability::Vision,
        // Intentionally list coder30 first to prove capability filtering skips it!
        candidates: vec!["ollama/coder30".to_string(), "ollama/gemma4".to_string()],
        fallback_on_error: true,
        inject_memory: None,
    }];

    let state = make_test_state_async(cfg, vec![adapter], Orchestrator::new(), "alias-cap").await;
    let app = build_router(state);

    let vision_req = json!({
        "model": "vision",
        "messages": [{
            "role": "user",
            "content": [
                {"type": "text", "text": "describe"},
                {"type": "image_url", "image_url": {"url": "data:image/png;base64,AAAA"}}
            ]
        }]
    });

    let resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/chat/completions")
                .header("content-type", "application/json")
                .body(Body::from(vision_req.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    let val: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(val["model"], "gemma4");

    // Direct vision request to coder30 must be rejected (404) because coder30 lacks Vision.
    let bad_vision_req = json!({
        "model": "ollama/coder30",
        "messages": [{
            "role": "user",
            "content": [
                {"type": "image_url", "image_url": {"url": "data:image/png;base64,AAAA"}}
            ]
        }]
    });
    let resp2 = app
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/chat/completions")
                .header("content-type", "application/json")
                .body(Body::from(bad_vision_req.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp2.status(), StatusCode::NOT_FOUND);

    server.abort();
}

#[tokio::test]
async fn single_flight_ten_concurrent_loads_trigger_one_upstream_load() {
    let (base_url, port, server) = spawn_mock_server(Router::new().route(
        "/v1/chat/completions",
        post(|| async {
            Json(json!({
                "id": "chatcmpl-sf",
                "choices": [{ "message": { "role": "assistant", "content": "ok" } }]
            }))
        }),
    ))
    .await;

    let mut mock = MockEngineAdapter::new(
        EngineKind::Ollama,
        "Ollama",
        &base_url,
        port,
        vec![make_model(
            EngineKind::Ollama,
            "cold-model",
            &base_url,
            port,
            ModelState::Available, // Unloaded!
            4 * GIB,
            PinPolicy::Normal,
            &[Capability::Chat, Capability::Completion],
        )],
    );
    mock.load_delay = Duration::from_millis(120);
    let load_calls = Arc::clone(&mock.load_calls);

    let orch = Orchestrator::new()
        .with_memory_provider(fake_memory_provider(128, 20))
        .with_timings(
            Duration::from_secs(10),
            Duration::from_millis(50),
            Duration::from_millis(15),
        );

    let state = make_test_state_async(
        UnifyMemConfig::default(),
        vec![Arc::new(mock)],
        orch,
        "single-flight",
    )
    .await;

    let target = state
        .orchestrator
        .resolve(&state, "ollama/cold-model", Capability::Chat)
        .await
        .unwrap();
    assert!(!target.currently_resident);

    let mut handles = Vec::new();
    for _ in 0..10 {
        let st = Arc::clone(&state);
        let tgt = target.clone();
        handles.push(tokio::spawn(async move {
            st.orchestrator.ensure_loaded(&st, &tgt, None).await
        }));
    }

    for h in handles {
        let res = h.await.unwrap();
        assert!(res.is_ok(), "ensure_loaded failed: {res:?}");
    }

    assert_eq!(
        load_calls.load(Ordering::SeqCst),
        1,
        "10 concurrent cold-starts must trigger exactly 1 load_model()"
    );
    server.abort();
}

#[tokio::test]
async fn admission_suggest_mode_returns_507_with_eviction_suggestion() {
    let (base_url, port, server) = spawn_mock_server(Router::new()).await;

    let adapter = Arc::new(MockEngineAdapter::new(
        EngineKind::Ollama,
        "Ollama",
        &base_url,
        port,
        vec![
            make_model(
                EngineKind::Ollama,
                "pinned-llm",
                &base_url,
                port,
                ModelState::Loaded,
                20 * GIB,
                PinPolicy::Pinned,
                &[Capability::Chat],
            ),
            make_model(
                EngineKind::Ollama,
                "idle-llm",
                &base_url,
                port,
                ModelState::Loaded,
                12 * GIB,
                PinPolicy::Idle,
                &[Capability::Chat],
            ),
            make_model(
                EngineKind::Ollama,
                "big-new",
                &base_url,
                port,
                ModelState::Available,
                14 * GIB,
                PinPolicy::Normal,
                &[Capability::Chat],
            ),
        ],
    ));

    let mut cfg = UnifyMemConfig::default();
    cfg.reserve_os_gb = 16.0; // 64 - 16 = 48 GB model limit
    cfg.auto_evict = true;
    cfg.auto_evict_mode = AutoEvictMode::Suggest;

    // 44 GB used -> only 4 GB available, need 14 GB -> deficit 10 GB.
    let orch = Orchestrator::new().with_memory_provider(fake_memory_provider(64, 44));
    let state = make_test_state_async(cfg, vec![adapter], orch, "admit-507").await;
    let app = build_router(state);

    let resp = app
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/chat/completions")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"model":"ollama/big-new","messages":[{"role":"user","content":"hi"}]}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::INSUFFICIENT_STORAGE);
    let body = axum::body::to_bytes(resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    let val: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(val["error"]["type"], "insufficient_memory");
    let candidates = val["error"]["eviction_suggestion"]["candidates"]
        .as_array()
        .unwrap();
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0]["name"], "idle-llm");
    assert!(
        !candidates.iter().any(|c| c["name"] == "pinned-llm"),
        "Pinned model must never be suggested for eviction"
    );

    server.abort();
}

#[tokio::test]
async fn admission_idle_only_evicts_idle_never_pinned() {
    let (base_url, port, server) = spawn_mock_server(Router::new().route(
        "/v1/chat/completions",
        post(|| async {
            Json(json!({
                "id": "ok-after-evict",
                "choices": [{ "message": { "role": "assistant", "content": "loaded!" } }]
            }))
        }),
    ))
    .await;

    let mock = MockEngineAdapter::new(
        EngineKind::Ollama,
        "Ollama",
        &base_url,
        port,
        vec![
            make_model(
                EngineKind::Ollama,
                "pinned-llm",
                &base_url,
                port,
                ModelState::Loaded,
                20 * GIB,
                PinPolicy::Pinned,
                &[Capability::Chat],
            ),
            make_model(
                EngineKind::Ollama,
                "idle-llm",
                &base_url,
                port,
                ModelState::Loaded,
                12 * GIB,
                PinPolicy::Idle,
                &[Capability::Chat],
            ),
            make_model(
                EngineKind::Ollama,
                "big-new",
                &base_url,
                port,
                ModelState::Available,
                14 * GIB,
                PinPolicy::Normal,
                &[Capability::Chat],
            ),
        ],
    );
    let unload_calls = Arc::clone(&mock.unload_calls);

    let mut cfg = UnifyMemConfig::default();
    cfg.reserve_os_gb = 16.0;
    cfg.auto_evict = true;
    cfg.auto_evict_mode = AutoEvictMode::IdleOnly;

    // 44 GB used -> 4 GB available, need 14 GB -> deficit 10 GB -> unloading idle-llm (12 GB) satisfies it!
    let orch = Orchestrator::new().with_memory_provider(fake_memory_provider(64, 44));
    let state = make_test_state_async(cfg, vec![Arc::new(mock)], orch, "admit-idle-only").await;
    let app = build_router(state);

    let resp = app
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/chat/completions")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"model":"ollama/big-new","messages":[{"role":"user","content":"hi"}]}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let unloaded = unload_calls.lock().unwrap().clone();
    assert_eq!(unloaded, vec!["idle-llm".to_string()]);
    assert!(!unloaded.contains(&"pinned-llm".to_string()));

    server.abort();
}

#[tokio::test]
async fn sse_keepalive_comments_emitted_during_slow_cold_start() {
    let (base_url, port, server) = spawn_mock_server(Router::new().route(
        "/v1/chat/completions",
        post(|| async {
            let sse =
                "data: {\"choices\":[{\"delta\":{\"content\":\"ready\"}}]}\n\ndata: [DONE]\n\n";
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "text/event-stream")
                .body(Body::from(sse))
                .unwrap()
        }),
    ))
    .await;

    let mut mock = MockEngineAdapter::new(
        EngineKind::Ollama,
        "Ollama",
        &base_url,
        port,
        vec![make_model(
            EngineKind::Ollama,
            "slow-model",
            &base_url,
            port,
            ModelState::Available,
            4 * GIB,
            PinPolicy::Normal,
            &[Capability::Chat],
        )],
    );
    mock.load_delay = Duration::from_millis(160);

    let orch = Orchestrator::new()
        .with_memory_provider(fake_memory_provider(128, 10))
        .with_timings(
            Duration::from_secs(10),
            Duration::from_millis(40), // fast keepalive tick for test
            Duration::from_millis(10),
        );

    let state = make_test_state_async(
        UnifyMemConfig::default(),
        vec![Arc::new(mock)],
        orch,
        "sse-keepalive",
    )
    .await;
    let app = build_router(Arc::clone(&state));

    let resp = app
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/chat/completions")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"model":"ollama/slow-model","stream":true,"messages":[{"role":"user","content":"hi"}]}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let body = axum::body::to_bytes(resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    let text = String::from_utf8(body.to_vec()).unwrap();
    assert!(
        text.contains(": unifymem loading ollama/slow-model"),
        "expected SSE keepalive comment in body, got: {text}"
    );
    assert!(text.contains("\"ready\""));
    assert!(text.contains("[DONE]"));

    // Verify metrics recorded the cold-start request (never storing prompt text).
    tokio::time::sleep(Duration::from_millis(20)).await;
    let recent = state.metrics.recent(Some(5));
    assert!(!recent.is_empty());
    assert!(recent[0].cold_start_ms >= 100);
    assert_eq!(recent[0].resolved_model, "ollama/slow-model");

    server.abort();
}

#[tokio::test]
async fn multipart_stt_passthrough_preserves_boundary_and_auth() {
    let (base_url, port, server) = spawn_mock_server(Router::new().route(
        "/v1/audio/transcriptions",
        post(|headers: HeaderMap, body: bytes::Bytes| async move {
            let ct = headers
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            let auth = headers
                .get(header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            if !ct.contains("multipart/form-data; boundary=TESTBOUNDARY") {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({"error": "missing boundary"})),
                );
            }
            if auth != "Bearer stt-secret" {
                return (StatusCode::UNAUTHORIZED, Json(json!({"error": "bad auth"})));
            }
            let text = String::from_utf8_lossy(&body);
            assert!(text.contains("RIFFFAKEWAV"));
            (
                StatusCode::OK,
                Json(json!({ "text": "hello from omlx stt" })),
            )
        }),
    ))
    .await;

    let mut mock = MockEngineAdapter::new(
        EngineKind::Omlx,
        "oMLX",
        &base_url,
        port,
        vec![make_model(
            EngineKind::Omlx,
            "whisper-large-v3",
            &base_url,
            port,
            ModelState::Loaded,
            2 * GIB,
            PinPolicy::Normal,
            &[Capability::Stt],
        )],
    );
    mock.auth_header = Some("Bearer stt-secret".to_string());

    let state = make_test_state_async(
        UnifyMemConfig::default(),
        vec![Arc::new(mock)],
        Orchestrator::new(),
        "stt-multipart",
    )
    .await;
    let app = build_router(state);

    let multipart_body = concat!(
        "--TESTBOUNDARY\r\n",
        "Content-Disposition: form-data; name=\"model\"\r\n\r\n",
        "stt\r\n",
        "--TESTBOUNDARY\r\n",
        "Content-Disposition: form-data; name=\"file\"; filename=\"clip.wav\"\r\n",
        "Content-Type: audio/wav\r\n\r\n",
        "RIFFFAKEWAV\r\n",
        "--TESTBOUNDARY--\r\n"
    );

    let resp = app
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/audio/transcriptions")
                .header(
                    header::CONTENT_TYPE,
                    "multipart/form-data; boundary=TESTBOUNDARY",
                )
                .body(Body::from(multipart_body))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    let val: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(val["text"], "hello from omlx stt");

    server.abort();
}

#[tokio::test]
async fn stt_falls_back_to_whisper_server_when_primary_unavailable() {
    let (whisper_url, whisper_port, whisper_srv) = spawn_mock_server(
        Router::new()
            .route("/health", get(|| async { StatusCode::OK }))
            .route(
                "/inference",
                post(|| async { Json(json!({ "text": "whisper fallback ok" })) }),
            ),
    )
    .await;

    let whisper_adapter = Arc::new(unifymem_adapters::WhisperServerAdapter::new(
        &whisper_url,
        None,
    ));
    let _ = whisper_port;

    let state = make_test_state_async(
        UnifyMemConfig::default(),
        vec![whisper_adapter],
        Orchestrator::new(),
        "stt-whisper-fallback",
    )
    .await;
    let app = build_router(state);

    // Valid WAV magic header ("RIFF....WAVE") so WhisperServerAdapter skips ffmpeg.
    let mut wav = b"RIFF\x24\x00\x00\x00WAVEfmt ".to_vec();
    wav.extend_from_slice(&[0u8; 32]);

    let mut body = Vec::new();
    body.extend_from_slice(b"--WBOUND\r\nContent-Disposition: form-data; name=\"file\"; filename=\"test.wav\"\r\nContent-Type: audio/wav\r\n\r\n");
    body.extend_from_slice(&wav);
    body.extend_from_slice(b"\r\n--WBOUND--\r\n");

    let resp = app
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/audio/transcriptions")
                .header(header::CONTENT_TYPE, "multipart/form-data; boundary=WBOUND")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    let val: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(val["text"], "whisper fallback ok");

    whisper_srv.abort();
}

#[tokio::test]
async fn binary_tts_passthrough_preserves_content_type_and_bytes() {
    let fake_mp3: Vec<u8> = vec![0xFF, 0xFB, 0x90, 0x64, 0x00, 0x01, 0x02, 0x03, 0xDE, 0xAD];
    let mp3_clone = fake_mp3.clone();

    let (base_url, port, server) = spawn_mock_server(Router::new().route(
        "/v1/audio/speech",
        post(move || {
            let bytes = mp3_clone.clone();
            async move {
                Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "audio/mpeg")
                    .body(Body::from(bytes))
                    .unwrap()
            }
        }),
    ))
    .await;

    let adapter = Arc::new(MockEngineAdapter::new(
        EngineKind::Omlx,
        "oMLX",
        &base_url,
        port,
        vec![make_model(
            EngineKind::Omlx,
            "kokoro-tts",
            &base_url,
            port,
            ModelState::Loaded,
            1 * GIB,
            PinPolicy::Normal,
            &[Capability::Tts],
        )],
    ));

    let state = make_test_state_async(
        UnifyMemConfig::default(),
        vec![adapter],
        Orchestrator::new(),
        "tts-binary",
    )
    .await;
    let app = build_router(state);

    let resp = app
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/audio/speech")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"model":"tts","input":"hello world","voice":"alloy"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("audio/mpeg")
    );
    let body = axum::body::to_bytes(resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    assert_eq!(body.as_ref(), fake_mp3.as_slice());

    server.abort();
}

#[tokio::test]
async fn upstream_auth_header_injection_401_then_200_via_credentials_api() {
    let expected_auth = "Bearer omlx-secret-xyz";
    let (base_url, _port, server) = spawn_mock_server(
        Router::new()
            .route(
                "/health",
                get(|| async { Json(json!({ "status": "ok", "engine_pool": {} })) }),
            )
            .route(
                "/v1/models",
                get(move |headers: HeaderMap| async move {
                    let ok = headers
                        .get(header::AUTHORIZATION)
                        .and_then(|v| v.to_str().ok())
                        == Some(expected_auth);
                    if !ok {
                        return (StatusCode::UNAUTHORIZED, Json(json!({"error": "unauthorized"})));
                    }
                    (
                        StatusCode::OK,
                        Json(json!({
                            "data": [{ "id": "Qwen4-35B", "loaded": true }]
                        })),
                    )
                }),
            )
            .route(
                "/v1/chat/completions",
                post(move |headers: HeaderMap| async move {
                    let ok = headers
                        .get(header::AUTHORIZATION)
                        .and_then(|v| v.to_str().ok())
                        == Some(expected_auth);
                    if !ok {
                        return (StatusCode::UNAUTHORIZED, Json(json!({"error": "unauthorized"})));
                    }
                    (
                        StatusCode::OK,
                        Json(json!({
                            "id": "ok-auth",
                            "choices": [{ "message": { "role": "assistant", "content": "authed!" } }]
                        })),
                    )
                }),
            ),
    )
    .await;

    let mut cfg = UnifyMemConfig::default();
    cfg.omlx_url = base_url.clone();
    cfg.omlx_credential_ref = Some("omlx-8001".to_string());

    let secrets = SecretStore::in_memory();
    let state = Arc::new(GatewayState::new_with_options(
        cfg,
        None,
        secrets.clone(),
        Arc::new(Orchestrator::new()),
        Arc::new(JobManager::new(make_temp_artifacts_dir("auth-inject"))),
    ));
    // Restrict registry to only our mock OmlxAdapter so tests don't probe live host ports.
    *state.registry.write().await = AdapterRegistry::new(vec![Arc::new(OmlxAdapter::new(
        &base_url,
        Some("omlx-8001".to_string()),
        secrets.clone(),
    ))]);

    let app = build_router(Arc::clone(&state));

    // 1. Without credential -> upstream returns 401.
    let resp1 = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/chat/completions")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"model":"omlx/Qwen4-35B","messages":[{"role":"user","content":"hi"}]}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp1.status(), StatusCode::UNAUTHORIZED);

    // 2. Store credential via PUT /v1/unify/credentials/omlx-8001 (never echoes secret).
    let put_resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("PUT")
                .uri("/v1/unify/credentials/omlx-8001")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"api_key":"omlx-secret-xyz"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(put_resp.status(), StatusCode::OK);
    let put_bytes = axum::body::to_bytes(put_resp.into_body(), 1024 * 16)
        .await
        .unwrap();
    let put_text = String::from_utf8(put_bytes.to_vec()).unwrap();
    assert!(!put_text.contains("omlx-secret-xyz"));
    assert!(put_text.contains("\"configured\":true"));

    // Restrict rebuilt registry to mock OmlxAdapter (sharing same SecretStore).
    *state.registry.write().await = AdapterRegistry::new(vec![Arc::new(OmlxAdapter::new(
        &base_url,
        Some("omlx-8001".to_string()),
        secrets,
    ))]);

    // 3. Now request succeeds with injected Bearer header -> 200 OK.
    let resp2 = app
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/chat/completions")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"model":"omlx/Qwen4-35B","messages":[{"role":"user","content":"hi"}]}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp2.status(), StatusCode::OK);

    server.abort();
}

#[tokio::test]
async fn fallback_on_502_and_circuit_breaker_trips_after_3_failures() {
    let primary_hits = Arc::new(AtomicUsize::new(0));
    let p_hits = Arc::clone(&primary_hits);

    let (primary_url, primary_port, primary_srv) = spawn_mock_server(Router::new().route(
        "/v1/chat/completions",
        post(move || {
            let hits = Arc::clone(&p_hits);
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                (
                    StatusCode::BAD_GATEWAY,
                    Json(json!({"error": "upstream 502"})),
                )
            }
        }),
    ))
    .await;

    let (backup_url, backup_port, backup_srv) = spawn_mock_server(Router::new().route(
        "/v1/chat/completions",
        post(|| async {
            Json(json!({
                "id": "backup-ok",
                "choices": [{ "message": { "role": "assistant", "content": "from-backup" } }]
            }))
        }),
    ))
    .await;

    let primary_adapter = Arc::new(MockEngineAdapter::new(
        EngineKind::Omlx,
        "oMLX-primary",
        &primary_url,
        primary_port,
        vec![make_model(
            EngineKind::Omlx,
            "primary-chat",
            &primary_url,
            primary_port,
            ModelState::Loaded,
            4 * GIB,
            PinPolicy::Normal,
            &[Capability::Chat],
        )],
    ));
    let backup_adapter = Arc::new(MockEngineAdapter::new(
        EngineKind::Ollama,
        "Ollama-backup",
        &backup_url,
        backup_port,
        vec![make_model(
            EngineKind::Ollama,
            "backup-chat",
            &backup_url,
            backup_port,
            ModelState::Loaded,
            4 * GIB,
            PinPolicy::Normal,
            &[Capability::Chat],
        )],
    ));

    let mut cfg = UnifyMemConfig::default();
    cfg.aliases = vec![RouteAlias {
        alias: "fast".to_string(),
        capability: Capability::Chat,
        candidates: vec![
            "omlx/primary-chat".to_string(),
            "ollama/backup-chat".to_string(),
        ],
        fallback_on_error: true,
        inject_memory: None,
    }];

    let orch =
        Orchestrator::new().with_circuit_breaker(CircuitBreaker::new(3, Duration::from_secs(30)));
    let state = make_test_state_async(
        cfg,
        vec![primary_adapter, backup_adapter],
        orch,
        "fallback-cb",
    )
    .await;
    let app = build_router(Arc::clone(&state));

    // Send 4 requests: first 3 hit primary (502) and fall back to backup (200);
    // after 3rd failure, circuit opens -> 4th request skips primary completely!
    for i in 0..4 {
        let resp = app
            .clone()
            .oneshot(
                HttpRequest::builder()
                    .method("POST")
                    .uri("/v1/chat/completions")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"model":"fast","messages":[{"role":"user","content":"ping"}]}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::OK,
            "request {i} should fall back to 200"
        );
        let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 64)
            .await
            .unwrap();
        let val: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(val["choices"][0]["message"]["content"], "from-backup");
    }

    assert_eq!(
        primary_hits.load(Ordering::SeqCst),
        3,
        "circuit breaker should open after 3 failures and skip primary on 4th request"
    );
    assert!(state
        .orchestrator
        .circuit_breaker
        .open_remaining(&primary_url)
        .is_some());

    primary_srv.abort();
    backup_srv.abort();
}

#[derive(Clone)]
struct MockComfyState {
    interrupt_called: Arc<AtomicBool>,
    complete_immediately: Arc<AtomicBool>,
    png_bytes: Vec<u8>,
}

#[tokio::test]
async fn comfyui_job_lifecycle_submit_progress_succeed_and_cancel() {
    let fake_png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3, 4];
    let mock_state = MockComfyState {
        interrupt_called: Arc::new(AtomicBool::new(false)),
        complete_immediately: Arc::new(AtomicBool::new(true)),
        png_bytes: fake_png.clone(),
    };

    let comfy_router = Router::new()
        .route(
            "/prompt",
            post(|| async { Json(json!({ "prompt_id": "prompt-123" })) }),
        )
        .route(
            "/history/{id}",
            get(|AxumState(st): AxumState<MockComfyState>| async move {
                if !st.complete_immediately.load(Ordering::SeqCst) {
                    return Json(json!({}));
                }
                Json(json!({
                    "prompt-123": {
                        "status": { "completed": true, "status_str": "success" },
                        "outputs": {
                            "9": {
                                "images": [{
                                    "filename": "render_00001.png",
                                    "subfolder": "",
                                    "type": "output"
                                }]
                            }
                        }
                    }
                }))
            }),
        )
        .route(
            "/view",
            get(|AxumState(st): AxumState<MockComfyState>| async move {
                Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "image/png")
                    .body(Body::from(st.png_bytes.clone()))
                    .unwrap()
            }),
        )
        .route(
            "/interrupt",
            post(|AxumState(st): AxumState<MockComfyState>| async move {
                st.interrupt_called.store(true, Ordering::SeqCst);
                StatusCode::OK
            }),
        )
        .with_state(mock_state.clone());

    let (comfy_url, comfy_port, comfy_srv) = spawn_mock_server(comfy_router).await;

    let comfy_adapter = Arc::new(MockEngineAdapter::new(
        EngineKind::ComfyUi,
        "ComfyUI",
        &comfy_url,
        comfy_port,
        vec![
            make_model(
                EngineKind::ComfyUi,
                "image_minimax_h3",
                &comfy_url,
                comfy_port,
                ModelState::Loaded,
                6 * GIB,
                PinPolicy::Normal,
                &[Capability::ImageGen],
            ),
            make_model(
                EngineKind::ComfyUi,
                "video_wan22_ti2v",
                &comfy_url,
                comfy_port,
                ModelState::Loaded,
                16 * GIB,
                PinPolicy::Normal,
                &[Capability::VideoGen],
            ),
        ],
    ));

    let state = make_test_state_async(
        UnifyMemConfig::default(),
        vec![comfy_adapter],
        Orchestrator::new().with_memory_provider(fake_memory_provider(128, 20)),
        "comfy-jobs",
    )
    .await;
    let artifacts_root = state.jobs.artifacts_dir().to_path_buf();
    let app = build_router(Arc::clone(&state));

    // 1. Synchronous POST /v1/images/generations -> 200 OK with URL + downloadable artifact.
    let img_resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/images/generations")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"prompt":"a cybernetic owl","size":"512x512","steps":4}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(img_resp.status(), StatusCode::OK);
    let img_bytes = axum::body::to_bytes(img_resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    let img_val: serde_json::Value = serde_json::from_slice(&img_bytes).unwrap();
    let artifact_url = img_val["data"][0]["url"].as_str().unwrap().to_string();
    assert!(artifact_url.starts_with("/v1/unify/artifacts/"));

    // Download the generated artifact via GET /v1/unify/artifacts/{job_id}/{file}.
    let art_resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .uri(&artifact_url)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(art_resp.status(), StatusCode::OK);
    assert_eq!(
        art_resp
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("image/png")
    );
    let art_bytes = axum::body::to_bytes(art_resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    assert_eq!(art_bytes.as_ref(), fake_png.as_slice());

    // 2. Async video job that stays pending, then cancel via DELETE /v1/unify/jobs/{id} -> hits /interrupt!
    mock_state
        .complete_immediately
        .store(false, Ordering::SeqCst);
    let vid_resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/videos")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"prompt":"ocean waves","frames":16,"fps":12}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(vid_resp.status(), StatusCode::ACCEPTED);
    let vid_bytes = axum::body::to_bytes(vid_resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    let vid_val: serde_json::Value = serde_json::from_slice(&vid_bytes).unwrap();
    let video_job_id = vid_val["job_id"].as_str().unwrap().to_string();

    // Give background worker a moment to submit /prompt and enter Running.
    tokio::time::sleep(Duration::from_millis(80)).await;

    let cancel_resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("DELETE")
                .uri(format!("/v1/unify/jobs/{video_job_id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cancel_resp.status(), StatusCode::OK);
    let cancelled_job = state.jobs.get(&video_job_id).await.unwrap();
    assert_eq!(cancelled_job.state, JobState::Cancelled);
    assert!(
        mock_state.interrupt_called.load(Ordering::SeqCst),
        "DELETE /v1/unify/jobs/{{id}} must call ComfyUI /interrupt"
    );

    comfy_srv.abort();
    let _ = std::fs::remove_dir_all(&artifacts_root);
}

#[tokio::test]
async fn profile_activation_executes_unload_others_and_preload() {
    let (base_url, port, server) = spawn_mock_server(Router::new()).await;

    let mock = MockEngineAdapter::new(
        EngineKind::Ollama,
        "Ollama",
        &base_url,
        port,
        vec![
            make_model(
                EngineKind::Ollama,
                "pinned-core",
                &base_url,
                port,
                ModelState::Loaded,
                4 * GIB,
                PinPolicy::Pinned,
                &[Capability::Chat],
            ),
            make_model(
                EngineKind::Ollama,
                "temp-chat",
                &base_url,
                port,
                ModelState::Loaded,
                8 * GIB,
                PinPolicy::Normal,
                &[Capability::Chat],
            ),
            make_model(
                EngineKind::Ollama,
                "qwen-coder",
                &base_url,
                port,
                ModelState::Available,
                6 * GIB,
                PinPolicy::Normal,
                &[Capability::Chat, Capability::Completion],
            ),
        ],
    );
    let unload_calls = Arc::clone(&mock.unload_calls);
    let load_calls = Arc::clone(&mock.load_calls);

    let mut cfg = UnifyMemConfig::default();
    cfg.aliases = vec![RouteAlias {
        alias: "coder".to_string(),
        capability: Capability::Chat,
        candidates: vec!["ollama/qwen-coder".to_string()],
        fallback_on_error: true,
        inject_memory: None,
    }];

    let state = make_test_state_async(
        cfg,
        vec![Arc::new(mock)],
        Orchestrator::new(),
        "profile-act",
    )
    .await;
    let app = build_router(state);

    // 1. Activate `quiet` (unload_others=true) -> unloads temp-chat, spares pinned-core.
    let quiet_resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/unify/profiles/quiet/activate")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(quiet_resp.status(), StatusCode::OK);
    let unloaded = unload_calls.lock().unwrap().clone();
    assert!(unloaded.contains(&"temp-chat".to_string()));
    assert!(!unloaded.contains(&"pinned-core".to_string()));

    // 2. Activate `coding` (preload=["coder", "embed"]) -> triggers load_model for ollama/qwen-coder.
    let coding_resp = app
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/unify/profiles/coding/activate")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(coding_resp.status(), StatusCode::OK);
    assert_eq!(load_calls.load(Ordering::SeqCst), 1);

    server.abort();
}

#[tokio::test]
async fn async_image_job_sse_events_and_b64_json_response() {
    let fake_png = vec![0x89, b'P', b'N', b'G', 9, 8, 7, 6];
    let mock_state = MockComfyState {
        interrupt_called: Arc::new(AtomicBool::new(false)),
        complete_immediately: Arc::new(AtomicBool::new(true)),
        png_bytes: fake_png.clone(),
    };

    let comfy_router = Router::new()
        .route(
            "/prompt",
            post(|| async { Json(json!({ "prompt_id": "prompt-async-1" })) }),
        )
        .route(
            "/history/{id}",
            get(|| async {
                Json(json!({
                    "prompt-async-1": {
                        "status": { "completed": true, "status_str": "success" },
                        "outputs": {
                            "9": {
                                "images": [{
                                    "filename": "async_out.png",
                                    "subfolder": "",
                                    "type": "output"
                                }]
                            }
                        }
                    }
                }))
            }),
        )
        .route(
            "/view",
            get(|AxumState(st): AxumState<MockComfyState>| async move {
                Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "image/png")
                    .body(Body::from(st.png_bytes.clone()))
                    .unwrap()
            }),
        )
        .with_state(mock_state);

    let (comfy_url, comfy_port, comfy_srv) = spawn_mock_server(comfy_router).await;
    let comfy_adapter = Arc::new(MockEngineAdapter::new(
        EngineKind::ComfyUi,
        "ComfyUI",
        &comfy_url,
        comfy_port,
        vec![make_model(
            EngineKind::ComfyUi,
            "image_minimax_h3",
            &comfy_url,
            comfy_port,
            ModelState::Loaded,
            6 * GIB,
            PinPolicy::Normal,
            &[Capability::ImageGen],
        )],
    ));

    let state = make_test_state_async(
        UnifyMemConfig::default(),
        vec![comfy_adapter],
        Orchestrator::new().with_memory_provider(fake_memory_provider(128, 20)),
        "comfy-async-b64",
    )
    .await;
    let artifacts_root = state.jobs.artifacts_dir().to_path_buf();
    let app = build_router(Arc::clone(&state));

    // 1. ?async=true returns 202 Accepted with job
    let async_resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/images/generations?async=true")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"prompt":"sunset mountains"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(async_resp.status(), StatusCode::ACCEPTED);
    let async_bytes = axum::body::to_bytes(async_resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    let async_val: serde_json::Value = serde_json::from_slice(&async_bytes).unwrap();
    let job_id = async_val["job"]["id"].as_str().unwrap().to_string();

    // 2. SSE /v1/unify/jobs/{id}/events streams completion event
    let sse_resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .uri(format!("/v1/unify/jobs/{job_id}/events"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(sse_resp.status(), StatusCode::OK);
    let sse_bytes = axum::body::to_bytes(sse_resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    let sse_text = String::from_utf8(sse_bytes.to_vec()).unwrap();
    assert!(sse_text.contains("\"succeeded\""), "SSE output: {sse_text}");

    // 3. Sync b64_json mode returns base64-encoded image bytes
    let b64_resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/images/generations")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"prompt":"starry sky","response_format":"b64_json"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(b64_resp.status(), StatusCode::OK);
    let b64_bytes = axum::body::to_bytes(b64_resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    let b64_val: serde_json::Value = serde_json::from_slice(&b64_bytes).unwrap();
    use base64::Engine as _;
    let expected_b64 = base64::engine::general_purpose::STANDARD.encode(&fake_png);
    assert_eq!(b64_val["data"][0]["b64_json"], expected_b64);

    // 4. GET /v1/unify/jobs lists both jobs
    let list_resp = app
        .oneshot(
            HttpRequest::builder()
                .uri("/v1/unify/jobs")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(list_resp.status(), StatusCode::OK);
    let list_bytes = axum::body::to_bytes(list_resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    let list_val: serde_json::Value = serde_json::from_slice(&list_bytes).unwrap();
    assert_eq!(list_val["count"], 2);

    comfy_srv.abort();
    let _ = std::fs::remove_dir_all(&artifacts_root);
}

#[tokio::test]
async fn video_admission_returns_507_before_launching_comfyui() {
    let prompt_called = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&prompt_called);
    let (comfy_url, comfy_port, comfy_srv) = spawn_mock_server(Router::new().route(
        "/prompt",
        post(move || {
            flag.store(true, Ordering::SeqCst);
            async { Json(json!({ "prompt_id": "should-not-run" })) }
        }),
    ))
    .await;

    let comfy_adapter = Arc::new(MockEngineAdapter::new(
        EngineKind::ComfyUi,
        "ComfyUI",
        &comfy_url,
        comfy_port,
        vec![make_model(
            EngineKind::ComfyUi,
            "video_wan22_ti2v",
            &comfy_url,
            comfy_port,
            ModelState::Available,
            24 * GIB, // Heavy video model
            PinPolicy::Normal,
            &[Capability::VideoGen],
        )],
    ));

    let mut cfg = UnifyMemConfig::default();
    cfg.reserve_os_gb = 16.0;
    cfg.auto_evict_mode = AutoEvictMode::Suggest;

    // 64 GB total - 16 GB OS = 48 GB limit; 40 GB used -> only 8 GB available < 24 GB needed!
    let orch = Orchestrator::new().with_memory_provider(fake_memory_provider(64, 40));
    let state = make_test_state_async(cfg, vec![comfy_adapter], orch, "video-admit-507").await;
    let app = build_router(state);

    let resp = app
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/videos")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"prompt":"astronaut riding horse"}"#))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::INSUFFICIENT_STORAGE);
    assert!(
        !prompt_called.load(Ordering::SeqCst),
        "ComfyUI /prompt must NOT be called when video admission fails"
    );

    comfy_srv.abort();
}

#[tokio::test]
async fn control_plane_aliases_models_load_unload_and_multimodal_routes() {
    let (base_url, port, server) = spawn_mock_server(
        Router::new()
            .route(
                "/v1/responses",
                post(|| async { Json(json!({ "id": "resp-1", "output": "ok" })) }),
            )
            .route(
                "/v1/messages",
                post(|| async {
                    Json(json!({ "id": "msg-1", "content": [{"type":"text","text":"hi"}] }))
                }),
            )
            .route(
                "/v1/rerank",
                post(|| async {
                    Json(json!({ "results": [{"index": 0, "relevance_score": 0.99}] }))
                }),
            ),
    )
    .await;

    let mock = MockEngineAdapter::new(
        EngineKind::Omlx,
        "oMLX",
        &base_url,
        port,
        vec![
            make_model(
                EngineKind::Omlx,
                "Qwen4-35B",
                &base_url,
                port,
                ModelState::Loaded,
                20 * GIB,
                PinPolicy::Normal,
                &[Capability::Chat, Capability::Completion],
            ),
            make_model(
                EngineKind::Omlx,
                "bge-reranker",
                &base_url,
                port,
                ModelState::Loaded,
                2 * GIB,
                PinPolicy::Normal,
                &[Capability::Rerank],
            ),
        ],
    );
    let load_calls = Arc::clone(&mock.load_calls);
    let unload_calls = Arc::clone(&mock.unload_calls);

    let state = make_test_state_async(
        UnifyMemConfig::default(),
        vec![Arc::new(mock)],
        Orchestrator::new(),
        "control-plane",
    )
    .await;
    let app = build_router(state);

    // PUT & GET /v1/unify/aliases
    let put_aliases = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("PUT")
                .uri("/v1/unify/aliases")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"[{"alias":"rerank","capability":"rerank","candidates":["omlx/bge-reranker"],"fallback_on_error":true}]"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(put_aliases.status(), StatusCode::OK);

    // POST /v1/responses, /v1/messages, /v1/rerank
    for (uri, body) in [
        (
            "/v1/responses",
            r#"{"model":"omlx/Qwen4-35B","input":"hi"}"#,
        ),
        (
            "/v1/messages",
            r#"{"model":"omlx/Qwen4-35B","messages":[{"role":"user","content":"hi"}]}"#,
        ),
        (
            "/v1/rerank",
            r#"{"model":"rerank","query":"rust","documents":["rust lang","cooking"]}"#,
        ),
    ] {
        let resp = app
            .clone()
            .oneshot(
                HttpRequest::builder()
                    .method("POST")
                    .uri(uri)
                    .header("content-type", "application/json")
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::OK,
            "route {uri} should return 200"
        );
    }

    // POST /v1/unify/models/{engine}/{id}/load and /unload
    let load_resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/unify/models/omlx/Qwen4-35B/load")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(load_resp.status(), StatusCode::OK);
    assert_eq!(load_calls.load(Ordering::SeqCst), 1);

    let unload_resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/unify/models/omlx/Qwen4-35B/unload")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unload_resp.status(), StatusCode::OK);
    assert_eq!(
        unload_calls.lock().unwrap().as_slice(),
        &["Qwen4-35B".to_string()]
    );

    // GET /v1/unify/requests & /v1/unify/metrics
    let reqs_resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .uri("/v1/unify/requests?limit=10")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reqs_resp.status(), StatusCode::OK);
    let reqs_bytes = axum::body::to_bytes(reqs_resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    let reqs_val: serde_json::Value = serde_json::from_slice(&reqs_bytes).unwrap();
    assert_eq!(reqs_val["count"], 3);

    let metrics_resp = app
        .oneshot(
            HttpRequest::builder()
                .uri("/v1/unify/metrics")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(metrics_resp.status(), StatusCode::OK);
    let m_bytes = axum::body::to_bytes(metrics_resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    let m_val: serde_json::Value = serde_json::from_slice(&m_bytes).unwrap();
    assert_eq!(m_val["total_requests"], 3);

    server.abort();
}

#[tokio::test]
async fn cluster_polling_aggregates_nodes_and_peer_management() {
    // 1. Spawn a mock 64 GB peer gateway on localhost.
    let peer_mock_adapter = Arc::new(MockEngineAdapter::new(
        EngineKind::Ollama,
        "Ollama",
        "http://127.0.0.1:19999",
        19999,
        vec![make_model(
            EngineKind::Ollama,
            "qwen3:32b",
            "http://127.0.0.1:19999",
            19999,
            ModelState::Loaded,
            18 * GIB,
            PinPolicy::Normal,
            &[Capability::Chat, Capability::Completion],
        )],
    ));
    let peer_unloads = Arc::clone(&peer_mock_adapter.unload_calls);

    let mut peer_cfg = UnifyMemConfig::default();
    peer_cfg.peers.clear();
    let peer_state = make_test_state_async(
        peer_cfg,
        vec![peer_mock_adapter],
        Orchestrator::new().with_memory_provider(fake_memory_provider(64, 16)),
        "cluster-peer",
    )
    .await;
    let peer_app = build_router(peer_state);
    let (peer_url, _peer_port, peer_srv) = spawn_mock_server(peer_app).await;

    // 2. Build primary 128 GB gateway pointing to our mock 64 GB peer.
    let mut primary_cfg = UnifyMemConfig::default();
    primary_cfg.peers = vec![PeerNodeConfig {
        id: "peer-mac".to_string(),
        name: "Peer Mac (Thunderbolt)".to_string(),
        base_url: peer_url.clone(),
        api_key_ref: None,
        role: NodeRole::Worker,
        transport: PeerTransport::Thunderbolt5,
        enabled: true,
    }];
    let primary_state = make_test_state_async(
        primary_cfg,
        vec![],
        Orchestrator::new().with_memory_provider(fake_memory_provider(128, 80)),
        "cluster-primary",
    )
    .await;
    let app = build_router(primary_state);

    // 3. GET /v1/unify/cluster aggregates 128 GB + 64 GB = 192 GB.
    let cluster_resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .uri("/v1/unify/cluster")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cluster_resp.status(), StatusCode::OK);
    let body = axum::body::to_bytes(cluster_resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    let snap: unifymem_core::ClusterSnapshot = serde_json::from_slice(&body).unwrap();
    assert_eq!(snap.summary.total_bytes, 192 * GIB);
    assert_eq!(snap.summary.used_bytes, 96 * GIB);
    assert_eq!(snap.summary.free_bytes, 96 * GIB);
    assert_eq!(snap.summary.node_count, 2);
    assert_eq!(snap.summary.online_count, 2);
    assert!(snap.peers[0].online);
    assert!(snap.peers[0].latency_ms.is_some());

    // 4. GET /v1/models lists aggregated peer models (`peer:peer-mac/ollama/qwen3:32b`).
    let models_resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .uri("/v1/models")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(models_resp.status(), StatusCode::OK);
    let m_bytes = axum::body::to_bytes(models_resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    let m_text = String::from_utf8(m_bytes.to_vec()).unwrap();
    assert!(
        m_text.contains("peer:peer-mac/ollama/qwen3:32b"),
        "expected peer model in /v1/models, got: {m_text}"
    );

    // 5. POST /v1/unify/cluster/peers/peer-mac/unload forwards unload to peer.
    let unload_resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/unify/cluster/peers/peer-mac/unload")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"model_id":"ollama/qwen3:32b"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unload_resp.status(), StatusCode::OK);
    assert_eq!(
        peer_unloads.lock().unwrap().as_slice(),
        &["qwen3:32b".to_string()]
    );

    // 6. POST /v1/unify/cluster/peers & DELETE /v1/unify/cluster/peers/{id}
    let add_resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/unify/cluster/peers")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"id":"mini32","name":"Mac Mini 32G","base_url":"http://192.168.1.50:11435","transport":"lan","enabled":true}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(add_resp.status(), StatusCode::OK);

    let del_resp = app
        .oneshot(
            HttpRequest::builder()
                .method("DELETE")
                .uri("/v1/unify/cluster/peers/mini32")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_resp.status(), StatusCode::OK);

    peer_srv.abort();
}

#[tokio::test]
async fn remote_peer_sse_streaming_via_header_and_peer_prefix() {
    let (peer_url, _peer_port, peer_srv) = spawn_mock_server(Router::new().route(
        "/v1/chat/completions",
        post(|headers: HeaderMap, Json(body): Json<serde_json::Value>| async move {
            // Peer must receive anti-loop `X-UnifyMem-Node: local` and unwrapped model name.
            assert_eq!(
                headers
                    .get("x-unifymem-node")
                    .and_then(|v| v.to_str().ok()),
                Some("local")
            );
            let model = body["model"].as_str().unwrap_or("");
            let sse = format!(
                "data: {{\"model\":\"{model}\",\"choices\":[{{\"delta\":{{\"content\":\"peer-\"}}}}]}}\n\ndata: {{\"choices\":[{{\"delta\":{{\"content\":\"stream\"}}}}]}}\n\ndata: [DONE]\n\n"
            );
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "text/event-stream")
                .body(Body::from(sse))
                .unwrap()
        }),
    ))
    .await;

    let mut cfg = UnifyMemConfig::default();
    cfg.peers = vec![PeerNodeConfig {
        id: "peer-mac".to_string(),
        name: "peer-mac".to_string(),
        base_url: peer_url,
        api_key_ref: None,
        role: NodeRole::Worker,
        transport: PeerTransport::Thunderbolt5,
        enabled: true,
    }];

    let state = make_test_state_async(cfg, vec![], Orchestrator::new(), "peer-sse-proxy").await;
    let app = build_router(Arc::clone(&state));

    // 1. Explicit header: X-UnifyMem-Node: peer-mac
    let resp1 = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/chat/completions")
                .header("content-type", "application/json")
                .header("x-unifymem-node", "peer-mac")
                .body(Body::from(
                    r#"{"model":"ollama/qwen3:32b","stream":true,"messages":[{"role":"user","content":"hi"}]}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp1.status(), StatusCode::OK);
    assert_eq!(
        resp1
            .headers()
            .get("x-unifymem-routed-node")
            .and_then(|v| v.to_str().ok()),
        Some("peer-mac")
    );
    let body1 = axum::body::to_bytes(resp1.into_body(), 1024 * 64)
        .await
        .unwrap();
    let text1 = String::from_utf8(body1.to_vec()).unwrap();
    assert!(text1.contains("\"peer-\""));
    assert!(text1.contains("\"stream\""));
    assert!(text1.contains("[DONE]"));

    // 2. Explicit model prefix: peer:peer-mac/ollama/qwen3:32b
    let resp2 = app
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/chat/completions")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"model":"peer:peer-mac/ollama/qwen3:32b","stream":true,"messages":[{"role":"user","content":"hi"}]}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp2.status(), StatusCode::OK);
    let body2 = axum::body::to_bytes(resp2.into_body(), 1024 * 64)
        .await
        .unwrap();
    let text2 = String::from_utf8(body2.to_vec()).unwrap();
    assert!(text2.contains("\"model\":\"ollama/qwen3:32b\""));
    assert!(text2.contains("[DONE]"));

    tokio::time::sleep(Duration::from_millis(25)).await;
    let logs = state.metrics.recent(Some(5));
    assert_eq!(logs.len(), 2);
    assert_eq!(logs[0].node.as_deref(), Some("peer-mac"));
    assert_eq!(logs[0].resolved_model, "peer:peer-mac/ollama/qwen3:32b");

    peer_srv.abort();
}

#[tokio::test]
async fn background_idle_sweeper_unloads_stale_idle_and_skips_pinned() {
    let now = now_epoch_ms();
    let stale_ts = now.saturating_sub(180_000); // 3 min ago

    let mut stale_idle = make_model(
        EngineKind::Ollama,
        "stale-idle",
        "http://127.0.0.1:19991",
        19991,
        ModelState::Loaded,
        6 * GIB,
        PinPolicy::Idle,
        &[Capability::Chat],
    );
    stale_idle.last_used_epoch_ms = stale_ts;

    let mut pinned_old = make_model(
        EngineKind::Ollama,
        "pinned-core",
        "http://127.0.0.1:19991",
        19991,
        ModelState::Loaded,
        12 * GIB,
        PinPolicy::Pinned,
        &[Capability::Chat],
    );
    pinned_old.last_used_epoch_ms = stale_ts;

    let mut fresh_normal = make_model(
        EngineKind::Ollama,
        "fresh-chat",
        "http://127.0.0.1:19991",
        19991,
        ModelState::Loaded,
        8 * GIB,
        PinPolicy::Normal,
        &[Capability::Chat],
    );
    fresh_normal.last_used_epoch_ms = now;

    let mock = MockEngineAdapter::new(
        EngineKind::Ollama,
        "Ollama",
        "http://127.0.0.1:19991",
        19991,
        vec![stale_idle, pinned_old, fresh_normal],
    );
    let unload_calls = Arc::clone(&mock.unload_calls);

    let mut cfg = UnifyMemConfig::default();
    cfg.auto_evict_mode = AutoEvictMode::IdleOnly;
    cfg.idle_sweeper_enabled = true;
    cfg.idle_evict_seconds = 60;

    let state =
        make_test_state_async(cfg, vec![Arc::new(mock)], Orchestrator::new(), "sweeper").await;
    let report = crate::sweeper::run_sweep_once(&state).await;

    assert_eq!(
        report.unloaded_models,
        vec!["ollama/stale-idle".to_string()]
    );
    let calls = unload_calls.lock().unwrap().clone();
    assert_eq!(calls, vec!["stale-idle".to_string()]);
    assert!(!calls.contains(&"pinned-core".to_string()));
    assert!(!calls.contains(&"fresh-chat".to_string()));
}

#[tokio::test]
async fn instant_purge_unloads_evictable_and_skips_pinned_including_peers() {
    // Peer gateway with 1 pinned + 1 evictable model.
    let peer_mock = MockEngineAdapter::new(
        EngineKind::Ollama,
        "Ollama",
        "http://127.0.0.1:19992",
        19992,
        vec![
            make_model(
                EngineKind::Ollama,
                "peer-pinned",
                "http://127.0.0.1:19992",
                19992,
                ModelState::Loaded,
                10 * GIB,
                PinPolicy::Pinned,
                &[Capability::Chat],
            ),
            make_model(
                EngineKind::Ollama,
                "peer-temp",
                "http://127.0.0.1:19992",
                19992,
                ModelState::Loaded,
                8 * GIB,
                PinPolicy::Idle,
                &[Capability::Chat],
            ),
        ],
    );
    let peer_unloads = Arc::clone(&peer_mock.unload_calls);
    let mut peer_cfg = UnifyMemConfig::default();
    peer_cfg.peers.clear();
    let peer_state = make_test_state_async(
        peer_cfg,
        vec![Arc::new(peer_mock)],
        Orchestrator::new(),
        "purge-peer",
    )
    .await;
    let (peer_url, _, peer_srv) = spawn_mock_server(build_router(peer_state)).await;

    // Local gateway with 1 pinned + 1 evictable model.
    let local_mock = MockEngineAdapter::new(
        EngineKind::Ollama,
        "Ollama",
        "http://127.0.0.1:19993",
        19993,
        vec![
            make_model(
                EngineKind::Ollama,
                "local-pinned",
                "http://127.0.0.1:19993",
                19993,
                ModelState::Loaded,
                20 * GIB,
                PinPolicy::Pinned,
                &[Capability::Chat],
            ),
            make_model(
                EngineKind::Ollama,
                "local-chat",
                "http://127.0.0.1:19993",
                19993,
                ModelState::Loaded,
                12 * GIB,
                PinPolicy::Normal,
                &[Capability::Chat],
            ),
        ],
    );
    let local_unloads = Arc::clone(&local_mock.unload_calls);

    let mut cfg = UnifyMemConfig::default();
    cfg.peers = vec![PeerNodeConfig {
        id: "peer-mac".to_string(),
        name: "peer-mac".to_string(),
        base_url: peer_url,
        api_key_ref: None,
        role: NodeRole::Worker,
        transport: PeerTransport::Thunderbolt5,
        enabled: true,
    }];
    let state = make_test_state_async(
        cfg,
        vec![Arc::new(local_mock)],
        Orchestrator::new(),
        "purge-local",
    )
    .await;
    let app = build_router(state);

    let resp = app
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/unify/purge")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"include_peers":true}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    let purge: crate::PurgeResponse = serde_json::from_slice(&bytes).unwrap();

    assert_eq!(purge.unloaded_local, vec!["ollama/local-chat".to_string()]);
    assert_eq!(
        purge.skipped_pinned,
        vec!["ollama/local-pinned".to_string()]
    );
    assert_eq!(purge.estimated_freed_bytes, 20 * GIB);
    assert_eq!(purge.peer_results.len(), 1);
    assert!(purge.peer_results[0].ok);
    assert_eq!(
        purge.peer_results[0].unloaded,
        vec!["ollama/peer-temp".to_string()]
    );
    assert_eq!(
        local_unloads.lock().unwrap().as_slice(),
        &["local-chat".to_string()]
    );
    assert_eq!(
        peer_unloads.lock().unwrap().as_slice(),
        &["peer-temp".to_string()]
    );

    peer_srv.abort();
}

#[tokio::test]
async fn assets_endpoint_rejects_traversal_and_workers_lifecycle() {
    let mut cfg = UnifyMemConfig::default();
    cfg.managed_workers = vec![ManagedWorkerConfig {
        id: "dummy-sleep".to_string(),
        name: "Dummy Sleep Worker".to_string(),
        engine: EngineKind::CustomWorker,
        command: "sh".to_string(),
        args: vec!["-c".to_string(), "sleep 30".to_string()],
        port: 19995,
        model_path: None,
        auto_start: false,
        idle_timeout_secs: 600,
        enabled: true,
    }];

    let state = make_test_state_async(cfg, vec![], Orchestrator::new(), "assets-workers").await;
    let app = build_router(state);

    // 1. DELETE /v1/unify/assets must refuse /etc/passwd outside allowed model roots (403 Forbidden).
    let resp_passwd = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("DELETE")
                .uri("/v1/unify/assets")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"path":"/etc/passwd"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_passwd.status(), StatusCode::FORBIDDEN);

    // 2. Traversal attempt must also be rejected (403 Forbidden).
    let resp_trav = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("DELETE")
                .uri("/v1/unify/assets")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"path":"/tmp/../etc/passwd"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_trav.status(), StatusCode::FORBIDDEN);

    // 3. Managed worker start / list / stop lifecycle.
    let start_resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/unify/workers/dummy-sleep/start")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(start_resp.status(), StatusCode::OK);

    let list_resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .uri("/v1/unify/workers")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(list_resp.status(), StatusCode::OK);
    let list_bytes = axum::body::to_bytes(list_resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    let list_val: serde_json::Value = serde_json::from_slice(&list_bytes).unwrap();
    assert_eq!(list_val["workers"][0]["running"], true);

    let stop_resp = app
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/unify/workers/dummy-sleep/stop")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(stop_resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn mcp_http_endpoint_initialize_tools_list_and_remember_search_brief() {
    let state = make_test_state_async(
        UnifyMemConfig::default(),
        vec![],
        Orchestrator::new(),
        "mcp-http",
    )
    .await;
    let app = build_router(Arc::clone(&state));

    // 1. initialize
    let init_resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/mcp")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(init_resp.status(), StatusCode::OK);
    let init_val: serde_json::Value = serde_json::from_slice(
        &axum::body::to_bytes(init_resp.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(init_val["result"]["protocolVersion"], "2024-11-05");

    // 2. notification returns 204 No Content
    let notif_resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/mcp")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(notif_resp.status(), StatusCode::NO_CONTENT);

    // 3. tools/list returns all 6 tools
    let list_resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/mcp")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(list_resp.status(), StatusCode::OK);
    let list_val: serde_json::Value = serde_json::from_slice(
        &axum::body::to_bytes(list_resp.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    let names: Vec<&str> = list_val["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert_eq!(names.len(), 6);
    for expected in [
        "memory_search",
        "memory_global_brief",
        "memory_timeline",
        "memory_daily_digest",
        "memory_open_loops",
        "memory_remember",
    ] {
        assert!(names.contains(&expected), "missing tool {expected}");
    }

    // 4. tools/call memory_remember -> memory_search -> memory_global_brief
    let rem_resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/mcp")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "jsonrpc": "2.0",
                        "id": 3,
                        "method": "tools/call",
                        "params": {
                            "name": "memory_remember",
                            "arguments": {
                                "content": concat!("UnifyMem v0.5 runs peer-mac embeddings with secret ", "sk", "-proj-999988887777666655554444"),
                                "category": "architecture",
                                "pinned": true
                            }
                        }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rem_resp.status(), StatusCode::OK);
    let rem_text = String::from_utf8(
        axum::body::to_bytes(rem_resp.into_body(), 1024 * 64)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(!rem_text.contains(concat!("sk", "-proj-99998888")));
    assert!(rem_text.contains("[REDACTED:openai_key]"));

    let search_resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/mcp")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"memory_search","arguments":{"query":"peer-mac embeddings"}}}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(search_resp.status(), StatusCode::OK);
    let search_text = String::from_utf8(
        axum::body::to_bytes(search_resp.into_body(), 1024 * 64)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(search_text.contains("peer-mac embeddings"));

    let brief_resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/mcp")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"memory_global_brief","arguments":{}}}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(brief_resp.status(), StatusCode::OK);
    let brief_text = String::from_utf8(
        axum::body::to_bytes(brief_resp.into_body(), 1024 * 64)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(brief_text.contains("UnifyMem v0.5 runs peer-mac embeddings"));

    // 5. Disabling mcp_enabled blocks /mcp with 503 Service Unavailable
    state.config.write().await.memory.mcp_enabled = false;
    let disabled_resp = app
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/mcp")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"jsonrpc":"2.0","id":6,"method":"tools/list"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(disabled_resp.status(), StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn memory_context_injection_off_vs_brief_vs_auto() {
    let (base_url, port, server) = spawn_mock_server(Router::new().route(
        "/v1/chat/completions",
        post(|Json(body): Json<serde_json::Value>| async move {
            Json(json!({
                "id": "echo-1",
                "echo_messages": body["messages"],
                "choices": [{ "message": { "role": "assistant", "content": "ok" } }]
            }))
        }),
    ))
    .await;

    let adapter = Arc::new(MockEngineAdapter::new(
        EngineKind::Ollama,
        "Ollama",
        &base_url,
        port,
        vec![make_model(
            EngineKind::Ollama,
            "qwen3:8b",
            &base_url,
            port,
            ModelState::Loaded,
            5 * GIB,
            PinPolicy::Normal,
            &[Capability::Chat, Capability::Completion],
        )],
    ));

    let state = make_test_state_async(
        UnifyMemConfig::default(),
        vec![adapter],
        Orchestrator::new(),
        "mem-inject",
    )
    .await;

    // Seed memory with a pinned fact and a searchable event
    state
        .memory
        .add_fact(unifymem_memory::NewFactInput {
            category: "environment".to_string(),
            content: "Primary workstation is primary Mac Studio with peer-mac TB5 peer."
                .to_string(),
            source_event_id: None,
            tags: vec!["hardware".to_string()],
            pinned: true,
            confidence: Some(1.0),
        })
        .unwrap();
    state
        .memory
        .ingest_event(unifymem_memory::IngestEventInput {
            source: "manual".to_string(),
            app_name: "notes".to_string(),
            window_title: "cluster".to_string(),
            project_hint: Some("UnifyMem".to_string()),
            content: "Thunderbolt 5 direct IP for peer-mac is 10.0.0.2 port 11435.".to_string(),
            created_at_ms: None,
            dedup_threshold: None,
        })
        .unwrap();

    let app = build_router(state);
    let body_json = r#"{"model":"ollama/qwen3:8b","messages":[{"role":"user","content":"What is the Thunderbolt 5 IP for peer-mac?"}]}"#;

    // 1. Default (`Off`): messages untouched, no X-UnifyMem-Memory-Hits header.
    let resp_off = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/chat/completions")
                .header("content-type", "application/json")
                .body(Body::from(body_json))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_off.status(), StatusCode::OK);
    assert!(resp_off.headers().get("x-unifymem-memory-hits").is_none());
    let val_off: serde_json::Value = serde_json::from_slice(
        &axum::body::to_bytes(resp_off.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(val_off["echo_messages"].as_array().unwrap().len(), 1);

    // 2. `X-UnifyMem-Memory: brief`: injects Global Brief system prompt + sets header.
    let resp_brief = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/chat/completions")
                .header("content-type", "application/json")
                .header("x-unifymem-memory", "brief")
                .body(Body::from(body_json))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_brief.status(), StatusCode::OK);
    let brief_hits: usize = resp_brief
        .headers()
        .get("x-unifymem-memory-hits")
        .unwrap()
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!(brief_hits >= 1);
    let val_brief: serde_json::Value = serde_json::from_slice(
        &axum::body::to_bytes(resp_brief.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    let msgs_brief = val_brief["echo_messages"].as_array().unwrap();
    assert_eq!(msgs_brief.len(), 2);
    assert_eq!(msgs_brief[0]["role"], "system");
    let sys_brief = msgs_brief[0]["content"].as_str().unwrap();
    assert!(sys_brief.contains("[UnifyMem Global Memory Context]"));
    assert!(sys_brief.contains("primary Mac Studio"));

    // 3. `X-UnifyMem-Memory: auto`: injects Global Brief + Top-K hybrid search hits.
    let resp_auto = app
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/chat/completions")
                .header("content-type", "application/json")
                .header("x-unifymem-memory", "auto")
                .body(Body::from(body_json))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_auto.status(), StatusCode::OK);
    let auto_hits: usize = resp_auto
        .headers()
        .get("x-unifymem-memory-hits")
        .unwrap()
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!(auto_hits >= 2);
    let val_auto: serde_json::Value = serde_json::from_slice(
        &axum::body::to_bytes(resp_auto.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    let sys_auto = val_auto["echo_messages"][0]["content"].as_str().unwrap();
    assert!(sys_auto.contains("Relevant Retrieved Memories"));
    assert!(sys_auto.contains("10.0.0.2"));

    server.abort();
}

#[tokio::test]
async fn passive_chat_capture_redacts_secrets_before_storage() {
    let (base_url, port, server) = spawn_mock_server(Router::new().route(
        "/v1/chat/completions",
        post(|| async {
            Json(json!({
                "id": "cap-1",
                "choices": [{ "message": { "role": "assistant", "content": "noted" } }]
            }))
        }),
    ))
    .await;

    let adapter = Arc::new(MockEngineAdapter::new(
        EngineKind::Ollama,
        "Ollama",
        &base_url,
        port,
        vec![make_model(
            EngineKind::Ollama,
            "qwen3:8b",
            &base_url,
            port,
            ModelState::Loaded,
            5 * GIB,
            PinPolicy::Normal,
            &[Capability::Chat],
        )],
    ));

    let mut cfg = UnifyMemConfig::default();
    cfg.memory.capture_gateway_chats = true;

    let state = make_test_state_async(cfg, vec![adapter], Orchestrator::new(), "mem-capture").await;
    let app = build_router(Arc::clone(&state));

    let resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/chat/completions")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "model": "ollama/qwen3:8b",
                        "messages": [{
                            "role": "user",
                            "content": "I prefer Rust for local daemons and my token is sk-proj-1234567890abcdefghij1234.\nTODO: verify v0.5 DMG build"
                        }]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // Give background passive capture task a moment to complete.
    tokio::time::sleep(Duration::from_millis(80)).await;

    let timeline = state
        .memory
        .list_timeline(None, Some("chat"), None, 10)
        .unwrap();
    assert_eq!(timeline.len(), 1);
    assert!(!timeline[0].content.contains("sk-proj-1234567890"));
    assert!(timeline[0].content.contains("[REDACTED:openai_key]"));

    let loops = state.memory.list_open_loops(Some("open"), 10).unwrap();
    assert!(loops
        .iter()
        .any(|l| l.title.contains("verify v0.5 DMG build")));

    let facts = state.memory.list_facts(None, false, 10).unwrap();
    assert!(!facts.is_empty());
    assert!(facts
        .iter()
        .all(|f| !f.content.contains("sk-proj-1234567890")));

    server.abort();
}

#[tokio::test]
async fn memory_purge_scopes_ask_digest_and_config_persistence() {
    let dir = std::env::temp_dir().join(format!(
        "unifymem-gw-memcfg-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    let cfg_path = dir.join("config.toml");
    let mut cfg = UnifyMemConfig::default();
    cfg.peers.clear();
    cfg.memory.db_path = Some(":memory:".to_string());

    let state = Arc::new(GatewayState::new_with_options(
        cfg,
        Some(cfg_path.clone()),
        SecretStore::in_memory(),
        Arc::new(Orchestrator::new()),
        Arc::new(JobManager::new(dir.join("artifacts"))),
    ));
    *state.registry.write().await = AdapterRegistry::new(vec![]);
    let app = build_router(Arc::clone(&state));

    let now_ms = unifymem_memory::now_epoch_ms();
    // Ingest 1 recent screen event, 1 older (3h ago) screen event, and 1 manual note.
    for payload in [
        json!({"source": "screen", "app_name": "Cursor", "content": "Recent OCR frame about Rust gateway", "created_at_ms": now_ms}),
        json!({"source": "screen", "app_name": "Safari", "content": "Older OCR frame from 3 hours ago", "created_at_ms": now_ms - 3 * 3_600_000}),
        json!({"source": "manual", "app_name": "notes", "content": "Manual decision about Global Memory architecture", "created_at_ms": now_ms - 3 * 3_600_000}),
    ] {
        let r = app
            .clone()
            .oneshot(
                HttpRequest::builder()
                    .method("POST")
                    .uri("/v1/unify/memory/ingest")
                    .header("content-type", "application/json")
                    .body(Body::from(payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::OK);
    }

    // Add a durable fact
    let fact_resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/unify/memory/facts")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"category":"decision","content":"Keep memory.db local-only in SQLite","pinned":true}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(fact_resp.status(), StatusCode::CREATED);

    // POST /v1/unify/memory/ask (extractive offline fallback)
    let ask_resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/unify/memory/ask")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"question":"Global Memory architecture"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ask_resp.status(), StatusCode::OK);
    let ask_val: crate::AskMemoryResponse = serde_json::from_slice(
        &axum::body::to_bytes(ask_resp.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(ask_val.model_used, "extractive");
    assert!(!ask_val.citations.is_empty());

    // POST /v1/unify/memory/digests/generate (extractive fallback)
    let dig_resp = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri("/v1/unify/memory/digests/generate")
                .header("content-type", "application/json")
                .body(Body::from(r#"{}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dig_resp.status(), StatusCode::OK);

    // DELETE /v1/unify/memory/purge scopes: last_hour -> raw_events -> all
    let p1 = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("DELETE")
                .uri("/v1/unify/memory/purge")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"scope":"last_hour"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(p1.status(), StatusCode::OK);
    assert_eq!(state.memory.status().unwrap().event_count, 2);

    let p2 = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("DELETE")
                .uri("/v1/unify/memory/purge")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"scope":"raw_events"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(p2.status(), StatusCode::OK);
    assert_eq!(state.memory.status().unwrap().event_count, 1);
    assert_eq!(state.memory.status().unwrap().fact_count, 1);

    let p3 = app
        .clone()
        .oneshot(
            HttpRequest::builder()
                .method("DELETE")
                .uri("/v1/unify/memory/purge")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"scope":"all"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(p3.status(), StatusCode::OK);
    let final_st = state.memory.status().unwrap();
    assert_eq!(final_st.event_count, 0);
    assert_eq!(final_st.fact_count, 0);

    // PUT /v1/unify/memory/config persists to TOML
    let mut updated_mem_cfg = unifymem_core::MemoryConfig::default();
    updated_mem_cfg.screen_capture_enabled = true;
    updated_mem_cfg.default_inject_mode = unifymem_core::MemoryInjectMode::Brief;
    updated_mem_cfg.raw_retention_days = 14;
    let put_cfg = app
        .oneshot(
            HttpRequest::builder()
                .method("PUT")
                .uri("/v1/unify/memory/config")
                .header("content-type", "application/json")
                .body(Body::from(serde_json::to_string(&updated_mem_cfg).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(put_cfg.status(), StatusCode::OK);

    let reloaded = UnifyMemConfig::load_from_path(&cfg_path).expect("reload config");
    assert!(reloaded.memory.screen_capture_enabled);
    assert_eq!(
        reloaded.memory.default_inject_mode,
        unifymem_core::MemoryInjectMode::Brief
    );
    assert_eq!(reloaded.memory.raw_retention_days, 14);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn image_alias_prefers_minimax_h3_and_falls_back_to_builtin_template() {
    let (base_url, port, server) = spawn_mock_server(Router::new()).await;

    // Include an audio model (no ImageGen cap), a smaller flux image model, and MiniMax-H3-Image.
    let ace_step = make_model(
        EngineKind::ComfyUi,
        "ace_step_v1_3.5b.safetensors",
        &base_url,
        port,
        ModelState::Available,
        8 * GIB,
        PinPolicy::Normal,
        &[],
    );
    let flux = make_model(
        EngineKind::ComfyUi,
        "flux-2-klein-4b.safetensors",
        &base_url,
        port,
        ModelState::Available,
        10 * GIB,
        PinPolicy::Normal,
        &[Capability::ImageGen],
    );
    let minimax = make_model(
        EngineKind::ComfyUi,
        "MiniMax-H3-Image-Pruned-Q5_K_M.gguf",
        &base_url,
        port,
        ModelState::Available,
        16 * GIB,
        PinPolicy::Normal,
        &[Capability::ImageGen],
    );

    let adapter = Arc::new(MockEngineAdapter::new(
        EngineKind::ComfyUi,
        "ComfyUI",
        &base_url,
        port,
        vec![ace_step, flux, minimax],
    ));

    let state = make_test_state_async(
        UnifyMemConfig::default(),
        vec![adapter],
        Orchestrator::new(),
        "image-alias-pref",
    )
    .await;

    let target = state
        .orchestrator
        .resolve(&state, "image", Capability::ImageGen)
        .await
        .expect("image alias should resolve");
    assert_eq!(target.upstream_model, "MiniMax-H3-Image-Pruned-Q5_K_M.gguf");

    // Explicitly passing an unknown filename (e.g. flux-2-klein-4b.safetensors) should fall back
    // to the built-in image_minimax_h3 template rather than failing with unknown template error.
    assert_eq!(
        crate::jobs::select_template_name_for_test(
            crate::jobs::JobKind::Image,
            "flux-2-klein-4b.safetensors"
        ),
        unifymem_adapters::comfyui::TEMPLATE_IMAGE_MINIMAX_H3
    );

    server.abort();
}
