use crate::GatewayState;
use axum::{
    extract::{Path, Query, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use unifymem_adapters::screen_capture::{check_screen_permission, find_ocr_helper};
use unifymem_core::{Capability, MemoryConfig, MemoryInjectMode};
use unifymem_memory::{
    build_global_brief, generate_daily_digest, handle_mcp_jsonrpc, hybrid_search,
    scan_watched_dirs, today_date_string, HybridSearchQuery, IngestEventInput, MemoryStatus,
    NewFactInput, NewOpenLoopInput, PurgeScope, SearchHit, UpdateFactInput, UpdateOpenLoopInput,
};

/// Enriched status payload returned by `GET /v1/unify/memory/status`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryStatusResponse {
    #[serde(flatten)]
    pub stats: MemoryStatus,
    pub enabled: bool,
    pub screen_capture_enabled: bool,
    pub screen_capture_paused: bool,
    pub ocr_helper_found: bool,
    pub screen_permission_granted: bool,
    pub mcp_enabled: bool,
    pub capture_gateway_chats: bool,
    pub default_inject_mode: MemoryInjectMode,
    pub prefer_peer_for_background: bool,
    pub background_node: String,
    pub config: MemoryConfig,
}

#[derive(Debug, Deserialize)]
pub struct SearchQueryParams {
    pub q: String,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub since_ms: Option<i64>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct TimelineQueryParams {
    #[serde(default)]
    pub date: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub app: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct BriefQueryParams {
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub max_chars: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct ListLimitQuery {
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct FactsQueryParams {
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub pinned_only: Option<bool>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct LoopsQueryParams {
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Default, Deserialize)]
pub struct DigestGenerateRequest {
    #[serde(default)]
    pub date: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct AskMemoryRequest {
    pub question: String,
    #[serde(default)]
    pub sources: Vec<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AskMemoryResponse {
    pub answer: String,
    pub citations: Vec<SearchHit>,
    pub model_used: String,
    pub background_node: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct ScreenToggleRequest {
    #[serde(default)]
    pub paused: Option<bool>,
    #[serde(default)]
    pub enabled: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct MemoryPurgeRequest {
    pub scope: PurgeScope,
}

/// `GET /v1/unify/memory/status`
pub async fn handle_memory_status(State(state): State<Arc<GatewayState>>) -> impl IntoResponse {
    let mem_cfg = {
        let cfg = state.config.read().await;
        cfg.memory.clone()
    };

    let store = Arc::clone(&state.memory);
    let stats = match tokio::task::spawn_blocking(move || store.status()).await {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": { "message": e.to_string() } })),
            );
        }
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": { "message": e.to_string() } })),
            );
        }
    };

    let (ocr_helper_found, screen_permission_granted) = tokio::task::spawn_blocking(|| {
        let found = find_ocr_helper().is_some();
        if !found {
            return (false, false);
        }
        let check = check_screen_permission();
        (true, check.permission_granted)
    })
    .await
    .unwrap_or((false, false));

    let background_node = state.active_background_node_label().await;

    let resp = MemoryStatusResponse {
        stats,
        enabled: mem_cfg.enabled,
        screen_capture_enabled: mem_cfg.screen_capture_enabled,
        screen_capture_paused: state.is_screen_capture_paused(),
        ocr_helper_found,
        screen_permission_granted,
        mcp_enabled: mem_cfg.mcp_enabled,
        capture_gateway_chats: mem_cfg.capture_gateway_chats,
        default_inject_mode: mem_cfg.default_inject_mode,
        prefer_peer_for_background: mem_cfg.prefer_peer_for_background,
        background_node,
        config: mem_cfg,
    };

    (
        StatusCode::OK,
        Json(serde_json::to_value(resp).unwrap_or_default()),
    )
}

/// `GET /v1/unify/memory/search?q=...&source=...&limit=...`
pub async fn handle_memory_search(
    State(state): State<Arc<GatewayState>>,
    Query(params): Query<SearchQueryParams>,
) -> impl IntoResponse {
    let sources: Vec<String> = params
        .source
        .map(|s| {
            s.split(',')
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(ToString::to_string)
                .collect()
        })
        .unwrap_or_default();

    let query = HybridSearchQuery {
        query: params.q.clone(),
        sources,
        since_ms: params.since_ms,
        limit: params.limit.unwrap_or(10).clamp(1, 100),
    };

    let query_emb = state
        .embed_text_best_effort(&params.q)
        .await
        .map(|(_, vec)| vec);
    let store = Arc::clone(&state.memory);
    let res =
        tokio::task::spawn_blocking(move || hybrid_search(&store, &query, query_emb.as_deref()))
            .await;

    match res {
        Ok(Ok(hits)) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "count": hits.len(),
                "hits": hits,
            })),
        ),
        Ok(Err(e)) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
    }
}

/// `GET /v1/unify/memory/timeline?date=...&source=...&app=...&limit=...`
pub async fn handle_memory_timeline(
    State(state): State<Arc<GatewayState>>,
    Query(params): Query<TimelineQueryParams>,
) -> impl IntoResponse {
    let store = Arc::clone(&state.memory);
    let limit = params.limit.unwrap_or(50).clamp(1, 500);
    let res = tokio::task::spawn_blocking(move || {
        store.list_timeline(
            params.date.as_deref(),
            params.source.as_deref(),
            params.app.as_deref(),
            limit,
        )
    })
    .await;

    match res {
        Ok(Ok(events)) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "count": events.len(),
                "events": events,
            })),
        ),
        Ok(Err(e)) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
    }
}

