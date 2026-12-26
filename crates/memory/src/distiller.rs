use crate::db::{
    day_bounds_ms, now_epoch_ms, today_date_string, ContextEvent, DailyDigest, MemoryStore,
};
use crate::error::MemoryError;
use crate::redactor::redact_secrets;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

/// Concise cross-app Global Context Brief suitable for prompt injection or MCP clients.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlobalBrief {
    pub generated_at_ms: i64,
    pub project_filter: Option<String>,
    pub markdown: String,
    pub fact_count: usize,
    pub open_loop_count: usize,
    pub recent_event_count: usize,
}

/// Builds a redacted, token-budgeted Global Context Brief combining pinned/durable facts,
/// active projects, recent 24h activity highlights, and open loops.
pub fn build_global_brief(
    store: &MemoryStore,
    project_filter: Option<&str>,
    max_chars: usize,
) -> Result<GlobalBrief, MemoryError> {
    let generated_at_ms = now_epoch_ms();
    let filter_norm = project_filter
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let filter_lower = filter_norm.as_deref().map(str::to_lowercase);

    let all_facts = store.list_facts(None, false, 60)?;
    let facts: Vec<_> = match filter_lower.as_deref() {
        Some(needle) => all_facts
            .into_iter()
            .filter(|f| {
                f.pinned
                    || f.content.to_lowercase().contains(needle)
                    || f.category.to_lowercase().contains(needle)
                    || f.tags.iter().any(|t| t.to_lowercase().contains(needle))
            })
            .take(16)
            .collect(),
        None => all_facts.into_iter().take(16).collect(),
    };

    let all_loops = store.list_open_loops(Some("open"), 40)?;
    let open_loops: Vec<_> = match filter_lower.as_deref() {
        Some(needle) => all_loops
            .into_iter()
            .filter(|l| l.title.to_lowercase().contains(needle))
            .take(12)
            .collect(),
        None => all_loops.into_iter().take(12).collect(),
    };

    let since_24h = generated_at_ms - 86_400_000;
    let recent_all = store.list_recent_events(since_24h, 80)?;
    let recent_events: Vec<_> = match filter_lower.as_deref() {
        Some(needle) => recent_all
            .into_iter()
            .filter(|e| event_matches_project(e, needle))
            .take(12)
            .collect(),
        None => recent_all.into_iter().take(12).collect(),
    };

    let active_projects = collect_projects(&recent_events);

    let mut md = String::new();
    match filter_norm.as_deref() {
        Some(proj) => md.push_str(&format!("# UnifyMem Global Context Brief ({proj})\n")),
        None => md.push_str("# UnifyMem Global Context Brief\n"),
    }

    if !facts.is_empty() {
        md.push_str("\n## Key Facts\n");
        for fact in &facts {
            let pin_tag = if fact.pinned { "[pinned] " } else { "" };
            md.push_str(&format!(
                "- {pin_tag}[{}] {}\n",
                fact.category,
                single_line_snippet(&fact.content, 200)
            ));
        }
    }

    if !open_loops.is_empty() {
        md.push_str("\n## Open Loops\n");
        for item in &open_loops {
            match item.due_hint.as_deref() {
                Some(due) => md.push_str(&format!("- [ ] {} (due: {due})\n", item.title)),
                None => md.push_str(&format!("- [ ] {}\n", item.title)),
            }
        }
    }

    if !active_projects.is_empty() {
        md.push_str("\n## Active Projects\n");
        md.push_str(&format!("- {}\n", active_projects.join(", ")));
    }

    if !recent_events.is_empty() {
        md.push_str("\n## Recent Activity (24h)\n");
        for ev in &recent_events {
            let label = if ev.app_name.is_empty() {
                ev.source.clone()
            } else {
                format!("{}/{}", ev.source, ev.app_name)
            };
            let title_part = if ev.window_title.is_empty() {
                String::new()
            } else {
                format!(" ({})", single_line_snippet(&ev.window_title, 48))
            };
            md.push_str(&format!(
                "- [{label}]{title_part}: {}\n",
                single_line_snippet(&ev.content, 160)
            ));
        }
    }

    if facts.is_empty() && open_loops.is_empty() && recent_events.is_empty() {
        md.push_str("\nNo durable facts, open loops, or recent events recorded yet.\n");
    }

    let final_md = if max_chars > 0 {
        truncate_utf8(&md, max_chars)
    } else {
        md
    };

    Ok(GlobalBrief {
        generated_at_ms,
        project_filter: filter_norm,
        markdown: final_md,
        fact_count: facts.len(),
        open_loop_count: open_loops.len(),
        recent_event_count: recent_events.len(),
    })
}

