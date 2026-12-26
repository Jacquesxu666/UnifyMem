use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
use unifymem_core::UnifyMemConfig;
use unifymem_memory::mcp::handle_mcp_jsonrpc;
use unifymem_memory::MemoryStore;

fn main() {
    let store = match open_store_from_env() {
        Ok(s) => s,
        Err(err) => {
            eprintln!("unifymem-mcp: failed to open memory database: {err}");
            std::process::exit(1);
        }
    };

    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());

    for line_res in stdin.lock().lines() {
        let line = match line_res {
            Ok(l) => l,
            Err(err) => {
                eprintln!("unifymem-mcp: stdin read error: {err}");
                break;
            }
        };

        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let response = match serde_json::from_str::<Value>(trimmed) {
            Ok(req) => handle_mcp_jsonrpc(&store, &req),
            Err(err) => Some(json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": {
                    "code": -32700,
                    "message": format!("Parse error: {err}")
                }
            })),
        };

        if let Some(resp) = response {
            if let Ok(serialized) = serde_json::to_string(&resp) {
                if writeln!(out, "{serialized}").is_err() || out.flush().is_err() {
                    break;
                }
            }
        }
    }
}

fn open_store_from_env() -> Result<MemoryStore, unifymem_memory::MemoryError> {
    if let Ok(raw) = std::env::var("UNIFYMEM_MEMORY_DB") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return MemoryStore::open_from_path_str(trimmed);
        }
    }
    let default_path = UnifyMemConfig::default_memory_db_path();
    MemoryStore::open(default_path)
}
