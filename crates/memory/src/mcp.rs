use crate::db::{today_date_string, IngestEventInput, MemoryStore, NewFactInput, NewOpenLoopInput};
use crate::distiller::{build_extractive_daily_digest, build_global_brief};
use crate::search::{hybrid_search, HybridSearchQuery};
use serde_json::{json, Value};

pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

/// Handles a single MCP JSON-RPC 2.0 request against `MemoryStore`.
/// Returns `None` for JSON-RPC notifications (such as `notifications/initialized`).
pub fn handle_mcp_jsonrpc(store: &MemoryStore, req: &Value) -> Option<Value> {
    let id = req.get("id").cloned();
    let method = match req.get("method").and_then(Value::as_str) {
        Some(m) => m,
        None => {
            return Some(jsonrpc_error(
                id.unwrap_or(Value::Null),
                -32600,
                "Invalid Request: missing method",
            ));
        }
    };

    // Notifications have no response per JSON-RPC 2.0 & MCP spec
    if method == "notifications/initialized"
        || (method.starts_with("notifications/") && id.is_none())
    {
        return None;
    }

    let req_id = id.unwrap_or(Value::Null);
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    match method {
        "initialize" => Some(jsonrpc_result(
            req_id,
            json!({
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": {
                    "tools": {
                        "listChanged": false
                    }
                },
                "serverInfo": {
                    "name": "unifymem-memory",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }),
        )),
        "ping" => Some(jsonrpc_result(req_id, json!({}))),
        "tools/list" => Some(jsonrpc_result(
            req_id,
            json!({
                "tools": tool_definitions()
            }),
        )),
        "tools/call" => Some(handle_tools_call(store, req_id, &params)),
        _ => Some(jsonrpc_error(
            req_id,
            -32601,
            &format!("Method not found: {method}"),
        )),
    }
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "memory_search",
            "description": "Hybrid search across local UnifyMem Global Memory (FTS5 BM25 + recency + embeddings).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Search query text" },
                    "sources": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Optional source filters: screen, chat, file, audio, manual"
                    },
                    "since_ms": { "type": "integer", "description": "Optional lower-bound Unix timestamp in ms" },
                    "limit": { "type": "integer", "description": "Maximum results (default 10)" }
                },
                "required": ["query"]
            }
        },
        {
            "name": "memory_global_brief",
            "description": "Return a concise Global Context Brief containing pinned facts, open loops, active projects, and recent 24h activity.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "project": { "type": "string", "description": "Optional project filter" },
                    "max_chars": { "type": "integer", "description": "Maximum Markdown length (default 2500)" }
                }
            }
        },
        {
            "name": "memory_timeline",
            "description": "List chronological activity events from local memory filtered by date, source, or app.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "date": { "type": "string", "description": "Optional calendar date (YYYY-MM-DD)" },
                    "source": { "type": "string", "description": "Optional source filter (screen, chat, file, audio, manual)" },
                    "app": { "type": "string", "description": "Optional app or window title substring" },
                    "limit": { "type": "integer", "description": "Maximum events to return (default 25)" }
                }
            }
        },
        {
            "name": "memory_daily_digest",
            "description": "Retrieve (or deterministically generate) the Daily Digest Markdown summary for a given YYYY-MM-DD date.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "date": { "type": "string", "description": "Optional date YYYY-MM-DD (defaults to today)" }
                }
            }
        },
        {
            "name": "memory_open_loops",
            "description": "List tracked open loops / unresolved tasks and follow-ups.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "status": { "type": "string", "description": "Filter by status: open, done, dismissed, or all (default open)" },
                    "limit": { "type": "integer", "description": "Maximum items (default 25)" }
                }
            }
        },
        {
            "name": "memory_remember",
            "description": "Store a new durable fact, manual context event, or open loop into UnifyMem Global Memory (secrets are automatically redacted).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "content": { "type": "string", "description": "Text to remember" },
                    "kind": { "type": "string", "description": "Storage kind: fact (default), event, or open_loop" },
                    "category": { "type": "string", "description": "Fact category (e.g. preference, decision, environment, note)" },
                    "tags": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Optional tags for facts"
                    },
                    "pinned": { "type": "boolean", "description": "Pin fact to always appear in Global Brief" },
                    "due_hint": { "type": "string", "description": "Optional due hint when kind is open_loop" },
                    "project_hint": { "type": "string", "description": "Optional project name" }
                },
                "required": ["content"]
            }
        }
    ])
}

fn handle_tools_call(store: &MemoryStore, req_id: Value, params: &Value) -> Value {
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return jsonrpc_error(req_id, -32602, "Invalid params: missing tool name");
    };
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));

    let outcome: Result<Value, String> = match name {
        "memory_search" => tool_memory_search(store, &args),
        "memory_global_brief" => tool_memory_global_brief(store, &args),
        "memory_timeline" => tool_memory_timeline(store, &args),
        "memory_daily_digest" => tool_memory_daily_digest(store, &args),
        "memory_open_loops" => tool_memory_open_loops(store, &args),
        "memory_remember" => tool_memory_remember(store, &args),
        other => {
            return jsonrpc_error(req_id, -32602, &format!("Unknown tool: {other}"));
        }
    };

    match outcome {
        Ok(payload) => {
            let text = match payload {
                Value::String(s) => s,
                other => serde_json::to_string_pretty(&other).unwrap_or_else(|_| other.to_string()),
            };
            jsonrpc_result(
                req_id,
                json!({
                    "content": [{ "type": "text", "text": text }],
                    "isError": false
                }),
            )
        }
        Err(msg) => jsonrpc_result(
            req_id,
            json!({
                "content": [{ "type": "text", "text": msg }],
                "isError": true
            }),
        ),
    }
}

