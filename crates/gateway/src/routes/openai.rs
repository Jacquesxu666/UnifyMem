use crate::routes::proxy_orchestrated_json;
use crate::{GatewayState, OpenAiModel, OpenAiModelList};
use axum::{
    extract::State,
    http::{HeaderMap, HeaderName, HeaderValue},
    response::Response,
    Json,
};
use std::sync::Arc;
use unifymem_core::{find_alias, Capability, MemoryInjectMode};
use unifymem_memory::{
    build_global_brief, extract_facts_heuristic, extract_open_loops_heuristic, hybrid_search,
    redact_secrets, HybridSearchQuery, IngestEventInput, NewFactInput, NewOpenLoopInput,
};
use unifymem_monitor::now_epoch_ms;

/// Request header controlling per-request Global Memory injection (`off` | `brief` | `auto`).
pub const MEMORY_INJECT_HEADER: &str = "x-unifymem-memory";
/// Response header reporting how many Global Memory items were injected into the prompt.
pub const MEMORY_HITS_HEADER: &str = "x-unifymem-memory-hits";

/// `GET /v1/models` — lists all discovered local models, configured aliases, and online peer models.
pub async fn handle_v1_models(State(state): State<Arc<GatewayState>>) -> Json<OpenAiModelList> {
    let models = {
        let reg = state.registry.read().await;
        reg.discover_all_models().await
    };
    let (aliases, has_enabled_peers) = {
        let cfg = state.config.read().await;
        (cfg.aliases.clone(), cfg.peers.iter().any(|p| p.enabled))
    };

    let created = now_epoch_ms() / 1000;
    let mut data: Vec<OpenAiModel> = models
        .into_iter()
        .map(|m| OpenAiModel {
            id: format!("{}/{}", m.engine.as_str(), m.name),
            object: "model".to_string(),
            created,
            owned_by: m.engine.as_str().to_string(),
            unifymem_engine: Some(m.engine),
            unifymem_state: Some(format!("{:?}", m.state).to_lowercase()),
            unifymem_capabilities: if m.capabilities.is_empty() {
                None
            } else {
                Some(m.capabilities.into_iter().collect())
            },
        })
        .collect();

    for alias in aliases {
        if !data.iter().any(|m| m.id == alias.alias) {
            data.push(OpenAiModel {
                id: alias.alias,
                object: "model".to_string(),
                created,
                owned_by: "unifymem-alias".to_string(),
                unifymem_engine: None,
                unifymem_state: Some("alias".to_string()),
                unifymem_capabilities: Some(vec![alias.capability]),
            });
        }
    }

    if has_enabled_peers {
        let snap = state.cluster.cached_or_poll(&state).await;
        for peer in snap.peers.into_iter().filter(|p| p.online) {
            for m in peer.models {
                let peer_model_id = format!("peer:{}/{}/{}", peer.id, m.engine.as_str(), m.name);
                if !data.iter().any(|existing| existing.id == peer_model_id) {
                    data.push(OpenAiModel {
                        id: peer_model_id,
                        object: "model".to_string(),
                        created,
                        owned_by: format!("peer:{}", peer.id),
                        unifymem_engine: Some(m.engine),
                        unifymem_state: Some(format!("{:?}", m.state).to_lowercase()),
                        unifymem_capabilities: if m.capabilities.is_empty() {
                            None
                        } else {
                            Some(m.capabilities.into_iter().collect())
                        },
                    });
                }
            }
        }
    }

    Json(OpenAiModelList {
        object: "list".to_string(),
        data,
    })
}

/// Inspects OpenAI `messages` array to detect Vision (`image_url`) or AudioInput (`input_audio`) parts.
pub fn detect_chat_capability(payload: &serde_json::Value) -> Capability {
    let mut has_vision = false;
    let mut has_audio = false;

    if let Some(messages) = payload.get("messages").and_then(|v| v.as_array()) {
        for msg in messages {
            if let Some(parts) = msg.get("content").and_then(|c| c.as_array()) {
                for part in parts {
                    let part_type = part.get("type").and_then(|t| t.as_str()).unwrap_or("");
                    if part_type == "image_url"
                        || part_type == "image"
                        || part.get("image_url").is_some()
                    {
                        has_vision = true;
                    }
                    if part_type == "input_audio"
                        || part_type == "audio"
                        || part.get("input_audio").is_some()
                    {
                        has_audio = true;
                    }
                }
            }
        }
    }

    if has_vision {
        Capability::Vision
    } else if has_audio {
        Capability::AudioInput
    } else {
        Capability::Chat
    }
}

