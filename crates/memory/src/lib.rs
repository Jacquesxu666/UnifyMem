//! UnifyMem Global Memory & Context Hub crate.
//!
//! Provides local-first SQLite FTS5 + vector hybrid memory storage, secret redaction,
//! Magpie-style frame deduplication, watched folder incremental sync, Global Context Brief
//! & Daily Digest distillation, and an MCP JSON-RPC 2.0 server (`unifymem-mcp`).

pub mod db;
pub mod distiller;
pub mod error;
pub mod mcp;
pub mod redactor;
pub mod search;
pub mod watcher;

pub const CRATE_VERSION: &str = env!("CARGO_PKG_VERSION");

pub use db::{
    day_bounds_ms, now_epoch_ms, today_date_string, ContextEvent, DailyDigest, IngestEventInput,
    IngestOutcome, MemoryChunk, MemoryFact, MemoryStatus, MemoryStore, NewFactInput,
    NewOpenLoopInput, OpenLoop, PurgeReport, PurgeScope, UpdateFactInput, UpdateOpenLoopInput,
    WatchedFileRecord,
};
pub use distiller::{
    build_extractive_daily_digest, build_global_brief, extract_facts_heuristic,
    extract_open_loops_heuristic, generate_daily_digest, GlobalBrief,
};
pub use error::MemoryError;
pub use mcp::{handle_mcp_jsonrpc, MCP_PROTOCOL_VERSION};
pub use redactor::{is_app_excluded, redact_secrets, text_similarity, RedactionResult};
pub use search::{cosine_similarity, hybrid_search, HybridSearchQuery, SearchHit};
pub use watcher::{scan_watched_dirs, WatchScanReport};

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::fs;

    #[test]
    fn redacts_all_supported_secret_types() {
        // Fixture secrets are split with concat! so secret scanners never see a contiguous token.
        let sample = concat!(
            "OPENAI=sk", "-proj-1234567890abcdefghij1234567890\n",
            "ANTHROPIC=sk", "-ant-api03-abcdef1234567890abcdef1234\n",
            "UNIFYMEM=um", "-sk-0123456789abcdef0123456789abcdef\n",
            "GH1=gh", "p_abcdefghijklmnopqrstuvwxyz1234567890\n",
            "GH2=gh", "o_abcdefghijklmnopqrstuvwxyz1234567890\n",
            "SLACK=xo", "xb-123456789012-123456789012-abcdefghijklmnop\n",
            "GOOGLE=AI", "zaSyDaGmWKa4JsXZ-HjGw7ISLn_3namBGqeQe\n",
            "Authorization: Bearer super_secret_token_9876543210\n",
            "JWT=eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U\n",
            "-----BEGIN RSA ", "PRIVATE KEY-----\n",
            "MIIEowIBAAKCAQEAnFakeKeyBody1234567890\n",
            "-----END RSA ", "PRIVATE KEY-----\n",
            "DB_PASSWORD=my_super_secret_pw\n",
            "MY_CUSTOM_SECRET=\"quoted-secret-val\"\n",
            "CARD=4111-1111-1111-1111\n",
        );
        let res = redact_secrets(sample);
        assert!(res.redaction_count >= 12, "got {}", res.redaction_count);
        for forbidden in [
            "sk-proj-1234567890",
            "sk-ant-api03-",
            "um-sk-0123456789",
            "ghp_abcdef",
            "gho_abcdef",
            "xoxb-123456",
            "AIzaSyDaGmWKa4JsXZ",
            "super_secret_token_9876543210",
            "dozjgNryP4J3jVmNHl0w5N",
            "MIIEowIBAAKCAQEA",
            "my_super_secret_pw",
            "quoted-secret-val",
            "4111-1111-1111-1111",
        ] {
            assert!(
                !res.text.contains(forbidden),
                "secret leaked in redacted output: {forbidden}\noutput:\n{}",
                res.text
            );
        }
        assert!(res.text.contains("[REDACTED:openai_key]"));
        assert!(res.text.contains("[REDACTED:anthropic_key]"));
        assert!(res.text.contains("[REDACTED:unifymem_key]"));
        assert!(res.text.contains("[REDACTED:github_token]"));
        assert!(res.text.contains("[REDACTED:slack_token]"));
        assert!(res.text.contains("[REDACTED:google_api_key]"));
        assert!(res.text.contains("[REDACTED:bearer_token]"));
        assert!(res.text.contains("[REDACTED:jwt]"));
        assert!(res.text.contains("[REDACTED:pem_private_key]"));
        assert!(res.text.contains("[REDACTED:env_secret]"));
        assert!(res.text.contains("[REDACTED:credit_card]"));
    }

    #[test]
    fn similarity_dedup_and_app_blocklist_work() {
        let frame_a = "UnifyMem Desktop Console — Mac Studio unified memory 42.1 GB used 14:21";
        let frame_b = "UnifyMem Desktop Console — Mac Studio unified memory 42.3 GB used 14:22";
        let frame_c = "Completely different browser article about Rust SQLite FTS5 indexing";

        let sim_close = text_similarity(frame_a, frame_b);
        let sim_far = text_similarity(frame_a, frame_c);
        assert!(sim_close > 0.85, "expected >0.85, got {sim_close}");
        assert!(sim_far < 0.25, "expected <0.25, got {sim_far}");
        assert_eq!(text_similarity("same text", "same text"), 1.0);

        let blocklist = vec![
            "1Password".to_string(),
            "Keychain Access".to_string(),
            "Private Browsing".to_string(),
        ];
        assert!(is_app_excluded("1password 8", "Vault", &blocklist));
        assert!(is_app_excluded(
            "Safari",
            "Bank Login — Private Browsing",
            &blocklist
        ));
        assert!(!is_app_excluded("Cursor", "UnifyMem — lib.rs", &blocklist));

        let store = MemoryStore::open_in_memory().expect("open memory db");
        let first = store
            .ingest_event(IngestEventInput {
                source: "screen".to_string(),
                app_name: "UnifyMem".to_string(),
                window_title: "Console".to_string(),
                project_hint: Some("UnifyMem".to_string()),
                content: frame_a.to_string(),
                created_at_ms: None,
                dedup_threshold: Some(0.85),
            })
            .expect("ingest first");
        assert!(!first.deduplicated);
        assert!(first.event_id.is_some());

        let dup = store
            .ingest_event(IngestEventInput {
                source: "screen".to_string(),
                app_name: "UnifyMem".to_string(),
                window_title: "Console".to_string(),
                project_hint: Some("UnifyMem".to_string()),
                content: frame_b.to_string(),
                created_at_ms: None,
                dedup_threshold: Some(0.85),
            })
            .expect("ingest dup");
        assert!(dup.deduplicated);
        assert_eq!(dup.event_id, first.event_id);

        let distinct = store
            .ingest_event(IngestEventInput {
                source: "screen".to_string(),
                app_name: "UnifyMem".to_string(),
                window_title: "Browser".to_string(),
                project_hint: Some("UnifyMem".to_string()),
                content: frame_c.to_string(),
                created_at_ms: None,
                dedup_threshold: Some(0.85),
            })
            .expect("ingest distinct");
        assert!(!distinct.deduplicated);
        assert_eq!(store.status().expect("status").event_count, 2);
    }

    #[test]
    fn hybrid_search_combines_fts5_and_vector_embeddings() {
        let store = MemoryStore::open_in_memory().expect("open memory db");

        let e1 = store
            .ingest_event(IngestEventInput {
                source: "chat".to_string(),
                app_name: "Codex".to_string(),
                window_title: "Gateway".to_string(),
                project_hint: Some("UnifyMem".to_string()),
                content: "Configured Thunderbolt 5 bridge to peer-mac node for bge-m3 embeddings."
                    .to_string(),
                created_at_ms: None,
                dedup_threshold: None,
            })
            .expect("ingest e1");

        let e2 = store
            .ingest_event(IngestEventInput {
                source: "file".to_string(),
                app_name: "watched_file".to_string(),
                window_title: "design.md".to_string(),
                project_hint: Some("UnifyMem".to_string()),
                content: "Apple Silicon unified memory allocator keeps local inference fast."
                    .to_string(),
                created_at_ms: None,
                dedup_threshold: None,
            })
            .expect("ingest e2");

        // Pure FTS5 search without query embedding
        let fts_hits = hybrid_search(
            &store,
            &HybridSearchQuery {
                query: "Thunderbolt peer-mac".to_string(),
                sources: vec![],
                since_ms: None,
                limit: 5,
            },
            None,
        )
        .expect("fts search");
        assert_eq!(fts_hits.len(), 1);
        assert_eq!(fts_hits[0].event_id, e1.event_id.clone().unwrap());

        // Store embeddings and run hybrid search where vector pulls in semantic hit e2
        store
            .store_embedding(&e1.chunk_ids[0], "bge-m3", &[0.0, 1.0, 0.0])
            .expect("store emb 1");
        store
            .store_embedding(&e2.chunk_ids[0], "bge-m3", &[1.0, 0.0, 0.0])
            .expect("store emb 2");

        let vec_hits = hybrid_search(
            &store,
            &HybridSearchQuery {
                query: "completely unrelated keyword".to_string(),
                sources: vec![],
                since_ms: None,
                limit: 5,
            },
            Some(&[0.98, 0.05, 0.0]),
        )
        .expect("vector search");
        assert!(!vec_hits.is_empty());
        assert_eq!(vec_hits[0].event_id, e2.event_id.unwrap());

        // Source filter
        let filtered = hybrid_search(
            &store,
            &HybridSearchQuery {
                query: "Thunderbolt".to_string(),
                sources: vec!["screen".to_string()],
                since_ms: None,
                limit: 5,
            },
            None,
        )
        .expect("filtered search");
        assert!(filtered.is_empty());
    }

    #[test]
    fn ttl_prune_removes_old_raw_screen_events_and_preserves_facts_and_digests() {
        let store = MemoryStore::open_in_memory().expect("open memory db");
        let now = now_epoch_ms();
        let old_ts = now - 45 * 86_400_000; // 45 days ago

        let old_screen = store
            .ingest_event(IngestEventInput {
                source: "screen".to_string(),
                app_name: "Safari".to_string(),
                window_title: "Docs".to_string(),
                project_hint: None,
                content: "Expired raw screen OCR text from 45 days ago.".to_string(),
                created_at_ms: Some(old_ts),
                dedup_threshold: None,
            })
            .expect("old screen");

        store
            .ingest_event(IngestEventInput {
                source: "screen".to_string(),
                app_name: "Safari".to_string(),
                window_title: "Recent".to_string(),
                project_hint: None,
                content: "Fresh raw screen OCR text from today.".to_string(),
                created_at_ms: Some(now),
                dedup_threshold: None,
            })
            .expect("fresh screen");

        store
            .ingest_event(IngestEventInput {
                source: "manual".to_string(),
                app_name: "ui".to_string(),
                window_title: "note".to_string(),
                project_hint: None,
                content: "Old manual note should survive raw TTL prune.".to_string(),
                created_at_ms: Some(old_ts),
                dedup_threshold: None,
            })
            .expect("old manual");

        let fact = store
            .add_fact(NewFactInput {
                category: "preference".to_string(),
                content: "Always prefer local Apple Silicon models first.".to_string(),
                source_event_id: old_screen.event_id.clone(),
                tags: vec!["routing".to_string()],
                pinned: true,
                confidence: Some(1.0),
            })
            .expect("add fact");

        store
            .upsert_daily_digest(&DailyDigest {
                date: "2026-11-10".to_string(),
                summary_md: "# Daily Digest — 2026-11-10\nSummary.".to_string(),
                projects: vec!["UnifyMem".to_string()],
                highlights: vec!["Shipped v0.4".to_string()],
                generated_by: "extractive".to_string(),
                created_at_ms: old_ts,
            })
            .expect("upsert digest");

        let deleted = store.prune_expired_raw_events(30).expect("prune");
        assert_eq!(deleted, 1);

        let status = store.status().expect("status");
        assert_eq!(status.event_count, 2);
        assert_eq!(status.fact_count, 1);
        assert_eq!(status.digest_count, 1);

        // Fact survived and its source_event_id was cleanly set to NULL via ON DELETE SET NULL
        let facts = store.list_facts(None, false, 10).expect("list facts");
        assert_eq!(facts[0].id, fact.id);
        assert!(facts[0].source_event_id.is_none());

        // Pruned screen event is also removed from FTS5 index
        let expired_hits = hybrid_search(
            &store,
            &HybridSearchQuery {
                query: "Expired".to_string(),
                ..Default::default()
            },
            None,
        )
        .expect("search pruned");
        assert!(expired_hits.is_empty());

        let remaining_screen_hits = hybrid_search(
            &store,
            &HybridSearchQuery {
                query: "raw screen OCR".to_string(),
                sources: vec!["screen".to_string()],
                ..Default::default()
            },
            None,
        )
        .expect("search remaining screen");
        assert_eq!(remaining_screen_hits.len(), 1);
        assert!(remaining_screen_hits[0].content.contains("Fresh"));
    }

    #[test]
    fn watched_folder_incremental_sync_skips_unchanged_and_git() {
        let dir = std::env::temp_dir().join(format!(
            "unifymem-watch-test-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(dir.join(".git")).expect("mkdir .git");
        fs::create_dir_all(dir.join("notes")).expect("mkdir notes");

        let note_path = dir.join("notes/plan.md");
        fs::write(
            &note_path,
            "# UnifyMem v0.5\nAPI_KEY=supersecretvalue12345\n",
        )
        .expect("write md");
        fs::write(dir.join(".git/ignored.md"), "should never be scanned").expect("write git");
        fs::write(dir.join("notes/binary.png"), [0u8, 1, 2, 3]).expect("write png");

        let store = MemoryStore::open_in_memory().expect("open db");
        let dir_str = dir.to_string_lossy().to_string();

        let first = scan_watched_dirs(&store, &[dir_str.clone()]);
        assert_eq!(first.dirs_scanned, 1);
        assert_eq!(first.files_seen, 1);
        assert_eq!(first.files_ingested, 1);
        assert_eq!(first.files_skipped_unchanged, 0);

        // Verify secret inside watched file was redacted before storage
        let events = store
            .list_timeline(None, Some("file"), None, 10)
            .expect("timeline");
        assert_eq!(events.len(), 1);
        assert!(!events[0].content.contains("supersecretvalue12345"));
        assert!(events[0].content.contains("[REDACTED:env_secret]"));

        // Second scan skips unchanged file
        let second = scan_watched_dirs(&store, &[dir_str.clone()]);
        assert_eq!(second.files_seen, 1);
        assert_eq!(second.files_ingested, 0);
        assert_eq!(second.files_skipped_unchanged, 1);

        // Modify file -> re-ingested
        fs::write(
            &note_path,
            "# UnifyMem v0.5\nUpdated notes for MCP server.\n",
        )
        .expect("update md");
        let third = scan_watched_dirs(&store, &[dir_str]);
        assert_eq!(third.files_ingested, 1);
        assert_eq!(third.files_skipped_unchanged, 0);

        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn global_brief_extractive_digest_and_heuristics() {
        let store = MemoryStore::open_in_memory().expect("open db");
        let today = today_date_string();

        store
            .ingest_event(IngestEventInput {
                source: "chat".to_string(),
                app_name: "Codex".to_string(),
                window_title: "UnifyMem v0.5".to_string(),
                project_hint: Some("UnifyMem".to_string()),
                content: "Implemented SQLite FTS5 hybrid search and MCP server.".to_string(),
                created_at_ms: None,
                dedup_threshold: None,
            })
            .expect("ingest");

        store
            .add_fact(NewFactInput {
                category: "environment".to_string(),
                content: "Primary Mac Studio pairs with peer-mac over Thunderbolt.".to_string(),
                source_event_id: None,
                tags: vec!["UnifyMem".to_string(), "hardware".to_string()],
                pinned: true,
                confidence: Some(1.0),
            })
            .expect("add fact");

        store
            .add_open_loop(NewOpenLoopInput {
                title: "Verify UnifyMem.app v0.5.0 DMG build".to_string(),
                status: Some("open".to_string()),
                source_event_id: None,
                due_hint: Some("today".to_string()),
            })
            .expect("add loop");

        let brief = build_global_brief(&store, Some("UnifyMem"), 2500).expect("brief");
        assert_eq!(brief.fact_count, 1);
        assert_eq!(brief.open_loop_count, 1);
        assert_eq!(brief.recent_event_count, 1);
        assert!(brief.markdown.contains("[pinned]"));
        assert!(brief
            .markdown
            .contains("Verify UnifyMem.app v0.5.0 DMG build"));

        // Offline/unreachable LLM endpoint must cleanly fall back to deterministic extractive digest
        let digest =
            generate_daily_digest(&store, &today, Some(("http://127.0.0.1:1", "fast", None)))
                .await
                .expect("digest fallback");
        assert_eq!(digest.date, today);
        assert_eq!(digest.generated_by, "extractive");
        assert!(digest.summary_md.contains("Daily Digest"));
        assert!(digest.projects.contains(&"UnifyMem".to_string()));

        let loops = extract_open_loops_heuristic(
            "- [ ] Wire tray pause toggle\nTODO: Run cargo test --workspace\nRemember to update README",
        );
        assert_eq!(loops.len(), 3);

        let facts = extract_facts_heuristic(
            "I prefer Rust over Python for local daemons.\nRemember that peer-mac is at 10.0.0.2.",
            "Decision: use SQLite WAL mode with FTS5.",
        );
        assert!(facts.len() >= 3);
    }

    #[test]
    fn mcp_jsonrpc_round_trip_covers_all_six_tools() {
        let store = MemoryStore::open_in_memory().expect("open db");

        let init = handle_mcp_jsonrpc(
            &store,
            &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}),
        )
        .expect("initialize response");
        assert_eq!(
            init.pointer("/result/protocolVersion")
                .and_then(Value::as_str),
            Some("2024-11-05")
        );

        // Notification returns None
        assert!(handle_mcp_jsonrpc(
            &store,
            &json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
        )
        .is_none());

        // Ping
        let ping = handle_mcp_jsonrpc(
            &store,
            &json!({"jsonrpc": "2.0", "id": 2, "method": "ping"}),
        )
        .expect("ping");
        assert!(ping.get("result").is_some());

        // tools/list returns all 6 tools
        let list = handle_mcp_jsonrpc(
            &store,
            &json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list"}),
        )
        .expect("tools/list");
        let tool_names: Vec<&str> = list
            .pointer("/result/tools")
            .and_then(Value::as_array)
            .expect("tools array")
            .iter()
            .filter_map(|t| t.get("name").and_then(Value::as_str))
            .collect();
        for expected in [
            "memory_search",
            "memory_global_brief",
            "memory_timeline",
            "memory_daily_digest",
            "memory_open_loops",
            "memory_remember",
        ] {
            assert!(
                tool_names.contains(&expected),
                "missing MCP tool {expected}"
            );
        }
        assert_eq!(tool_names.len(), 6);

        // tools/call -> memory_remember (fact + open_loop)
        let remember = handle_mcp_jsonrpc(
            &store,
            &json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": {
                    "name": "memory_remember",
                    "arguments": {
                        "content": "UnifyMem MCP uses SQLite FTS5 with key sk-proj-1234567890abcdefghij1234",
                        "category": "architecture",
                        "pinned": true,
                        "project_hint": "UnifyMem"
                    }
                }
            }),
        )
        .expect("remember");
        let remember_text = remember
            .pointer("/result/content/0/text")
            .and_then(Value::as_str)
            .unwrap();
        assert!(remember_text.contains("[REDACTED:openai_key]"));
        assert!(!remember_text.contains("sk-proj-1234567890"));

        handle_mcp_jsonrpc(
            &store,
            &json!({
                "jsonrpc": "2.0",
                "id": 5,
                "method": "tools/call",
                "params": {
                    "name": "memory_remember",
                    "arguments": {
                        "content": "Ship v0.5 release notes",
                        "kind": "open_loop",
                        "due_hint": "tomorrow"
                    }
                }
            }),
        )
        .expect("remember loop");

        // memory_search finds what was remembered
        let search = handle_mcp_jsonrpc(
            &store,
            &json!({
                "jsonrpc": "2.0",
                "id": 6,
                "method": "tools/call",
                "params": {
                    "name": "memory_search",
                    "arguments": { "query": "SQLite FTS5" }
                }
            }),
        )
        .expect("search");
        let search_text = search
            .pointer("/result/content/0/text")
            .and_then(Value::as_str)
            .unwrap();
        assert!(search_text.contains("UnifyMem MCP uses SQLite FTS5"));

        // memory_global_brief, memory_timeline, memory_daily_digest, memory_open_loops
        for (id, tool_name, arguments) in [
            (7, "memory_global_brief", json!({ "project": "UnifyMem" })),
            (8, "memory_timeline", json!({ "limit": 10 })),
            (9, "memory_daily_digest", json!({})),
            (10, "memory_open_loops", json!({ "status": "open" })),
        ] {
            let resp = handle_mcp_jsonrpc(
                &store,
                &json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "method": "tools/call",
                    "params": { "name": tool_name, "arguments": arguments }
                }),
            )
            .expect(tool_name);
            assert_eq!(
                resp.pointer("/result/isError").and_then(Value::as_bool),
                Some(false),
                "{tool_name} returned error: {resp}"
            );
        }
    }

    #[test]
    fn purge_scopes_behave_accurately() {
        let store = MemoryStore::open_in_memory().expect("open db");
        let now = now_epoch_ms();

        store
            .ingest_event(IngestEventInput {
                source: "screen".to_string(),
                app_name: "Cursor".to_string(),
                window_title: "Recent".to_string(),
                project_hint: None,
                content: "Recent screen frame".to_string(),
                created_at_ms: Some(now),
                dedup_threshold: None,
            })
            .expect("recent screen");

        store
            .ingest_event(IngestEventInput {
                source: "screen".to_string(),
                app_name: "Cursor".to_string(),
                window_title: "Older".to_string(),
                project_hint: None,
                content: "Older screen frame from 3 hours ago".to_string(),
                created_at_ms: Some(now - 3 * 3_600_000),
                dedup_threshold: None,
            })
            .expect("older screen");

        store
            .ingest_event(IngestEventInput {
                source: "manual".to_string(),
                app_name: "ui".to_string(),
                window_title: "Note".to_string(),
                project_hint: None,
                content: "Older manual note".to_string(),
                created_at_ms: Some(now - 3 * 3_600_000),
                dedup_threshold: None,
            })
            .expect("manual note");

        store
            .add_fact(NewFactInput {
                category: "note".to_string(),
                content: "Durable fact".to_string(),
                source_event_id: None,
                tags: vec![],
                pinned: false,
                confidence: None,
            })
            .expect("fact");

        let r1 = store.purge(PurgeScope::LastHour).expect("purge last hour");
        assert_eq!(r1.events_deleted, 1);
        assert_eq!(store.status().unwrap().event_count, 2);

        let r2 = store.purge(PurgeScope::RawEvents).expect("purge raw");
        assert_eq!(r2.events_deleted, 1);
        assert_eq!(store.status().unwrap().event_count, 1);
        assert_eq!(store.status().unwrap().fact_count, 1);

        let r3 = store.purge(PurgeScope::All).expect("purge all");
        assert_eq!(r3.events_deleted, 1);
        assert_eq!(r3.facts_deleted, 1);
        let final_st = store.status().unwrap();
        assert_eq!(final_st.event_count, 0);
        assert_eq!(final_st.chunk_count, 0);
        assert_eq!(final_st.fact_count, 0);
    }

    #[test]
    fn file_backed_wal_and_crud_updates_and_cjk_search() {
        let dir = std::env::temp_dir().join(format!(
            "unifymem-db-test-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        let db_path = dir.join("memory.db");

        let store = MemoryStore::open(&db_path).expect("open file db");
        store
            .ingest_event(IngestEventInput {
                source: "manual".to_string(),
                app_name: "UnifyMem".to_string(),
                window_title: "笔记".to_string(),
                project_hint: Some("UnifyMem".to_string()),
                content: "雷电5直连副机 peer-mac 跑后台全局记忆蒸馏任务。".to_string(),
                created_at_ms: None,
                dedup_threshold: None,
            })
            .expect("ingest cjk");

        let cjk_hits = hybrid_search(
            &store,
            &HybridSearchQuery {
                query: "全局记忆".to_string(),
                ..Default::default()
            },
            None,
        )
        .expect("cjk search");
        assert_eq!(cjk_hits.len(), 1);
        assert!(cjk_hits[0].content.contains("peer-mac"));

        let fact = store
            .add_fact(NewFactInput {
                category: "note".to_string(),
                content: "Initial fact".to_string(),
                source_event_id: None,
                tags: vec!["v0.5".to_string()],
                pinned: false,
                confidence: Some(0.9),
            })
            .expect("add fact");
        let updated_fact = store
            .update_fact(
                &fact.id,
                UpdateFactInput {
                    pinned: Some(true),
                    content: Some(
                        concat!(
                            "Updated fact with token gh",
                            "p_abcdefghijklmnopqrstuvwxyz123456"
                        )
                        .to_string(),
                    ),
                    ..Default::default()
                },
            )
            .expect("update fact")
            .expect("fact exists");
        assert!(updated_fact.pinned);
        assert!(updated_fact.content.contains("[REDACTED:github_token]"));
        assert!(store.delete_fact(&fact.id).expect("delete fact"));

        let item = store
            .add_open_loop(NewOpenLoopInput {
                title: "Check peer Mac health".to_string(),
                status: None,
                source_event_id: None,
                due_hint: None,
            })
            .expect("add loop");
        let done = store
            .update_open_loop(
                &item.id,
                UpdateOpenLoopInput {
                    status: Some("done".to_string()),
                    due_hint: Some("completed".to_string()),
                    ..Default::default()
                },
            )
            .expect("update loop")
            .expect("loop exists");
        assert_eq!(done.status, "done");
        assert!(store.delete_open_loop(&item.id).expect("delete loop"));

        assert!(store.status().expect("status").db_size_bytes > 0);
        drop(store);
        let _ = fs::remove_dir_all(&dir);
    }
}