/// Synchronously builds and persists a deterministic extractive daily digest (zero-LLM).
pub fn build_extractive_daily_digest(
    store: &MemoryStore,
    date: &str,
) -> Result<DailyDigest, MemoryError> {
    let target_date = if date.trim().is_empty() {
        today_date_string()
    } else {
        date.trim().to_string()
    };
    let (start_ms, end_ms) = day_bounds_ms(&target_date)?;
    let events = store.list_timeline(Some(&target_date), None, None, 250)?;
    let facts: Vec<_> = store
        .list_facts(None, false, 100)?
        .into_iter()
        .filter(|f| f.created_at_ms >= start_ms && f.created_at_ms < end_ms)
        .collect();
    let open_loops = store.list_open_loops(Some("open"), 20)?;

    let projects = collect_projects(&events);
    let highlights = extract_highlights(&events, 8);
    let summary_md = render_extractive_markdown(
        &target_date,
        &events,
        &projects,
        &highlights,
        &facts
            .iter()
            .map(|f| format!("[{}] {}", f.category, f.content))
            .collect::<Vec<_>>(),
        &open_loops
            .iter()
            .map(|l| l.title.clone())
            .collect::<Vec<_>>(),
    );

    let digest = DailyDigest {
        date: target_date,
        summary_md,
        projects,
        highlights,
        generated_by: "extractive".to_string(),
        created_at_ms: now_epoch_ms(),
    };
    store.upsert_daily_digest(&digest)?;
    Ok(digest)
}

/// Generates and stores a Daily Digest for `date` (`YYYY-MM-DD`).
/// When `llm_endpoint` is `Some((base_url, model, api_key))` and the day has events, attempts
/// `/v1/chat/completions`; falls back cleanly to the deterministic extractive summary if offline
/// or if the LLM request fails.
pub async fn generate_daily_digest(
    store: &MemoryStore,
    date: &str,
    llm_endpoint: Option<(&str, &str, Option<&str>)>,
) -> Result<DailyDigest, MemoryError> {
    let mut digest = build_extractive_daily_digest(store, date)?;

    let Some((base_url, model, api_key)) = llm_endpoint else {
        return Ok(digest);
    };
    if base_url.trim().is_empty() || model.trim().is_empty() {
        return Ok(digest);
    }

    let events = store.list_timeline(Some(&digest.date), None, None, 80)?;
    if events.is_empty() {
        return Ok(digest);
    }

    let mut corpus = String::new();
    for ev in &events {
        let line = format!(
            "- [{} / {}] {}\n",
            ev.source,
            ev.app_name,
            single_line_snippet(&ev.content, 240)
        );
        if corpus.len() + line.len() > 7500 {
            break;
        }
        corpus.push_str(&line);
    }

    let endpoint_url = format!("{}/v1/chat/completions", base_url.trim_end_matches('/'));
    let payload = json!({
        "model": model,
        "temperature": 0.2,
        "max_tokens": 700,
        "messages": [
            {
                "role": "system",
                "content": "You summarize a user's daily local activity into a concise Markdown Daily Digest with sections: Overview, Key Work & Projects, Decisions/Learnings, and Next Steps. Never invent facts not present in the activity log."
            },
            {
                "role": "user",
                "content": format!("Date: {}\n\nActivity log:\n{}", digest.date, corpus)
            }
        ]
    });

    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
    {
        Ok(c) => c,
        Err(err) => {
            tracing::warn!(%err, "failed to build reqwest client for daily digest; using extractive fallback");
            return Ok(digest);
        }
    };

    let mut req = client.post(&endpoint_url).json(&payload);
    if let Some(key) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
        req = req.bearer_auth(key);
    }

    match req.send().await {
        Ok(resp) if resp.status().is_success() => {
            if let Ok(body) = resp.json::<serde_json::Value>().await {
                if let Some(content) = body
                    .pointer("/choices/0/message/content")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let redacted = redact_secrets(content);
                    digest.summary_md = redacted.text;
                    digest.generated_by = format!("llm:{model}");
                    digest.created_at_ms = now_epoch_ms();
                    store.upsert_daily_digest(&digest)?;
                }
            }
        }
        Ok(resp) => {
            tracing::warn!(
                status = %resp.status(),
                url = %endpoint_url,
                "daily digest LLM endpoint returned non-success; kept extractive fallback"
            );
        }
        Err(err) => {
            tracing::warn!(
                %err,
                url = %endpoint_url,
                "daily digest LLM endpoint unreachable; kept extractive fallback"
            );
        }
    }

    Ok(digest)
}

