use crate::db::{decode_f32_vec, now_epoch_ms, MemoryStore};
use crate::error::MemoryError;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

fn default_search_limit() -> usize {
    10
}

/// Parameters for hybrid lexical (FTS5 BM25) + vector cosine + recency search.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HybridSearchQuery {
    pub query: String,
    #[serde(default)]
    pub sources: Vec<String>,
    #[serde(default)]
    pub since_ms: Option<i64>,
    #[serde(default = "default_search_limit")]
    pub limit: usize,
}

impl Default for HybridSearchQuery {
    fn default() -> Self {
        Self {
            query: String::new(),
            sources: Vec::new(),
            since_ms: None,
            limit: default_search_limit(),
        }
    }
}

/// A ranked chunk hit returned by [`hybrid_search`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchHit {
    pub chunk_id: String,
    pub event_id: String,
    pub source: String,
    pub app_name: String,
    pub window_title: String,
    pub content: String,
    pub score: f32,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone)]
struct Candidate {
    chunk_id: String,
    event_id: String,
    source: String,
    app_name: String,
    window_title: String,
    content: String,
    created_at_ms: i64,
    lexical_score: f32,
    vector_score: f32,
}

/// Computes cosine similarity in `-1.0..=1.0` (returns `0.0` on empty/mismatched/zero vectors).
pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let mut dot = 0.0f64;
    let mut norm_a = 0.0f64;
    let mut norm_b = 0.0f64;
    for (&x, &y) in a.iter().zip(b.iter()) {
        let xf = x as f64;
        let yf = y as f64;
        dot += xf * yf;
        norm_a += xf * xf;
        norm_b += yf * yf;
    }
    let denom = norm_a.sqrt() * norm_b.sqrt();
    if denom <= f64::EPSILON {
        return 0.0;
    }
    (dot / denom).clamp(-1.0, 1.0) as f32
}