/// `DELETE /v1/unify/memory/events/{id}`
pub async fn handle_delete_event(
    State(state): State<Arc<GatewayState>>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let store = Arc::clone(&state.memory);
    let event_id = id.clone();
    match tokio::task::spawn_blocking(move || store.delete_event(&event_id)).await {
        Ok(Ok(true)) => (
            StatusCode::OK,
            Json(serde_json::json!({ "deleted": true, "id": id })),
        ),
        Ok(Ok(false)) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": { "message": format!("event `{id}` not found") } })),
        ),
        Ok(Err(e)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
    }
}

/// `GET /v1/unify/memory/brief?project=...`
pub async fn handle_memory_brief(
    State(state): State<Arc<GatewayState>>,
    Query(params): Query<BriefQueryParams>,
) -> impl IntoResponse {
    let store = Arc::clone(&state.memory);
    let max_chars = params.max_chars.unwrap_or(2500).clamp(256, 16_000);
    let res = tokio::task::spawn_blocking(move || {
        build_global_brief(&store, params.project.as_deref(), max_chars)
    })
    .await;

    match res {
        Ok(Ok(brief)) => (
            StatusCode::OK,
            Json(serde_json::to_value(brief).unwrap_or_default()),
        ),
        Ok(Err(e)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
    }
}

/// `GET /v1/unify/memory/digests`
pub async fn handle_list_digests(
    State(state): State<Arc<GatewayState>>,
    Query(params): Query<ListLimitQuery>,
) -> impl IntoResponse {
    let store = Arc::clone(&state.memory);
    let limit = params.limit.unwrap_or(14).clamp(1, 90);
    match tokio::task::spawn_blocking(move || store.list_daily_digests(limit)).await {
        Ok(Ok(digests)) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "count": digests.len(),
                "digests": digests,
            })),
        ),
        Ok(Err(e)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
    }
}

/// `POST /v1/unify/memory/digests/generate`
pub async fn handle_generate_digest(
    State(state): State<Arc<GatewayState>>,
    body: Option<Json<DigestGenerateRequest>>,
) -> impl IntoResponse {
    let date = body
        .and_then(|Json(r)| r.date)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(today_date_string);

    let distill_alias = {
        let cfg = state.config.read().await;
        cfg.memory.distill_model.clone()
    };

    let llm_ep = state
        .resolve_background_llm_endpoint(&distill_alias, Capability::Chat)
        .await;
    let llm_ref = llm_ep
        .as_ref()
        .map(|(url, model, auth)| (url.as_str(), model.as_str(), auth.as_deref()));

    match generate_daily_digest(&state.memory, &date, llm_ref).await {
        Ok(digest) => (
            StatusCode::OK,
            Json(serde_json::to_value(digest).unwrap_or_default()),
        ),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
    }
}

/// `GET /v1/unify/memory/facts`
pub async fn handle_list_facts(
    State(state): State<Arc<GatewayState>>,
    Query(params): Query<FactsQueryParams>,
) -> impl IntoResponse {
    let store = Arc::clone(&state.memory);
    let pinned_only = params.pinned_only.unwrap_or(false);
    let limit = params.limit.unwrap_or(100).clamp(1, 500);
    match tokio::task::spawn_blocking(move || {
        store.list_facts(params.category.as_deref(), pinned_only, limit)
    })
    .await
    {
        Ok(Ok(facts)) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "count": facts.len(),
                "facts": facts,
            })),
        ),
        Ok(Err(e)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
    }
}