/// Fast zero-LLM heuristic extraction of actionable open loops / TODOs from arbitrary text.
pub fn extract_open_loops_heuristic(text: &str) -> Vec<String> {
    let redacted = redact_secrets(text).text;
    let mut results = Vec::new();
    let mut seen = HashSet::new();

    for raw_line in redacted.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let lower = line.to_lowercase();
        let extracted = if let Some(rest) = line
            .strip_prefix("- [ ] ")
            .or_else(|| line.strip_prefix("* [ ] "))
        {
            Some(rest.trim())
        } else if let Some(rest) = strip_prefix_ci(
            line,
            &[
                "todo:",
                "fixme:",
                "action:",
                "next:",
                "follow up:",
                "followup:",
                "reminder:",
                "待办:",
                "待办：",
                "下一步:",
                "下一步：",
            ],
        ) {
            Some(rest)
        } else if lower.contains("need to ")
            || lower.contains("remember to ")
            || lower.contains("don't forget to ")
            || lower.contains("will follow up")
            || line.contains("记得")
            || line.contains("需要处理")
        {
            Some(line)
        } else {
            None
        };

        if let Some(candidate) = extracted {
            let cleaned = single_line_snippet(candidate, 160);
            if cleaned.len() >= 4 {
                let key = cleaned.to_lowercase();
                if seen.insert(key) {
                    results.push(cleaned);
                    if results.len() >= 10 {
                        break;
                    }
                }
            }
        }
    }

    results
}

/// Fast zero-LLM heuristic extraction of `(category, content)` durable facts from a chat turn.
pub fn extract_facts_heuristic(user_text: &str, assistant_text: &str) -> Vec<(String, String)> {
    let mut results = Vec::new();
    let mut seen = HashSet::new();

    let scan_source = |raw: &str,
                       is_user: bool,
                       results: &mut Vec<(String, String)>,
                       seen: &mut HashSet<String>| {
        let redacted = redact_secrets(raw).text;
        for segment in redacted.split(['\n', '。']) {
            let line = segment.trim();
            if line.len() < 8 {
                continue;
            }
            let lower = line.to_lowercase();

            let category = if is_user
                && (lower.contains("i prefer ")
                    || lower.contains("always use ")
                    || lower.contains("never use ")
                    || lower.contains("my favorite ")
                    || line.contains("我偏好")
                    || line.contains("我习惯")
                    || line.contains("以后都用"))
            {
                Some("preference")
            } else if lower.starts_with("decision:")
                || lower.contains("we decided to ")
                || lower.contains("let's go with ")
                || line.contains("决定采用")
                || line.contains("方案确定")
            {
                Some("decision")
            } else if is_user
                && (lower.contains("my machine ")
                    || lower.contains("my mac ")
                    || lower.contains("my repo is ")
                    || lower.contains("workspace is ")
                    || lower.contains("i am using ")
                    || line.contains("主力机")
                    || line.contains("副机"))
            {
                Some("environment")
            } else if is_user
                && (lower.starts_with("remember that ")
                    || lower.starts_with("remember:")
                    || lower.starts_with("note that ")
                    || line.starts_with("记住"))
            {
                Some("note")
            } else {
                None
            };

            if let Some(cat) = category {
                let cleaned = single_line_snippet(line, 220);
                let key = format!("{cat}:{}", cleaned.to_lowercase());
                if seen.insert(key) {
                    results.push((cat.to_string(), cleaned));
                    if results.len() >= 8 {
                        return;
                    }
                }
            }
        }
    };

    scan_source(user_text, true, &mut results, &mut seen);
    if results.len() < 8 {
        scan_source(assistant_text, false, &mut results, &mut seen);
    }
    results
}

