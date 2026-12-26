use crate::error::MemoryError;
use crate::redactor::{redact_secrets, text_similarity};
use chrono::{Duration, Local, NaiveDate, TimeZone, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use uuid::Uuid;

/// A single raw context event captured from screen OCR, gateway chat, watched files, audio, or manual note.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextEvent {
    pub id: String,
    pub source: String,
    pub app_name: String,
    pub window_title: String,
    pub project_hint: Option<String>,
    pub content: String,
    pub content_hash: String,
    pub created_at_ms: i64,
}

/// An indexed text chunk derived from a `ContextEvent`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryChunk {
    pub id: String,
    pub event_id: String,
    pub source: String,
    pub content: String,
    pub created_at_ms: i64,
}

/// Input payload for ingesting a new context event.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IngestEventInput {
    pub source: String,
    #[serde(default)]
    pub app_name: String,
    #[serde(default)]
    pub window_title: String,
    #[serde(default)]
    pub project_hint: Option<String>,
    pub content: String,
    #[serde(default)]
    pub created_at_ms: Option<i64>,
    /// Optional similarity threshold (`0.0..=1.0`) against the latest event from the same
    /// `(source, app_name)`. When matched, insertion is skipped as a duplicate.
    #[serde(default)]
    pub dedup_threshold: Option<f32>,
}

/// Result of calling [`MemoryStore::ingest_event`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IngestOutcome {
    pub deduplicated: bool,
    pub event_id: Option<String>,
    pub chunk_ids: Vec<String>,
    pub redaction_count: usize,
    pub redacted_types: Vec<String>,
    pub similarity_with_previous: Option<f32>,
}

/// A durable distilled fact stored across sessions and clients.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryFact {
    pub id: String,
    pub category: String,
    pub content: String,
    pub source_event_id: Option<String>,
    pub tags: Vec<String>,
    pub pinned: bool,
    pub confidence: f32,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewFactInput {
    #[serde(default = "default_fact_category")]
    pub category: String,
    pub content: String,
    #[serde(default)]
    pub source_event_id: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub confidence: Option<f32>,
}

fn default_fact_category() -> String {
    "note".to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateFactInput {
    pub category: Option<String>,
    pub content: Option<String>,
    pub tags: Option<Vec<String>>,
    pub pinned: Option<bool>,
    pub confidence: Option<f32>,
}

/// An open loop / unresolved task or follow-up item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenLoop {
    pub id: String,
    pub title: String,
    pub status: String,
    pub source_event_id: Option<String>,
    pub due_hint: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewOpenLoopInput {
    pub title: String,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub source_event_id: Option<String>,
    #[serde(default)]
    pub due_hint: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateOpenLoopInput {
    pub title: Option<String>,
    pub status: Option<String>,
    pub due_hint: Option<String>,
}

/// Daily narrative summary generated via LLM or deterministic extractive fallback.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DailyDigest {
    pub date: String,
    pub summary_md: String,
    pub projects: Vec<String>,
    pub highlights: Vec<String>,
    pub generated_by: String,
    pub created_at_ms: i64,
}

/// Tracking row for watched local markdown/text files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchedFileRecord {
    pub path: String,
    pub sha256: String,
    pub modified_ms: i64,
    pub last_event_id: Option<String>,
}

/// Aggregate counters and storage metrics for the local memory database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryStatus {
    pub event_count: u64,
    pub chunk_count: u64,
    pub embedding_count: u64,
    pub fact_count: u64,
    pub open_loop_count: u64,
    pub digest_count: u64,
    pub watched_file_count: u64,
    pub db_size_bytes: u64,
    pub oldest_event_ms: Option<i64>,
    pub newest_event_ms: Option<i64>,
}

/// Privacy purge granularity.
/// - `LastHour`: deletes context events (and their chunks/embeddings) from the last 60 minutes.
/// - `RawEvents`: deletes raw capture events (`source IN ('screen', 'audio')`) while preserving
///   manual/chat/file notes, durable `memory_facts`, `open_loops`, and `daily_digests`.
/// - `All`: wipes all tables completely.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PurgeScope {
    LastHour,
    RawEvents,
    All,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PurgeReport {
    pub scope: PurgeScope,
    pub events_deleted: u64,
    pub chunks_deleted: u64,
    pub facts_deleted: u64,
    pub loops_deleted: u64,
    pub digests_deleted: u64,
}

/// Thread-safe SQLite-backed store for UnifyMem Global Memory.
pub struct MemoryStore {
    conn: Mutex<Connection>,
    db_path: Option<PathBuf>,
}