/// `POST /v1/chat/completions` (Chat / Vision / AudioInput, SSE streaming + cold-start keepalive,
/// optional Global Memory injection via `X-UnifyMem-Memory`, and opt-in passive chat capture).
pub async fn handle_chat_completions(
    State(state): State<Arc<GatewayState>>,
    headers: HeaderMap,
    Json(mut payload): Json<serde_json::Value>,
) -> Response {
    let cap = detect_chat_capability(&payload);
    let requested_model = payload
        .get("model")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    // Capture the raw user message before any memory system prompt is injected.
    let raw_user_text = extract_latest_user_text(&payload);

    let (mem_enabled, capture_chats, effective_mode) = {
        let cfg = state.config.read().await;
        let header_mode = headers
            .get(MEMORY_INJECT_HEADER)
            .and_then(|v| v.to_str().ok())
            .and_then(parse_inject_mode);
        let alias_mode = find_alias(&cfg.aliases, &requested_model).and_then(|a| a.inject_memory);
        let mode = header_mode
            .or(alias_mode)
            .unwrap_or(cfg.memory.default_inject_mode);
        (cfg.memory.enabled, cfg.memory.capture_gateway_chats, mode)
    };

    // Optional Global Memory context injection (defaults to Off unless explicitly enabled).
    let mut injected_hits: Option<usize> = None;
    if mem_enabled && effective_mode != MemoryInjectMode::Off {
        let store = Arc::clone(&state.memory);
        let query_text = raw_user_text.clone().unwrap_or_default();
        let mode = effective_mode;
        let ctx_res =
            tokio::task::spawn_blocking(move || build_injection_context(&store, mode, &query_text))
                .await;

        if let Ok(Ok((context_block, hit_count))) = ctx_res {
            if !context_block.is_empty() {
                inject_system_memory_block(&mut payload, context_block);
            }
            injected_hits = Some(hit_count);
        }
    }

    // Opt-in passive chat capture: asynchronously redact & ingest user prompt with zero added latency.
    if mem_enabled && capture_chats {
        if let Some(user_text) = raw_user_text.filter(|s| !s.trim().is_empty()) {
            let st = Arc::clone(&state);
            let model_label = requested_model.clone();
            tokio::spawn(async move {
                let store = Arc::clone(&st.memory);
                let chunk_ids = tokio::task::spawn_blocking(move || {
                    let outcome = store
                        .ingest_event(IngestEventInput {
                            source: "chat".to_string(),
                            app_name: "gateway".to_string(),
                            window_title: model_label,
                            project_hint: None,
                            content: user_text.clone(),
                            created_at_ms: None,
                            dedup_threshold: None,
                        })
                        .ok()?;

                    // Redact before running heuristic fact/loop extractors so secrets never leak.
                    let redacted = redact_secrets(&user_text).text;
                    for (cat, fact_text) in extract_facts_heuristic(&redacted, "") {
                        let _ = store.add_fact(NewFactInput {
                            category: cat,
                            content: fact_text,
                            source_event_id: outcome.event_id.clone(),
                            tags: vec!["gateway-chat".to_string()],
                            pinned: false,
                            confidence: Some(0.7),
                        });
                    }
                    for loop_title in extract_open_loops_heuristic(&redacted) {
                        let _ = store.add_open_loop(NewOpenLoopInput {
                            title: loop_title,
                            status: Some("open".to_string()),
                            source_event_id: outcome.event_id.clone(),
                            due_hint: None,
                        });
                    }

                    if !outcome.deduplicated {
                        Some(outcome.chunk_ids)
                    } else {
                        None
                    }
                })
                .await
                .ok()
                .flatten();

                if let Some(ids) = chunk_ids {
                    if !ids.is_empty() {
                        st.embed_chunks_best_effort(ids).await;
                    }
                }
            });
        }
    }

    let mut resp =
        proxy_orchestrated_json(state, &headers, "/v1/chat/completions", cap, payload, None).await;

    if let Some(hits) = injected_hits {
        if let Ok(val) = HeaderValue::from_str(&hits.to_string()) {
            resp.headers_mut()
                .insert(HeaderName::from_static(MEMORY_HITS_HEADER), val);
        }
    }

    resp
}

fn parse_inject_mode(raw: &str) -> Option<MemoryInjectMode> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "off" | "none" | "false" | "0" => Some(MemoryInjectMode::Off),
        "brief" => Some(MemoryInjectMode::Brief),
        "auto" | "on" | "true" | "1" => Some(MemoryInjectMode::Auto),
        _ => None,
    }
}