/// Runs hybrid search combining SQLite FTS5 BM25, optional embedding cosine similarity,
/// and exponential recency decay. Works cleanly with pure FTS5 when `query_embedding` is `None`.
pub fn hybrid_search(
    store: &MemoryStore,
    query: &HybridSearchQuery,
    query_embedding: Option<&[f32]>,
) -> Result<Vec<SearchHit>, MemoryError> {
    let limit = if query.limit == 0 {
        default_search_limit()
    } else {
        query.limit.clamp(1, 200)
    };
    let candidate_cap = (limit * 6).clamp(30, 400) as i64;
    let now_ms = now_epoch_ms();

    let sources: Vec<String> = query
        .sources
        .iter()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty() && s != "all")
        .collect();

    let trimmed_q = query.query.trim();
    let tokens = extract_query_tokens(trimmed_q);
    let q_emb = query_embedding.filter(|v| !v.is_empty());

    let conn = store.lock_conn()?;
    let mut candidates: HashMap<String, Candidate> = HashMap::new();

    // 1. If query is blank and no embedding is given, return most recent chunks.
    if trimmed_q.is_empty() && q_emb.is_none() {
        let mut sql = String::from(
            "SELECT c.id, c.event_id, c.source, e.app_name, e.window_title, c.content, c.created_at_ms
             FROM memory_chunks c
             JOIN context_events e ON e.id = c.event_id
             WHERE 1=1",
        );
        let mut values: Vec<rusqlite::types::Value> = Vec::new();
        append_filters(&mut sql, &mut values, &sources, query.since_ms);
        sql.push_str(" ORDER BY c.created_at_ms DESC LIMIT ?");
        values.push((limit as i64).into());

        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(values), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, i64>(6)?,
            ))
        })?;
        let mut hits = Vec::new();
        for row in rows {
            let (chunk_id, event_id, source, app_name, window_title, content, created_at_ms) = row?;
            hits.push(SearchHit {
                chunk_id,
                event_id,
                source,
                app_name,
                window_title,
                content,
                score: recency_decay(now_ms, created_at_ms),
                created_at_ms,
            });
        }
        return Ok(hits);
    }

    // 2. FTS5 BM25 lexical search
    if !tokens.is_empty() {
        let fts_expr = tokens
            .iter()
            .map(|t| format!("\"{}\"", t.replace('"', "")))
            .collect::<Vec<_>>()
            .join(" OR ");

        let mut sql = String::from(
            "SELECT c.id, c.event_id, c.source, e.app_name, e.window_title, c.content, c.created_at_ms,
                    bm25(chunks_fts) AS rank
             FROM chunks_fts
             JOIN memory_chunks c ON c.id = chunks_fts.chunk_id
             JOIN context_events e ON e.id = c.event_id
             WHERE chunks_fts MATCH ?",
        );
        let mut values: Vec<rusqlite::types::Value> = vec![fts_expr.into()];
        append_filters(&mut sql, &mut values, &sources, query.since_ms);
        sql.push_str(" ORDER BY rank ASC LIMIT ?");
        values.push(candidate_cap.into());

        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(values), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, i64>(6)?,
                row.get::<_, f64>(7)?,
            ))
        })?;

        for row in rows {
            let (chunk_id, event_id, source, app_name, window_title, content, created_at_ms, rank) =
                row?;
            let raw_bm25 = (-rank).max(0.0) as f32;
            let bm25_norm = 0.25 + 0.75 * (raw_bm25 / (1.0 + raw_bm25));
            let coverage = token_coverage(&content, &tokens);
            let lexical = (0.65 * bm25_norm + 0.35 * coverage).clamp(0.0, 1.0);

            candidates.insert(
                chunk_id.clone(),
                Candidate {
                    chunk_id,
                    event_id,
                    source,
                    app_name,
                    window_title,
                    content,
                    created_at_ms,
                    lexical_score: lexical,
                    vector_score: 0.0,
                },
            );
        }
    }

    // 3. Substring fallback (covers CJK unsegmented phrases & punctuation-heavy queries)
    if !trimmed_q.is_empty() && candidates.len() < limit {
        let like_pattern = format!("%{}%", trimmed_q.to_lowercase());
        let mut sql = String::from(
            "SELECT c.id, c.event_id, c.source, e.app_name, e.window_title, c.content, c.created_at_ms
             FROM memory_chunks c
             JOIN context_events e ON e.id = c.event_id
             WHERE (LOWER(c.content) LIKE ? OR LOWER(e.window_title) LIKE ?)",
        );
        let mut values: Vec<rusqlite::types::Value> =
            vec![like_pattern.clone().into(), like_pattern.into()];
        append_filters(&mut sql, &mut values, &sources, query.since_ms);
        sql.push_str(" ORDER BY c.created_at_ms DESC LIMIT ?");
        values.push(candidate_cap.into());

        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(values), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, i64>(6)?,
            ))
        })?;
        for row in rows {
            let (chunk_id, event_id, source, app_name, window_title, content, created_at_ms) = row?;
            candidates.entry(chunk_id.clone()).or_insert(Candidate {
                chunk_id,
                event_id,
                source,
                app_name,
                window_title,
                content,
                created_at_ms,
                lexical_score: 0.65,
                vector_score: 0.0,
            });
        }
    }

    // 4. Vector cosine similarity over stored chunk_embeddings
    if let Some(query_vec) = q_emb {
        let mut sql = String::from(
            "SELECT c.id, c.event_id, c.source, e.app_name, e.window_title, c.content, c.created_at_ms, emb.vector
             FROM chunk_embeddings emb
             JOIN memory_chunks c ON c.id = emb.chunk_id
             JOIN context_events e ON e.id = c.event_id
             WHERE emb.dims = ?",
        );
        let mut values: Vec<rusqlite::types::Value> = vec![(query_vec.len() as i64).into()];
        append_filters(&mut sql, &mut values, &sources, query.since_ms);

        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(values), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, i64>(6)?,
                row.get::<_, Vec<u8>>(7)?,
            ))
        })?;

        for row in rows {
            let (chunk_id, event_id, source, app_name, window_title, content, created_at_ms, blob) =
                row?;
            let chunk_vec = decode_f32_vec(&blob);
            let sim = cosine_similarity(query_vec, &chunk_vec).max(0.0);
            if let Some(existing) = candidates.get_mut(&chunk_id) {
                existing.vector_score = sim;
            } else if sim > 0.15 {
                candidates.insert(
                    chunk_id.clone(),
                    Candidate {
                        chunk_id,
                        event_id,
                        source,
                        app_name,
                        window_title,
                        content,
                        created_at_ms,
                        lexical_score: 0.0,
                        vector_score: sim,
                    },
                );
            }
        }
    }

    // 5. Fuse lexical + vector + recency decay
    let use_vectors = q_emb.is_some();
    let mut hits: Vec<SearchHit> = candidates
        .into_values()
        .map(|cand| {
            let recency = recency_decay(now_ms, cand.created_at_ms);
            let score = if use_vectors {
                0.45 * cand.lexical_score + 0.45 * cand.vector_score + 0.10 * recency
            } else {
                0.85 * cand.lexical_score + 0.15 * recency
            };
            SearchHit {
                chunk_id: cand.chunk_id,
                event_id: cand.event_id,
                source: cand.source,
                app_name: cand.app_name,
                window_title: cand.window_title,
                content: cand.content,
                score,
                created_at_ms: cand.created_at_ms,
            }
        })
        .collect();

    hits.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| b.created_at_ms.cmp(&a.created_at_ms))
    });
    hits.truncate(limit);
    Ok(hits)
}

fn append_filters(
    sql: &mut String,
    values: &mut Vec<rusqlite::types::Value>,
    sources: &[String],
    since_ms: Option<i64>,
) {
    if !sources.is_empty() {
        let placeholders = vec!["?"; sources.len()].join(", ");
        sql.push_str(&format!(" AND c.source IN ({placeholders})"));
        for src in sources {
            values.push(src.clone().into());
        }
    }
    if let Some(since) = since_ms {
        sql.push_str(" AND c.created_at_ms >= ?");
        values.push(since.into());
    }
}

fn extract_query_tokens(query: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    for ch in query.chars() {
        if ch.is_alphanumeric() || ch == '_' {
            for lc in ch.to_lowercase() {
                current.push(lc);
            }
        } else if !current.is_empty() {
            if !tokens.contains(&current) {
                tokens.push(std::mem::take(&mut current));
            } else {
                current.clear();
            }
        }
    }
    if !current.is_empty() && !tokens.contains(&current) {
        tokens.push(current);
    }
    tokens
}

fn token_coverage(content: &str, tokens: &[String]) -> f32 {
    if tokens.is_empty() {
        return 0.0;
    }
    let lower = content.to_lowercase();
    let matched = tokens.iter().filter(|t| lower.contains(t.as_str())).count();
    matched as f32 / tokens.len() as f32
}

fn recency_decay(now_ms: i64, created_at_ms: i64) -> f32 {
    let age_days = ((now_ms - created_at_ms).max(0) as f32) / 86_400_000.0;
    (-age_days / 14.0).exp().clamp(0.0, 1.0)
}