fn event_matches_project(ev: &ContextEvent, needle_lower: &str) -> bool {
    ev.project_hint
        .as_deref()
        .is_some_and(|p| p.to_lowercase().contains(needle_lower))
        || ev.window_title.to_lowercase().contains(needle_lower)
        || ev.content.to_lowercase().contains(needle_lower)
        || ev.app_name.to_lowercase().contains(needle_lower)
}

fn collect_projects(events: &[ContextEvent]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut projects = Vec::new();
    for ev in events {
        if let Some(hint) = ev.project_hint.as_deref() {
            let trimmed = hint.trim();
            if !trimmed.is_empty() && seen.insert(trimmed.to_lowercase()) {
                projects.push(trimmed.to_string());
            }
        }
    }
    projects
}

fn extract_highlights(events: &[ContextEvent], max_items: usize) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut highlights = Vec::new();
    for ev in events {
        let prefix = if ev.app_name.is_empty() {
            ev.source.clone()
        } else {
            format!("{}/{}", ev.source, ev.app_name)
        };
        let snippet = single_line_snippet(&ev.content, 140);
        let entry = format!("[{prefix}] {snippet}");
        let key = snippet.to_lowercase();
        if seen.insert(key) {
            highlights.push(entry);
            if highlights.len() >= max_items {
                break;
            }
        }
    }
    highlights
}

fn render_extractive_markdown(
    date: &str,
    events: &[ContextEvent],
    projects: &[String],
    highlights: &[String],
    facts_today: &[String],
    open_loops: &[String],
) -> String {
    let mut md = format!("# Daily Digest — {date}\n\n");

    if events.is_empty() && facts_today.is_empty() {
        md.push_str("No activity events were recorded on this date.\n");
        if !open_loops.is_empty() {
            md.push_str("\n## Open Loops\n");
            for item in open_loops.iter().take(6) {
                md.push_str(&format!("- [ ] {item}\n"));
            }
        }
        return md;
    }

    let mut by_source: BTreeMap<String, usize> = BTreeMap::new();
    let mut by_app: BTreeMap<String, usize> = BTreeMap::new();
    for ev in events {
        *by_source.entry(ev.source.clone()).or_insert(0) += 1;
        if !ev.app_name.is_empty() {
            *by_app.entry(ev.app_name.clone()).or_insert(0) += 1;
        }
    }

    let source_summary = by_source
        .iter()
        .map(|(k, v)| format!("{k}: {v}"))
        .collect::<Vec<_>>()
        .join(", ");
    md.push_str(&format!(
        "Recorded **{}** context events ({source_summary}).\n",
        events.len()
    ));

    if !by_app.is_empty() {
        let mut apps: Vec<_> = by_app.into_iter().collect();
        apps.sort_by(|a, b| b.1.cmp(&a.1));
        let top_apps = apps
            .into_iter()
            .take(5)
            .map(|(app, cnt)| format!("{app} ({cnt})"))
            .collect::<Vec<_>>()
            .join(", ");
        md.push_str(&format!("Top apps: {top_apps}.\n"));
    }

    if !projects.is_empty() {
        md.push_str("\n## Active Projects\n");
        for p in projects {
            md.push_str(&format!("- {p}\n"));
        }
    }

    if !highlights.is_empty() {
        md.push_str("\n## Activity Highlights\n");
        for h in highlights {
            md.push_str(&format!("- {h}\n"));
        }
    }

    if !facts_today.is_empty() {
        md.push_str("\n## New Durable Facts\n");
        for f in facts_today.iter().take(8) {
            md.push_str(&format!("- {f}\n"));
        }
    }

    if !open_loops.is_empty() {
        md.push_str("\n## Open Loops\n");
        for l in open_loops.iter().take(8) {
            md.push_str(&format!("- [ ] {l}\n"));
        }
    }

    md
}

fn strip_prefix_ci<'a>(line: &'a str, prefixes: &[&str]) -> Option<&'a str> {
    let lower = line.to_lowercase();
    for prefix in prefixes {
        if lower.starts_with(prefix) {
            return Some(line[prefix.len()..].trim());
        }
    }
    None
}

fn single_line_snippet(text: &str, max_chars: usize) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    truncate_utf8(&collapsed, max_chars)
}

fn truncate_utf8(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_string();
    }
    if max_chars <= 3 {
        return s.chars().take(max_chars).collect();
    }
    let mut out: String = s.chars().take(max_chars - 3).collect();
    out.push_str("...");
    out
}