/// `POST /v1/unify/memory/facts`
pub async fn handle_add_fact(
    State(state): State<Arc<GatewayState>>,
    Json(input): Json<NewFactInput>,
) -> impl IntoResponse {
    let store = Arc::clone(&state.memory);
    match tokio::task::spawn_blocking(move || store.add_fact(input)).await {
        Ok(Ok(fact)) => (
            StatusCode::CREATED,
            Json(serde_json::to_value(fact).unwrap_or_default()),
        ),
        Ok(Err(e)) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
    }
}

/// `PATCH /v1/unify/memory/facts/{id}`
pub async fn handle_update_fact(
    State(state): State<Arc<GatewayState>>,
    Path(id): Path<String>,
    Json(patch): Json<UpdateFactInput>,
) -> impl IntoResponse {
    let store = Arc::clone(&state.memory);
    let fact_id = id.clone();
    match tokio::task::spawn_blocking(move || store.update_fact(&fact_id, patch)).await {
        Ok(Ok(Some(fact))) => (
            StatusCode::OK,
            Json(serde_json::to_value(fact).unwrap_or_default()),
        ),
        Ok(Ok(None)) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": { "message": format!("fact `{id}` not found") } })),
        ),
        Ok(Err(e)) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
    }
}

/// `DELETE /v1/unify/memory/facts/{id}`
pub async fn handle_delete_fact(
    State(state): State<Arc<GatewayState>>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let store = Arc::clone(&state.memory);
    let fact_id = id.clone();
    match tokio::task::spawn_blocking(move || store.delete_fact(&fact_id)).await {
        Ok(Ok(true)) => (
            StatusCode::OK,
            Json(serde_json::json!({ "deleted": true, "id": id })),
        ),
        Ok(Ok(false)) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": { "message": format!("fact `{id}` not found") } })),
        ),
        Ok(Err(e)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
    }
}

/// `GET /v1/unify/memory/loops`
pub async fn handle_list_loops(
    State(state): State<Arc<GatewayState>>,
    Query(params): Query<LoopsQueryParams>,
) -> impl IntoResponse {
    let store = Arc::clone(&state.memory);
    let limit = params.limit.unwrap_or(100).clamp(1, 500);
    match tokio::task::spawn_blocking(move || {
        store.list_open_loops(params.status.as_deref(), limit)
    })
    .await
    {
        Ok(Ok(loops)) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "count": loops.len(),
                "loops": loops,
            })),
        ),
        Ok(Err(e)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
    }
}

/// `POST /v1/unify/memory/loops`
pub async fn handle_add_loop(
    State(state): State<Arc<GatewayState>>,
    Json(input): Json<NewOpenLoopInput>,
) -> impl IntoResponse {
    let store = Arc::clone(&state.memory);
    match tokio::task::spawn_blocking(move || store.add_open_loop(input)).await {
        Ok(Ok(item)) => (
            StatusCode::CREATED,
            Json(serde_json::to_value(item).unwrap_or_default()),
        ),
        Ok(Err(e)) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
    }
}

/// `PATCH /v1/unify/memory/loops/{id}`
pub async fn handle_update_loop(
    State(state): State<Arc<GatewayState>>,
    Path(id): Path<String>,
    Json(patch): Json<UpdateOpenLoopInput>,
) -> impl IntoResponse {
    let store = Arc::clone(&state.memory);
    let loop_id = id.clone();
    match tokio::task::spawn_blocking(move || store.update_open_loop(&loop_id, patch)).await {
        Ok(Ok(Some(item))) => (
            StatusCode::OK,
            Json(serde_json::to_value(item).unwrap_or_default()),
        ),
        Ok(Ok(None)) => (
            StatusCode::NOT_FOUND,
            Json(
                serde_json::json!({ "error": { "message": format!("open loop `{id}` not found") } }),
            ),
        ),
        Ok(Err(e)) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
    }
}

/// `DELETE /v1/unify/memory/loops/{id}`
pub async fn handle_delete_loop(
    State(state): State<Arc<GatewayState>>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let store = Arc::clone(&state.memory);
    let loop_id = id.clone();
    match tokio::task::spawn_blocking(move || store.delete_open_loop(&loop_id)).await {
        Ok(Ok(true)) => (
            StatusCode::OK,
            Json(serde_json::json!({ "deleted": true, "id": id })),
        ),
        Ok(Ok(false)) => (
            StatusCode::NOT_FOUND,
            Json(
                serde_json::json!({ "error": { "message": format!("open loop `{id}` not found") } }),
            ),
        ),
        Ok(Err(e)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
    }
}

/// `POST /v1/unify/memory/ingest`
pub async fn handle_memory_ingest(
    State(state): State<Arc<GatewayState>>,
    Json(input): Json<IngestEventInput>,
) -> impl IntoResponse {
    let store = Arc::clone(&state.memory);
    let outcome = match tokio::task::spawn_blocking(move || store.ingest_event(input)).await {
        Ok(Ok(o)) => o,
        Ok(Err(e)) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": { "message": e.to_string() } })),
            );
        }
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": { "message": e.to_string() } })),
            );
        }
    };

    if !outcome.deduplicated && !outcome.chunk_ids.is_empty() {
        let st = Arc::clone(&state);
        let chunk_ids = outcome.chunk_ids.clone();
        tokio::spawn(async move {
            st.embed_chunks_best_effort(chunk_ids).await;
        });
    }

    (
        StatusCode::OK,
        Json(serde_json::to_value(outcome).unwrap_or_default()),
    )
}