impl MemoryStore {
    /// Opens (or creates) a SQLite database at `path` with WAL mode and foreign keys enabled.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, MemoryError> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let conn = Connection::open(&path)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA recursive_triggers = ON;
             PRAGMA busy_timeout = 5000;",
        )?;
        let store = Self {
            conn: Mutex::new(conn),
            db_path: Some(path),
        };
        store.init_schema()?;
        Ok(store)
    }

    /// Opens an isolated in-memory SQLite database (ideal for unit tests and ephemeral MCP runs).
    pub fn open_in_memory() -> Result<Self, MemoryError> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA recursive_triggers = ON;",
        )?;
        let store = Self {
            conn: Mutex::new(conn),
            db_path: None,
        };
        store.init_schema()?;
        Ok(store)
    }

    /// Opens `:memory:` if `spec == ":memory:"`, otherwise expands a leading `~` and opens on disk.
    pub fn open_from_path_str(spec: &str) -> Result<Self, MemoryError> {
        let trimmed = spec.trim();
        if trimmed == ":memory:" {
            return Self::open_in_memory();
        }
        let expanded = expand_tilde(trimmed);
        Self::open(expanded)
    }

    pub fn db_path(&self) -> Option<&Path> {
        self.db_path.as_deref()
    }

    pub(crate) fn lock_conn(&self) -> Result<MutexGuard<'_, Connection>, MemoryError> {
        self.conn
            .lock()
            .map_err(|e| MemoryError::Lock(e.to_string()))
    }

    fn init_schema(&self) -> Result<(), MemoryError> {
        let conn = self.lock_conn()?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS context_events (
                id TEXT PRIMARY KEY,
                source TEXT NOT NULL,
                app_name TEXT NOT NULL DEFAULT '',
                window_title TEXT NOT NULL DEFAULT '',
                project_hint TEXT,
                content TEXT NOT NULL,
                content_hash TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_context_events_created
                ON context_events(created_at_ms DESC);
            CREATE INDEX IF NOT EXISTS idx_context_events_source_app
                ON context_events(source, app_name, created_at_ms DESC);

            CREATE TABLE IF NOT EXISTS memory_chunks (
                id TEXT PRIMARY KEY,
                event_id TEXT NOT NULL REFERENCES context_events(id) ON DELETE CASCADE,
                source TEXT NOT NULL,
                content TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_memory_chunks_event
                ON memory_chunks(event_id);
            CREATE INDEX IF NOT EXISTS idx_memory_chunks_created
                ON memory_chunks(created_at_ms DESC);

            CREATE VIRTUAL TABLE IF NOT EXISTS chunks_fts USING fts5(
                chunk_id UNINDEXED,
                source UNINDEXED,
                content,
                tokenize='unicode61'
            );

            CREATE TRIGGER IF NOT EXISTS trg_memory_chunks_ai
            AFTER INSERT ON memory_chunks BEGIN
                INSERT INTO chunks_fts(chunk_id, source, content)
                VALUES (NEW.id, NEW.source, NEW.content);
            END;

            CREATE TRIGGER IF NOT EXISTS trg_memory_chunks_ad
            AFTER DELETE ON memory_chunks BEGIN
                DELETE FROM chunks_fts WHERE chunk_id = OLD.id;
            END;

            CREATE TABLE IF NOT EXISTS chunk_embeddings (
                chunk_id TEXT PRIMARY KEY REFERENCES memory_chunks(id) ON DELETE CASCADE,
                model TEXT NOT NULL,
                dims INTEGER NOT NULL,
                vector BLOB NOT NULL
            );

            CREATE TABLE IF NOT EXISTS memory_facts (
                id TEXT PRIMARY KEY,
                category TEXT NOT NULL,
                content TEXT NOT NULL,
                source_event_id TEXT REFERENCES context_events(id) ON DELETE SET NULL,
                tags_json TEXT NOT NULL DEFAULT '[]',
                pinned INTEGER NOT NULL DEFAULT 0,
                confidence REAL NOT NULL DEFAULT 1.0,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_memory_facts_pinned
                ON memory_facts(pinned DESC, updated_at_ms DESC);

            CREATE TABLE IF NOT EXISTS daily_digests (
                date TEXT PRIMARY KEY,
                summary_md TEXT NOT NULL,
                projects_json TEXT NOT NULL DEFAULT '[]',
                highlights_json TEXT NOT NULL DEFAULT '[]',
                generated_by TEXT NOT NULL DEFAULT 'extractive',
                created_at_ms INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS open_loops (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                status TEXT NOT NULL DEFAULT 'open',
                source_event_id TEXT REFERENCES context_events(id) ON DELETE SET NULL,
                due_hint TEXT,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_open_loops_status
                ON open_loops(status, updated_at_ms DESC);

            CREATE TABLE IF NOT EXISTS watched_files (
                path TEXT PRIMARY KEY,
                sha256 TEXT NOT NULL,
                modified_ms INTEGER NOT NULL,
                last_event_id TEXT REFERENCES context_events(id) ON DELETE SET NULL
            );",
        )?;
        Ok(())
    }

    /// Redacts secrets, checks optional frame similarity deduplication against the latest event
    /// from the same `(source, app_name)`, stores the event, splits it into chunks, and indexes
    /// every chunk in FTS5.
    pub fn ingest_event(&self, input: IngestEventInput) -> Result<IngestOutcome, MemoryError> {
        let source = input.source.trim().to_lowercase();
        if source.is_empty() {
            return Err(MemoryError::InvalidArgument(
                "source must not be empty".to_string(),
            ));
        }

        let content_redacted = redact_secrets(&input.content);
        let title_redacted = redact_secrets(&input.window_title);
        let redaction_count = content_redacted.redaction_count + title_redacted.redaction_count;
        let mut redacted_types = content_redacted.types_found;
        for kind in title_redacted.types_found {
            if !redacted_types.iter().any(|t| t == &kind) {
                redacted_types.push(kind);
            }
        }

        let cleaned_content = content_redacted.text.trim().to_string();
        if cleaned_content.is_empty() {
            return Ok(IngestOutcome {
                deduplicated: true,
                event_id: None,
                chunk_ids: Vec::new(),
                redaction_count,
                redacted_types,
                similarity_with_previous: None,
            });
        }

        let content_hash = sha256_hex(cleaned_content.as_bytes());
        let created_at_ms = input.created_at_ms.unwrap_or_else(now_epoch_ms);
        let app_name = input.app_name.trim().to_string();
        let window_title = title_redacted.text.trim().to_string();
        let project_hint = input
            .project_hint
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty());

        let mut conn = self.lock_conn()?;
        let mut similarity_with_previous = None;

        if let Some(threshold) = input.dedup_threshold {
            if threshold > 0.0 {
                let latest: Option<(String, String, String)> = conn
                    .query_row(
                        "SELECT id, content, content_hash
                         FROM context_events
                         WHERE source = ?1 AND app_name = ?2
                         ORDER BY created_at_ms DESC
                         LIMIT 1",
                        params![&source, &app_name],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                    )
                    .optional()?;

                if let Some((prev_id, prev_content, prev_hash)) = latest {
                    let sim = if prev_hash == content_hash {
                        1.0
                    } else {
                        text_similarity(&prev_content, &cleaned_content)
                    };
                    similarity_with_previous = Some(sim);
                    if sim >= threshold {
                        return Ok(IngestOutcome {
                            deduplicated: true,
                            event_id: Some(prev_id),
                            chunk_ids: Vec::new(),
                            redaction_count,
                            redacted_types,
                            similarity_with_previous,
                        });
                    }
                }
            }
        }

        let event_id = Uuid::new_v4().to_string();
        let chunks = split_into_chunks(&cleaned_content, 900, 120);
        let mut chunk_ids = Vec::with_capacity(chunks.len());

        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO context_events
             (id, source, app_name, window_title, project_hint, content, content_hash, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                &event_id,
                &source,
                &app_name,
                &window_title,
                &project_hint,
                &cleaned_content,
                &content_hash,
                created_at_ms
            ],
        )?;

        for chunk_text in chunks {
            let chunk_id = Uuid::new_v4().to_string();
            tx.execute(
                "INSERT INTO memory_chunks (id, event_id, source, content, created_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![&chunk_id, &event_id, &source, &chunk_text, created_at_ms],
            )?;
            chunk_ids.push(chunk_id);
        }
        tx.commit()?;

        Ok(IngestOutcome {
            deduplicated: false,
            event_id: Some(event_id),
            chunk_ids,
            redaction_count,
            redacted_types,
            similarity_with_previous,
        })
    }

    pub fn get_event(&self, id: &str) -> Result<Option<ContextEvent>, MemoryError> {
        let conn = self.lock_conn()?;
        let row = conn
            .query_row(
                "SELECT id, source, app_name, window_title, project_hint, content, content_hash, created_at_ms
                 FROM context_events WHERE id = ?1",
                params![id],
                row_to_event,
            )
            .optional()?;
        Ok(row)
    }

    /// Lists events newest-first, optionally filtered by `date` (`YYYY-MM-DD`), `source`, and `app` substring.
    pub fn list_timeline(
        &self,
        date: Option<&str>,
        source: Option<&str>,
        app: Option<&str>,
        limit: usize,
    ) -> Result<Vec<ContextEvent>, MemoryError> {
        let limit = limit.clamp(1, 500) as i64;
        let bounds = match date.map(str::trim).filter(|s| !s.is_empty()) {
            Some(d) => Some(day_bounds_ms(d)?),
            None => None,
        };
        let source_filter = source
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"))
            .map(str::to_lowercase);
        let app_filter = app
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|a| format!("%{}%", a.to_lowercase()));

        let conn = self.lock_conn()?;
        let mut sql = String::from(
            "SELECT id, source, app_name, window_title, project_hint, content, content_hash, created_at_ms
             FROM context_events WHERE 1=1",
        );
        let mut values: Vec<rusqlite::types::Value> = Vec::new();

        if let Some((start_ms, end_ms)) = bounds {
            sql.push_str(" AND created_at_ms >= ? AND created_at_ms < ?");
            values.push(start_ms.into());
            values.push(end_ms.into());
        }
        if let Some(src) = source_filter {
            sql.push_str(" AND source = ?");
            values.push(src.into());
        }
        if let Some(app_like) = app_filter {
            sql.push_str(" AND (LOWER(app_name) LIKE ? OR LOWER(window_title) LIKE ?)");
            values.push(app_like.clone().into());
            values.push(app_like.into());
        }
        sql.push_str(" ORDER BY created_at_ms DESC LIMIT ?");
        values.push(limit.into());

        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(values), row_to_event)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Lists events created at or after `since_ms`, newest first.
    pub fn list_recent_events(
        &self,
        since_ms: i64,
        limit: usize,
    ) -> Result<Vec<ContextEvent>, MemoryError> {
        let limit = limit.clamp(1, 500) as i64;
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, source, app_name, window_title, project_hint, content, content_hash, created_at_ms
             FROM context_events
             WHERE created_at_ms >= ?1
             ORDER BY created_at_ms DESC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![since_ms, limit], row_to_event)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Deletes a context event by ID (cascading to chunks, FTS5, and embeddings).
    pub fn delete_event(&self, id: &str) -> Result<bool, MemoryError> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM chunks_fts WHERE chunk_id IN (SELECT id FROM memory_chunks WHERE event_id = ?1)",
            params![id],
        )?;
        let affected = tx.execute("DELETE FROM context_events WHERE id = ?1", params![id])?;
        tx.commit()?;
        Ok(affected > 0)
    }

    /// Stores (or replaces) a float32 embedding vector for a chunk.
    pub fn store_embedding(
        &self,
        chunk_id: &str,
        model: &str,
        vector: &[f32],
    ) -> Result<(), MemoryError> {
        if vector.is_empty() {
            return Err(MemoryError::InvalidArgument(
                "embedding vector must not be empty".to_string(),
            ));
        }
        let blob = encode_f32_vec(vector);
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO chunk_embeddings (chunk_id, model, dims, vector)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(chunk_id) DO UPDATE SET
               model = excluded.model,
               dims = excluded.dims,
               vector = excluded.vector",
            params![chunk_id, model, vector.len() as i64, blob],
        )?;
        Ok(())
    }

    pub fn get_chunk(&self, chunk_id: &str) -> Result<Option<MemoryChunk>, MemoryError> {
        let conn = self.lock_conn()?;
        let row = conn
            .query_row(
                "SELECT id, event_id, source, content, created_at_ms
                 FROM memory_chunks WHERE id = ?1",
                params![chunk_id],
                |row| {
                    Ok(MemoryChunk {
                        id: row.get(0)?,
                        event_id: row.get(1)?,
                        source: row.get(2)?,
                        content: row.get(3)?,
                        created_at_ms: row.get(4)?,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    pub fn list_chunks_without_embeddings(
        &self,
        limit: usize,
    ) -> Result<Vec<MemoryChunk>, MemoryError> {
        let limit = limit.clamp(1, 500) as i64;
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT c.id, c.event_id, c.source, c.content, c.created_at_ms
             FROM memory_chunks c
             LEFT JOIN chunk_embeddings e ON e.chunk_id = c.id
             WHERE e.chunk_id IS NULL
             ORDER BY c.created_at_ms DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit], |row| {
            Ok(MemoryChunk {
                id: row.get(0)?,
                event_id: row.get(1)?,
                source: row.get(2)?,
                content: row.get(3)?,
                created_at_ms: row.get(4)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Adds a durable memory fact (redacting secrets first).
    pub fn add_fact(&self, input: NewFactInput) -> Result<MemoryFact, MemoryError> {
        let redacted = redact_secrets(&input.content);
        let content = redacted.text.trim().to_string();
        if content.is_empty() {
            return Err(MemoryError::InvalidArgument(
                "fact content must not be empty".to_string(),
            ));
        }
        let category = if input.category.trim().is_empty() {
            "note".to_string()
        } else {
            input.category.trim().to_lowercase()
        };
        let now = now_epoch_ms();
        let id = Uuid::new_v4().to_string();
        let tags: Vec<String> = input
            .tags
            .into_iter()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect();
        let tags_json = serde_json::to_string(&tags)?;
        let confidence = input.confidence.unwrap_or(1.0).clamp(0.0, 1.0);

        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO memory_facts
             (id, category, content, source_event_id, tags_json, pinned, confidence, created_at_ms, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                &id,
                &category,
                &content,
                &input.source_event_id,
                &tags_json,
                if input.pinned { 1i64 } else { 0i64 },
                confidence as f64,
                now,
                now
            ],
        )?;

        Ok(MemoryFact {
            id,
            category,
            content,
            source_event_id: input.source_event_id,
            tags,
            pinned: input.pinned,
            confidence,
            created_at_ms: now,
            updated_at_ms: now,
        })
    }

    pub fn list_facts(
        &self,
        category: Option<&str>,
        pinned_only: bool,
        limit: usize,
    ) -> Result<Vec<MemoryFact>, MemoryError> {
        let limit = limit.clamp(1, 500) as i64;
        let conn = self.lock_conn()?;
        let mut sql = String::from(
            "SELECT id, category, content, source_event_id, tags_json, pinned, confidence, created_at_ms, updated_at_ms
             FROM memory_facts WHERE 1=1",
        );
        let mut values: Vec<rusqlite::types::Value> = Vec::new();
        if let Some(cat) = category.map(str::trim).filter(|s| !s.is_empty()) {
            sql.push_str(" AND category = ?");
            values.push(cat.to_lowercase().into());
        }
        if pinned_only {
            sql.push_str(" AND pinned = 1");
        }
        sql.push_str(" ORDER BY pinned DESC, updated_at_ms DESC LIMIT ?");
        values.push(limit.into());

        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(values), row_to_fact)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn update_fact(
        &self,
        id: &str,
        patch: UpdateFactInput,
    ) -> Result<Option<MemoryFact>, MemoryError> {
        let conn = self.lock_conn()?;
        let existing = conn
            .query_row(
                "SELECT id, category, content, source_event_id, tags_json, pinned, confidence, created_at_ms, updated_at_ms
                 FROM memory_facts WHERE id = ?1",
                params![id],
                row_to_fact,
            )
            .optional()?;
        let Some(mut fact) = existing else {
            return Ok(None);
        };

        if let Some(cat) = patch.category {
            let trimmed = cat.trim();
            if !trimmed.is_empty() {
                fact.category = trimmed.to_lowercase();
            }
        }
        if let Some(content) = patch.content {
            let redacted = redact_secrets(&content).text.trim().to_string();
            if !redacted.is_empty() {
                fact.content = redacted;
            }
        }
        if let Some(tags) = patch.tags {
            fact.tags = tags
                .into_iter()
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect();
        }
        if let Some(pinned) = patch.pinned {
            fact.pinned = pinned;
        }
        if let Some(conf) = patch.confidence {
            fact.confidence = conf.clamp(0.0, 1.0);
        }
        fact.updated_at_ms = now_epoch_ms();
        let tags_json = serde_json::to_string(&fact.tags)?;

        conn.execute(
            "UPDATE memory_facts
             SET category = ?2, content = ?3, tags_json = ?4, pinned = ?5, confidence = ?6, updated_at_ms = ?7
             WHERE id = ?1",
            params![
                &fact.id,
                &fact.category,
                &fact.content,
                &tags_json,
                if fact.pinned { 1i64 } else { 0i64 },
                fact.confidence as f64,
                fact.updated_at_ms
            ],
        )?;
        Ok(Some(fact))
    }

    pub fn delete_fact(&self, id: &str) -> Result<bool, MemoryError> {
        let conn = self.lock_conn()?;
        let affected = conn.execute("DELETE FROM memory_facts WHERE id = ?1", params![id])?;
        Ok(affected > 0)
    }

    /// Creates a new open loop (redacting secrets in title).
    pub fn add_open_loop(&self, input: NewOpenLoopInput) -> Result<OpenLoop, MemoryError> {
        let title = redact_secrets(&input.title).text.trim().to_string();
        if title.is_empty() {
            return Err(MemoryError::InvalidArgument(
                "open loop title must not be empty".to_string(),
            ));
        }
        let status = normalize_loop_status(input.status.as_deref().unwrap_or("open"))?;
        let now = now_epoch_ms();
        let id = Uuid::new_v4().to_string();
        let due_hint = input
            .due_hint
            .map(|d| d.trim().to_string())
            .filter(|d| !d.is_empty());

        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO open_loops (id, title, status, source_event_id, due_hint, created_at_ms, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                &id,
                &title,
                &status,
                &input.source_event_id,
                &due_hint,
                now,
                now
            ],
        )?;

        Ok(OpenLoop {
            id,
            title,
            status,
            source_event_id: input.source_event_id,
            due_hint,
            created_at_ms: now,
            updated_at_ms: now,
        })
    }

    pub fn list_open_loops(
        &self,
        status: Option<&str>,
        limit: usize,
    ) -> Result<Vec<OpenLoop>, MemoryError> {
        let limit = limit.clamp(1, 500) as i64;
        let conn = self.lock_conn()?;
        let mut sql = String::from(
            "SELECT id, title, status, source_event_id, due_hint, created_at_ms, updated_at_ms
             FROM open_loops WHERE 1=1",
        );
        let mut values: Vec<rusqlite::types::Value> = Vec::new();
        if let Some(st) = status
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"))
        {
            sql.push_str(" AND status = ?");
            values.push(st.to_lowercase().into());
        }
        sql.push_str(" ORDER BY CASE status WHEN 'open' THEN 0 WHEN 'done' THEN 1 ELSE 2 END, updated_at_ms DESC LIMIT ?");
        values.push(limit.into());

        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(values), row_to_loop)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn update_open_loop(
        &self,
        id: &str,
        patch: UpdateOpenLoopInput,
    ) -> Result<Option<OpenLoop>, MemoryError> {
        let conn = self.lock_conn()?;
        let existing = conn
            .query_row(
                "SELECT id, title, status, source_event_id, due_hint, created_at_ms, updated_at_ms
                 FROM open_loops WHERE id = ?1",
                params![id],
                row_to_loop,
            )
            .optional()?;
        let Some(mut item) = existing else {
            return Ok(None);
        };

        if let Some(title) = patch.title {
            let redacted = redact_secrets(&title).text.trim().to_string();
            if !redacted.is_empty() {
                item.title = redacted;
            }
        }
        if let Some(status) = patch.status {
            item.status = normalize_loop_status(&status)?;
        }
        if let Some(due) = patch.due_hint {
            let trimmed = due.trim().to_string();
            item.due_hint = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            };
        }
        item.updated_at_ms = now_epoch_ms();

        conn.execute(
            "UPDATE open_loops SET title = ?2, status = ?3, due_hint = ?4, updated_at_ms = ?5 WHERE id = ?1",
            params![
                &item.id,
                &item.title,
                &item.status,
                &item.due_hint,
                item.updated_at_ms
            ],
        )?;
        Ok(Some(item))
    }

    pub fn delete_open_loop(&self, id: &str) -> Result<bool, MemoryError> {
        let conn = self.lock_conn()?;
        let affected = conn.execute("DELETE FROM open_loops WHERE id = ?1", params![id])?;
        Ok(affected > 0)
    }

    pub fn upsert_daily_digest(&self, digest: &DailyDigest) -> Result<(), MemoryError> {
        let projects_json = serde_json::to_string(&digest.projects)?;
        let highlights_json = serde_json::to_string(&digest.highlights)?;
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO daily_digests (date, summary_md, projects_json, highlights_json, generated_by, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(date) DO UPDATE SET
               summary_md = excluded.summary_md,
               projects_json = excluded.projects_json,
               highlights_json = excluded.highlights_json,
               generated_by = excluded.generated_by,
               created_at_ms = excluded.created_at_ms",
            params![
                &digest.date,
                &digest.summary_md,
                &projects_json,
                &highlights_json,
                &digest.generated_by,
                digest.created_at_ms
            ],
        )?;
        Ok(())
    }

    pub fn get_daily_digest(&self, date: &str) -> Result<Option<DailyDigest>, MemoryError> {
        let conn = self.lock_conn()?;
        let row = conn
            .query_row(
                "SELECT date, summary_md, projects_json, highlights_json, generated_by, created_at_ms
                 FROM daily_digests WHERE date = ?1",
                params![date],
                row_to_digest,
            )
            .optional()?;
        Ok(row)
    }

    pub fn list_daily_digests(&self, limit: usize) -> Result<Vec<DailyDigest>, MemoryError> {
        let limit = limit.clamp(1, 365) as i64;
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT date, summary_md, projects_json, highlights_json, generated_by, created_at_ms
             FROM daily_digests
             ORDER BY date DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit], row_to_digest)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_watched_file(&self, path: &str) -> Result<Option<WatchedFileRecord>, MemoryError> {
        let conn = self.lock_conn()?;
        let row = conn
            .query_row(
                "SELECT path, sha256, modified_ms, last_event_id FROM watched_files WHERE path = ?1",
                params![path],
                |row| {
                    Ok(WatchedFileRecord {
                        path: row.get(0)?,
                        sha256: row.get(1)?,
                        modified_ms: row.get(2)?,
                        last_event_id: row.get(3)?,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    pub fn upsert_watched_file(&self, record: &WatchedFileRecord) -> Result<(), MemoryError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO watched_files (path, sha256, modified_ms, last_event_id)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(path) DO UPDATE SET
               sha256 = excluded.sha256,
               modified_ms = excluded.modified_ms,
               last_event_id = excluded.last_event_id",
            params![
                &record.path,
                &record.sha256,
                record.modified_ms,
                &record.last_event_id
            ],
        )?;
        Ok(())
    }

    pub fn list_watched_files(&self) -> Result<Vec<WatchedFileRecord>, MemoryError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT path, sha256, modified_ms, last_event_id FROM watched_files ORDER BY path ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(WatchedFileRecord {
                path: row.get(0)?,
                sha256: row.get(1)?,
                modified_ms: row.get(2)?,
                last_event_id: row.get(3)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Returns aggregate counts and database size metrics.
    pub fn status(&self) -> Result<MemoryStatus, MemoryError> {
        let conn = self.lock_conn()?;
        let event_count: i64 =
            conn.query_row("SELECT COUNT(*) FROM context_events", [], |r| r.get(0))?;
        let chunk_count: i64 =
            conn.query_row("SELECT COUNT(*) FROM memory_chunks", [], |r| r.get(0))?;
        let embedding_count: i64 =
            conn.query_row("SELECT COUNT(*) FROM chunk_embeddings", [], |r| r.get(0))?;
        let fact_count: i64 =
            conn.query_row("SELECT COUNT(*) FROM memory_facts", [], |r| r.get(0))?;
        let open_loop_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM open_loops WHERE status = 'open'",
            [],
            |r| r.get(0),
        )?;
        let digest_count: i64 =
            conn.query_row("SELECT COUNT(*) FROM daily_digests", [], |r| r.get(0))?;
        let watched_file_count: i64 =
            conn.query_row("SELECT COUNT(*) FROM watched_files", [], |r| r.get(0))?;
        let (oldest_event_ms, newest_event_ms): (Option<i64>, Option<i64>) = conn.query_row(
            "SELECT MIN(created_at_ms), MAX(created_at_ms) FROM context_events",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;

        let page_count: i64 = conn.query_row("PRAGMA page_count", [], |r| r.get(0))?;
        let page_size: i64 = conn.query_row("PRAGMA page_size", [], |r| r.get(0))?;
        let pragma_bytes = (page_count.max(0) as u64).saturating_mul(page_size.max(0) as u64);
        let db_size_bytes = self
            .db_path
            .as_deref()
            .and_then(|p| fs::metadata(p).ok().map(|m| m.len()))
            .unwrap_or(pragma_bytes)
            .max(pragma_bytes);

        Ok(MemoryStatus {
            event_count: event_count.max(0) as u64,
            chunk_count: chunk_count.max(0) as u64,
            embedding_count: embedding_count.max(0) as u64,
            fact_count: fact_count.max(0) as u64,
            open_loop_count: open_loop_count.max(0) as u64,
            digest_count: digest_count.max(0) as u64,
            watched_file_count: watched_file_count.max(0) as u64,
            db_size_bytes,
            oldest_event_ms,
            newest_event_ms,
        })
    }

    /// Purges memory records according to `scope`.
    pub fn purge(&self, scope: PurgeScope) -> Result<PurgeReport, MemoryError> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;

        let report = match scope {
            PurgeScope::LastHour => {
                let cutoff = now_epoch_ms() - 3_600_000;
                let chunks_deleted: i64 = tx.query_row(
                    "SELECT COUNT(*) FROM memory_chunks WHERE event_id IN (SELECT id FROM context_events WHERE created_at_ms >= ?1)",
                    params![cutoff],
                    |r| r.get(0),
                )?;
                tx.execute(
                    "DELETE FROM chunks_fts WHERE chunk_id IN (
                        SELECT id FROM memory_chunks WHERE event_id IN (
                            SELECT id FROM context_events WHERE created_at_ms >= ?1
                        )
                    )",
                    params![cutoff],
                )?;
                let events_deleted = tx.execute(
                    "DELETE FROM context_events WHERE created_at_ms >= ?1",
                    params![cutoff],
                )?;
                PurgeReport {
                    scope,
                    events_deleted: events_deleted as u64,
                    chunks_deleted: chunks_deleted.max(0) as u64,
                    facts_deleted: 0,
                    loops_deleted: 0,
                    digests_deleted: 0,
                }
            }
            PurgeScope::RawEvents => {
                let chunks_deleted: i64 = tx.query_row(
                    "SELECT COUNT(*) FROM memory_chunks WHERE event_id IN (
                        SELECT id FROM context_events WHERE source IN ('screen', 'audio')
                    )",
                    [],
                    |r| r.get(0),
                )?;
                tx.execute(
                    "DELETE FROM chunks_fts WHERE chunk_id IN (
                        SELECT id FROM memory_chunks WHERE event_id IN (
                            SELECT id FROM context_events WHERE source IN ('screen', 'audio')
                        )
                    )",
                    [],
                )?;
                let events_deleted = tx.execute(
                    "DELETE FROM context_events WHERE source IN ('screen', 'audio')",
                    [],
                )?;
                PurgeReport {
                    scope,
                    events_deleted: events_deleted as u64,
                    chunks_deleted: chunks_deleted.max(0) as u64,
                    facts_deleted: 0,
                    loops_deleted: 0,
                    digests_deleted: 0,
                }
            }
            PurgeScope::All => {
                let chunks_deleted: i64 =
                    tx.query_row("SELECT COUNT(*) FROM memory_chunks", [], |r| r.get(0))?;
                tx.execute("DELETE FROM chunks_fts", [])?;
                tx.execute("DELETE FROM chunk_embeddings", [])?;
                tx.execute("DELETE FROM watched_files", [])?;
                let facts_deleted = tx.execute("DELETE FROM memory_facts", [])?;
                let loops_deleted = tx.execute("DELETE FROM open_loops", [])?;
                let digests_deleted = tx.execute("DELETE FROM daily_digests", [])?;
                let events_deleted = tx.execute("DELETE FROM context_events", [])?;
                PurgeReport {
                    scope,
                    events_deleted: events_deleted as u64,
                    chunks_deleted: chunks_deleted.max(0) as u64,
                    facts_deleted: facts_deleted as u64,
                    loops_deleted: loops_deleted as u64,
                    digests_deleted: digests_deleted as u64,
                }
            }
        };

        tx.commit()?;
        Ok(report)
    }

    /// Removes expired raw capture events (`source IN ('screen', 'audio')`) older than
    /// `retention_days`, while preserving durable `memory_facts`, `open_loops`, `daily_digests`,
    /// and non-raw events (`manual`, `chat`, `file`).
    pub fn prune_expired_raw_events(&self, retention_days: u32) -> Result<u64, MemoryError> {
        let cutoff = now_epoch_ms() - (retention_days as i64) * 86_400_000;
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM chunks_fts WHERE chunk_id IN (
                SELECT id FROM memory_chunks WHERE event_id IN (
                    SELECT id FROM context_events
                    WHERE source IN ('screen', 'audio') AND created_at_ms < ?1
                )
            )",
            params![cutoff],
        )?;
        let deleted = tx.execute(
            "DELETE FROM context_events
             WHERE source IN ('screen', 'audio') AND created_at_ms < ?1",
            params![cutoff],
        )?;
        tx.commit()?;
        Ok(deleted as u64)
    }
}

pub fn now_epoch_ms() -> i64 {
    Utc::now().timestamp_millis()
}

pub fn today_date_string() -> String {
    Local::now().format("%Y-%m-%d").to_string()
}

/// Returns `[start_ms, end_ms)` in Unix milliseconds for a local calendar date `YYYY-MM-DD`.
pub fn day_bounds_ms(date: &str) -> Result<(i64, i64), MemoryError> {
    let parsed = NaiveDate::parse_from_str(date.trim(), "%Y-%m-%d").map_err(|_| {
        MemoryError::InvalidArgument(format!("invalid date '{date}', expected YYYY-MM-DD"))
    })?;
    let next_day = parsed + Duration::days(1);
    let start_naive = parsed.and_hms_opt(0, 0, 0).expect("valid midnight");
    let end_naive = next_day.and_hms_opt(0, 0, 0).expect("valid midnight");

    let start_ms = Local
        .from_local_datetime(&start_naive)
        .earliest()
        .map(|dt| dt.timestamp_millis())
        .unwrap_or_else(|| Utc.from_utc_datetime(&start_naive).timestamp_millis());
    let end_ms = Local
        .from_local_datetime(&end_naive)
        .earliest()
        .map(|dt| dt.timestamp_millis())
        .unwrap_or_else(|| Utc.from_utc_datetime(&end_naive).timestamp_millis());

    Ok((start_ms, end_ms))
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub(crate) fn encode_f32_vec(v: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(v.len() * 4);
    for &f in v {
        bytes.extend_from_slice(&f.to_le_bytes());
    }
    bytes
}

pub(crate) fn decode_f32_vec(bytes: &[u8]) -> Vec<f32> {
    bytes
        .chunks_exact(4)
        .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .collect()
}

pub(crate) fn expand_tilde(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    } else if path == "~" {
        if let Some(home) = dirs::home_dir() {
            return home;
        }
    }
    PathBuf::from(path)
}

fn normalize_loop_status(status: &str) -> Result<String, MemoryError> {
    match status.trim().to_lowercase().as_str() {
        "open" => Ok("open".to_string()),
        "done" => Ok("done".to_string()),
        "dismissed" => Ok("dismissed".to_string()),
        other => Err(MemoryError::InvalidArgument(format!(
            "invalid open_loop status '{other}' (expected open|done|dismissed)"
        ))),
    }
}

fn split_into_chunks(text: &str, max_chars: usize, overlap_chars: usize) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        return vec![text.to_string()];
    }
    let step = max_chars.saturating_sub(overlap_chars).max(1);
    let mut chunks = Vec::new();
    let mut start = 0usize;
    while start < chars.len() {
        let mut end = (start + max_chars).min(chars.len());
        // Try to align on a newline or space near the end of the window
        if end < chars.len() {
            let search_floor = start + (max_chars / 2);
            if let Some(pos) = (search_floor..end)
                .rev()
                .find(|&i| chars[i] == '\n' || chars[i] == ' ')
            {
                end = pos;
            }
        }
        let chunk: String = chars[start..end].iter().collect();
        let trimmed = chunk.trim();
        if !trimmed.is_empty() {
            chunks.push(trimmed.to_string());
        }
        if end >= chars.len() {
            break;
        }
        start = start.saturating_add(step).min(end);
        if start == 0 {
            break;
        }
    }
    if chunks.is_empty() {
        chunks.push(text.to_string());
    }
    chunks
}

fn row_to_event(row: &rusqlite::Row<'_>) -> rusqlite::Result<ContextEvent> {
    Ok(ContextEvent {
        id: row.get(0)?,
        source: row.get(1)?,
        app_name: row.get(2)?,
        window_title: row.get(3)?,
        project_hint: row.get(4)?,
        content: row.get(5)?,
        content_hash: row.get(6)?,
        created_at_ms: row.get(7)?,
    })
}

fn row_to_fact(row: &rusqlite::Row<'_>) -> rusqlite::Result<MemoryFact> {
    let tags_json: String = row.get(4)?;
    let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();
    let pinned_int: i64 = row.get(5)?;
    let confidence: f64 = row.get(6)?;
    Ok(MemoryFact {
        id: row.get(0)?,
        category: row.get(1)?,
        content: row.get(2)?,
        source_event_id: row.get(3)?,
        tags,
        pinned: pinned_int != 0,
        confidence: confidence as f32,
        created_at_ms: row.get(7)?,
        updated_at_ms: row.get(8)?,
    })
}

fn row_to_loop(row: &rusqlite::Row<'_>) -> rusqlite::Result<OpenLoop> {
    Ok(OpenLoop {
        id: row.get(0)?,
        title: row.get(1)?,
        status: row.get(2)?,
        source_event_id: row.get(3)?,
        due_hint: row.get(4)?,
        created_at_ms: row.get(5)?,
        updated_at_ms: row.get(6)?,
    })
}

fn row_to_digest(row: &rusqlite::Row<'_>) -> rusqlite::Result<DailyDigest> {
    let projects_json: String = row.get(2)?;
    let highlights_json: String = row.get(3)?;
    Ok(DailyDigest {
        date: row.get(0)?,
        summary_md: row.get(1)?,
        projects: serde_json::from_str(&projects_json).unwrap_or_default(),
        highlights: serde_json::from_str(&highlights_json).unwrap_or_default(),
        generated_by: row.get(4)?,
        created_at_ms: row.get(5)?,
    })
}