fn tool_memory_search(store: &MemoryStore, args: &Value) -> Result<Value, String> {
    let query_str = args
        .get("query")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let sources: Vec<String> = args
        .get("sources")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let since_ms = args.get("since_ms").and_then(Value::as_i64);
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .map(|v| v as usize)
        .unwrap_or(10);

    let hits = hybrid_search(
        store,
        &HybridSearchQuery {
            query: query_str,
            sources,
            since_ms,
            limit,
        },
        None,
    )
    .map_err(|e| e.to_string())?;

    serde_json::to_value(json!({ "hits": hits })).map_err(|e| e.to_string())
}

fn tool_memory_global_brief(store: &MemoryStore, args: &Value) -> Result<Value, String> {
    let project = args.get("project").and_then(Value::as_str);
    let max_chars = args
        .get("max_chars")
        .and_then(Value::as_u64)
        .map(|v| v as usize)
        .unwrap_or(2500);
    let brief = build_global_brief(store, project, max_chars).map_err(|e| e.to_string())?;
    Ok(Value::String(brief.markdown))
}

fn tool_memory_timeline(store: &MemoryStore, args: &Value) -> Result<Value, String> {
    let date = args.get("date").and_then(Value::as_str);
    let source = args.get("source").and_then(Value::as_str);
    let app = args.get("app").and_then(Value::as_str);
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .map(|v| v as usize)
        .unwrap_or(25);
    let events = store
        .list_timeline(date, source, app, limit)
        .map_err(|e| e.to_string())?;
    serde_json::to_value(json!({ "events": events })).map_err(|e| e.to_string())
}

fn tool_memory_daily_digest(store: &MemoryStore, args: &Value) -> Result<Value, String> {
    let date = args
        .get("date")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(today_date_string);

    let digest = match store.get_daily_digest(&date).map_err(|e| e.to_string())? {
        Some(existing) => existing,
        None => build_extractive_daily_digest(store, &date).map_err(|e| e.to_string())?,
    };
    Ok(Value::String(digest.summary_md))
}

fn tool_memory_open_loops(store: &MemoryStore, args: &Value) -> Result<Value, String> {
    let status = args.get("status").and_then(Value::as_str).or(Some("open"));
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .map(|v| v as usize)
        .unwrap_or(25);
    let loops = store
        .list_open_loops(status, limit)
        .map_err(|e| e.to_string())?;
    serde_json::to_value(json!({ "open_loops": loops })).map_err(|e| e.to_string())
}

fn tool_memory_remember(store: &MemoryStore, args: &Value) -> Result<Value, String> {
    let content = args
        .get("content")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "missing required argument 'content'".to_string())?
        .to_string();

    let kind = args
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("fact")
        .trim()
        .to_lowercase();
    let project_hint = args
        .get("project_hint")
        .and_then(Value::as_str)
        .map(str::to_string);

    // Always index into context_events/memory_chunks so immediate `memory_search` finds it.
    let event_outcome = store
        .ingest_event(IngestEventInput {
            source: "manual".to_string(),
            app_name: "mcp".to_string(),
            window_title: format!("memory_remember:{kind}"),
            project_hint: project_hint.clone(),
            content: content.clone(),
            created_at_ms: None,
            dedup_threshold: None,
        })
        .map_err(|e| e.to_string())?;

    match kind.as_str() {
        "event" => serde_json::to_value(json!({
            "kind": "event",
            "event_id": event_outcome.event_id,
            "redaction_count": event_outcome.redaction_count
        }))
        .map_err(|e| e.to_string()),
        "open_loop" => {
            let due_hint = args
                .get("due_hint")
                .and_then(Value::as_str)
                .map(str::to_string);
            let item = store
                .add_open_loop(NewOpenLoopInput {
                    title: content,
                    status: Some("open".to_string()),
                    source_event_id: event_outcome.event_id.clone(),
                    due_hint,
                })
                .map_err(|e| e.to_string())?;
            serde_json::to_value(json!({
                "kind": "open_loop",
                "open_loop": item,
                "event_id": event_outcome.event_id,
                "redaction_count": event_outcome.redaction_count
            }))
            .map_err(|e| e.to_string())
        }
        _ => {
            let category = args
                .get("category")
                .and_then(Value::as_str)
                .unwrap_or("note")
                .to_string();
            let tags: Vec<String> = args
                .get("tags")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let pinned = args.get("pinned").and_then(Value::as_bool).unwrap_or(false);
            let fact = store
                .add_fact(NewFactInput {
                    category,
                    content,
                    source_event_id: event_outcome.event_id.clone(),
                    tags,
                    pinned,
                    confidence: Some(1.0),
                })
                .map_err(|e| e.to_string())?;
            serde_json::to_value(json!({
                "kind": "fact",
                "fact": fact,
                "event_id": event_outcome.event_id,
                "redaction_count": event_outcome.redaction_count
            }))
            .map_err(|e| e.to_string())
        }
    }
}

fn jsonrpc_result(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

fn jsonrpc_error(id: Value, code: i32, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message
        }
    })
}