/// `POST /v1/unify/memory/ask`
/// Combines hybrid search + Global Brief and queries the background LLM (configured peer first -> local),
/// falling back cleanly to a citation-grounded extractive answer when no chat LLM is loaded.
pub async fn handle_memory_ask(
    State(state): State<Arc<GatewayState>>,
    Json(req): Json<AskMemoryRequest>,
) -> impl IntoResponse {
    let question = req.question.trim().to_string();
    if question.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": { "message": "question cannot be empty" } })),
        );
    }

    let query = HybridSearchQuery {
        query: question.clone(),
        sources: req.sources,
        since_ms: None,
        limit: req.limit.unwrap_or(6).clamp(1, 20),
    };

    let query_emb = state
        .embed_text_best_effort(&question)
        .await
        .map(|(_, vec)| vec);
    let store = Arc::clone(&state.memory);
    let (hits, brief_md) = match tokio::task::spawn_blocking(move || {
        let hits = hybrid_search(&store, &query, query_emb.as_deref())?;
        let brief = build_global_brief(&store, None, 1200)?;
        Ok::<_, unifymem_memory::MemoryError>((hits, brief.markdown))
    })
    .await
    {
        Ok(Ok(pair)) => pair,
        Ok(Err(e)) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": { "message": e.to_string() } })),
            );
        }
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": { "message": e.to_string() } })),
            );
        }
    };

    let distill_alias = {
        let cfg = state.config.read().await;
        cfg.memory.distill_model.clone()
    };
    let background_node = state.active_background_node_label().await;

    // Try calling background LLM (configured peer first -> local) for a synthesized grounded answer.
    if let Some((endpoint, model_name, auth_header)) = state
        .resolve_background_llm_endpoint(&distill_alias, Capability::Chat)
        .await
    {
        let mut context = String::new();
        if !brief_md.is_empty() {
            context.push_str("### Global Memory Brief\n");
            context.push_str(&brief_md);
            context.push_str("\n\n");
        }
        if !hits.is_empty() {
            context.push_str("### Retrieved Memory Evidence\n");
            for (i, h) in hits.iter().enumerate() {
                let snippet: String = h.content.chars().take(400).collect();
                context.push_str(&format!(
                    "[{}] ({} / {}) {}\n",
                    i + 1,
                    h.source,
                    h.app_name,
                    snippet
                ));
            }
        }

        let url = format!("{}/v1/chat/completions", endpoint.trim_end_matches('/'));
        let payload = serde_json::json!({
            "model": model_name,
            "stream": false,
            "messages": [
                {
                    "role": "system",
                    "content": "You are UnifyMem's local Global Memory assistant. Answer concisely using ONLY the provided memory context and cite evidence numbers like [1], [2]. If the memory does not contain the answer, say so clearly."
                },
                {
                    "role": "user",
                    "content": format!("{context}\nQuestion: {question}")
                }
            ]
        });

        let mut req_builder = state.http.post(&url).json(&payload);
        if let Some(auth) = auth_header {
            req_builder = req_builder.header(header::AUTHORIZATION, auth);
        }

        if let Ok(Ok(resp)) =
            tokio::time::timeout(std::time::Duration::from_secs(20), req_builder.send()).await
        {
            if resp.status().is_success() {
                if let Ok(val) = resp.json::<serde_json::Value>().await {
                    if let Some(content) = val
                        .pointer("/choices/0/message/content")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        let out = AskMemoryResponse {
                            answer: content.to_string(),
                            citations: hits,
                            model_used: model_name,
                            background_node,
                        };
                        return (
                            StatusCode::OK,
                            Json(serde_json::to_value(out).unwrap_or_default()),
                        );
                    }
                }
            }
        }
    }

    // Offline / no-LLM deterministic citation-grounded extractive answer.
    let answer = if hits.is_empty() {
        format!(
            "No matching memories found for \"{question}\". Add notes, scan watched folders, or enable capture to build your local memory."
        )
    } else {
        let mut lines = vec![format!(
            "Found {} relevant memor{} (extractive summary — no local chat LLM active):",
            hits.len(),
            if hits.len() == 1 { "y" } else { "ies" }
        )];
        for (i, h) in hits.iter().take(4).enumerate() {
            let excerpt: String = h.content.chars().take(200).collect();
            lines.push(format!(
                "[{}] ({} · {}) {}",
                i + 1,
                h.source,
                h.app_name,
                excerpt
            ));
        }
        lines.join("\n")
    };

    let out = AskMemoryResponse {
        answer,
        citations: hits,
        model_used: "extractive".to_string(),
        background_node,
    };
    (
        StatusCode::OK,
        Json(serde_json::to_value(out).unwrap_or_default()),
    )
}