fn extract_latest_user_text(payload: &serde_json::Value) -> Option<String> {
    let messages = payload.get("messages")?.as_array()?;
    for msg in messages.iter().rev() {
        if msg.get("role").and_then(|r| r.as_str()) != Some("user") {
            continue;
        }
        if let Some(text) = msg.get("content").and_then(|c| c.as_str()) {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
        if let Some(parts) = msg.get("content").and_then(|c| c.as_array()) {
            let mut combined = Vec::new();
            for p in parts {
                if let Some(t) = p.get("text").and_then(|v| v.as_str()) {
                    if !t.trim().is_empty() {
                        combined.push(t.trim());
                    }
                }
            }
            if !combined.is_empty() {
                return Some(combined.join("\n"));
            }
        }
    }
    None
}

fn build_injection_context(
    store: &unifymem_memory::MemoryStore,
    mode: MemoryInjectMode,
    query_text: &str,
) -> Result<(String, usize), unifymem_memory::MemoryError> {
    match mode {
        MemoryInjectMode::Off => Ok((String::new(), 0)),
        MemoryInjectMode::Brief => {
            let brief = build_global_brief(store, None, 2200)?;
            let count = brief.fact_count + brief.open_loop_count;
            if count == 0 && brief.recent_event_count == 0 {
                return Ok((String::new(), 0));
            }
            let block = format!(
                "[UnifyMem Global Memory Context]\n{}",
                redact_secrets(&brief.markdown).text
            );
            Ok((block, count.max(brief.recent_event_count)))
        }
        MemoryInjectMode::Auto => {
            let brief = build_global_brief(store, None, 1100)?;
            let hits = if !query_text.trim().is_empty() {
                hybrid_search(
                    store,
                    &HybridSearchQuery {
                        query: query_text.to_string(),
                        sources: Vec::new(),
                        since_ms: None,
                        limit: 5,
                    },
                    None,
                )?
            } else {
                Vec::new()
            };

            let brief_items = brief.fact_count + brief.open_loop_count;
            let total_hits = hits.len() + brief_items;
            if total_hits == 0 && brief.recent_event_count == 0 {
                return Ok((String::new(), 0));
            }

            let mut out = String::from("[UnifyMem Global Memory Context]\n");
            if brief_items > 0 || brief.recent_event_count > 0 {
                out.push_str(&redact_secrets(&brief.markdown).text);
                out.push('\n');
            }
            if !hits.is_empty() {
                out.push_str("\n### Relevant Retrieved Memories\n");
                for (idx, h) in hits.iter().enumerate() {
                    let snippet: String = h.content.chars().take(240).collect();
                    out.push_str(&format!(
                        "- [{}] ({} / {}) {}\n",
                        idx + 1,
                        h.source,
                        h.app_name,
                        redact_secrets(&snippet).text
                    ));
                }
            }
            let capped: String = out.chars().take(2500).collect();
            Ok((capped, total_hits.max(brief.recent_event_count)))
        }
    }
}

fn inject_system_memory_block(payload: &mut serde_json::Value, block: String) {
    if let Some(messages) = payload.get_mut("messages").and_then(|v| v.as_array_mut()) {
        messages.insert(
            0,
            serde_json::json!({
                "role": "system",
                "content": block,
            }),
        );
    }
}

/// `POST /v1/completions`
pub async fn handle_completions(
    State(state): State<Arc<GatewayState>>,
    headers: HeaderMap,
    Json(payload): Json<serde_json::Value>,
) -> Response {
    proxy_orchestrated_json(
        state,
        &headers,
        "/v1/completions",
        Capability::Completion,
        payload,
        None,
    )
    .await
}

/// `POST /v1/responses` (OpenAI Responses API, forwarded to oMLX / supporting upstreams).
pub async fn handle_responses(
    State(state): State<Arc<GatewayState>>,
    headers: HeaderMap,
    Json(payload): Json<serde_json::Value>,
) -> Response {
    proxy_orchestrated_json(
        state,
        &headers,
        "/v1/responses",
        Capability::Chat,
        payload,
        None,
    )
    .await
}

/// `POST /v1/messages` (Anthropic Messages API, forwarded to oMLX / supporting upstreams).
pub async fn handle_messages(
    State(state): State<Arc<GatewayState>>,
    headers: HeaderMap,
    Json(payload): Json<serde_json::Value>,
) -> Response {
    proxy_orchestrated_json(
        state,
        &headers,
        "/v1/messages",
        Capability::Chat,
        payload,
        None,
    )
    .await
}

/// `POST /v1/embeddings`
pub async fn handle_embeddings(
    State(state): State<Arc<GatewayState>>,
    headers: HeaderMap,
    Json(payload): Json<serde_json::Value>,
) -> Response {
    proxy_orchestrated_json(
        state,
        &headers,
        "/v1/embeddings",
        Capability::Embedding,
        payload,
        None,
    )
    .await
}

/// `POST /v1/rerank`
pub async fn handle_rerank(
    State(state): State<Arc<GatewayState>>,
    headers: HeaderMap,
    Json(payload): Json<serde_json::Value>,
) -> Response {
    proxy_orchestrated_json(
        state,
        &headers,
        "/v1/rerank",
        Capability::Rerank,
        payload,
        None,
    )
    .await
}