/// `POST /v1/unify/memory/scan-dirs`
pub async fn handle_scan_dirs(State(state): State<Arc<GatewayState>>) -> impl IntoResponse {
    let dirs = {
        let cfg = state.config.read().await;
        cfg.memory.watched_dirs.clone()
    };
    let store = Arc::clone(&state.memory);
    match tokio::task::spawn_blocking(move || scan_watched_dirs(&store, &dirs)).await {
        Ok(report) => (
            StatusCode::OK,
            Json(serde_json::to_value(report).unwrap_or_default()),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
    }
}

/// `POST /v1/unify/memory/screen/toggle`
pub async fn handle_screen_toggle(
    State(state): State<Arc<GatewayState>>,
    Json(req): Json<ScreenToggleRequest>,
) -> impl IntoResponse {
    if let Some(paused) = req.paused {
        state.set_screen_capture_paused(paused);
    }
    let enabled = {
        let mut cfg = state.config.write().await;
        if let Some(en) = req.enabled {
            cfg.memory.screen_capture_enabled = en;
        }
        cfg.memory.screen_capture_enabled
    };
    if req.enabled.is_some() {
        if let Err(err) = state.persist_config().await {
            tracing::warn!("failed to persist config after screen toggle: {err}");
        }
    }

    (
        StatusCode::OK,
        Json(serde_json::json!({
            "screen_capture_enabled": enabled,
            "screen_capture_paused": state.is_screen_capture_paused(),
        })),
    )
}

/// `DELETE /v1/unify/memory/purge`
pub async fn handle_memory_purge(
    State(state): State<Arc<GatewayState>>,
    Json(req): Json<MemoryPurgeRequest>,
) -> impl IntoResponse {
    let store = Arc::clone(&state.memory);
    match tokio::task::spawn_blocking(move || store.purge(req.scope)).await {
        Ok(Ok(report)) => (
            StatusCode::OK,
            Json(serde_json::to_value(report).unwrap_or_default()),
        ),
        Ok(Err(e)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": { "message": e.to_string() } })),
        ),
    }
}

/// `PUT /v1/unify/memory/config`
pub async fn handle_put_memory_config(
    State(state): State<Arc<GatewayState>>,
    Json(new_cfg): Json<MemoryConfig>,
) -> impl IntoResponse {
    {
        let mut cfg = state.config.write().await;
        cfg.memory = new_cfg.clone();
    }
    if let Err(err) = state.persist_config().await {
        tracing::warn!("failed to persist memory config: {err}");
    }
    (
        StatusCode::OK,
        Json(serde_json::to_value(new_cfg).unwrap_or_default()),
    )
}

/// `POST /mcp` — Model Context Protocol (JSON-RPC 2.0) HTTP endpoint backed by `unifymem-memory`.
pub async fn handle_mcp_http(
    State(state): State<Arc<GatewayState>>,
    Json(req): Json<serde_json::Value>,
) -> Response {
    let mcp_enabled = {
        let cfg = state.config.read().await;
        cfg.memory.enabled && cfg.memory.mcp_enabled
    };
    if !mcp_enabled {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({
                "jsonrpc": "2.0",
                "error": {
                    "code": -32000,
                    "message": "UnifyMem MCP server is disabled in memory config"
                }
            })),
        )
            .into_response();
    }

    let store = Arc::clone(&state.memory);
    match tokio::task::spawn_blocking(move || handle_mcp_jsonrpc(&store, &req)).await {
        Ok(Some(resp)) => (StatusCode::OK, Json(resp)).into_response(),
        Ok(None) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({
                "jsonrpc": "2.0",
                "error": {
                    "code": -32603,
                    "message": e.to_string()
                }
            })),
        )
            .into_response(),
    }
}
