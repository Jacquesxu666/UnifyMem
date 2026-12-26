use crate::db::{
    expand_tilde, now_epoch_ms, sha256_hex, IngestEventInput, MemoryStore, WatchedFileRecord,
};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::time::UNIX_EPOCH;

const MAX_WATCH_DEPTH: usize = 5;
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024; // 2 MiB per markdown/text note
const SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    ".next",
    "dist",
    "build",
    ".venv",
    "__pycache__",
];

/// Summary report returned after scanning configured watched folders.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchScanReport {
    pub dirs_scanned: usize,
    pub files_seen: usize,
    pub files_ingested: usize,
    pub files_skipped_unchanged: usize,
    pub files_failed: usize,
    pub errors: Vec<String>,
}

/// Walks configured local folders (depth <= 5, `.md`/`.txt`/`.rst`), skips `.git`/`node_modules`/`target`,
/// hashes each file via SHA256, skips unchanged files recorded in `watched_files`, and ingests
/// new or modified files into `MemoryStore` with secret redaction (`source = "file"`).
pub fn scan_watched_dirs(store: &MemoryStore, dirs: &[String]) -> WatchScanReport {
    let mut report = WatchScanReport::default();

    for raw_dir in dirs {
        let trimmed = raw_dir.trim();
        if trimmed.is_empty() {
            continue;
        }
        let root = expand_tilde(trimmed);
        if !root.exists() {
            report.files_failed += 1;
            report
                .errors
                .push(format!("watched dir not found: {}", root.display()));
            continue;
        }
        if !root.is_dir() {
            report.files_failed += 1;
            report.errors.push(format!(
                "watched path is not a directory: {}",
                root.display()
            ));
            continue;
        }

        report.dirs_scanned += 1;
        let project_hint = root
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_string());
        walk_dir(store, &root, 0, project_hint.as_deref(), &mut report);
    }

    report
}

fn walk_dir(
    store: &MemoryStore,
    dir: &Path,
    depth: usize,
    project_hint: Option<&str>,
    report: &mut WatchScanReport,
) {
    if depth > MAX_WATCH_DEPTH {
        return;
    }

    let entries = match fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(err) => {
            report.files_failed += 1;
            report
                .errors
                .push(format!("failed to read {}: {err}", dir.display()));
            return;
        }
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let file_name = entry.file_name();
        let name_str = file_name.to_string_lossy();

        let Ok(file_type) = entry.file_type() else {
            continue;
        };

        if file_type.is_symlink() {
            continue;
        }

        if file_type.is_dir() {
            if SKIP_DIRS.contains(&name_str.as_ref()) || name_str.starts_with('.') {
                continue;
            }
            walk_dir(store, &path, depth + 1, project_hint, report);
            continue;
        }

        if !file_type.is_file() || !is_supported_text_file(&path) {
            continue;
        }

        report.files_seen += 1;
        if let Err(err) = process_watched_file(store, &path, project_hint, report) {
            report.files_failed += 1;
            report.errors.push(format!("{}: {err}", path.display()));
        }
    }
}

fn process_watched_file(
    store: &MemoryStore,
    path: &Path,
    project_hint: Option<&str>,
    report: &mut WatchScanReport,
) -> Result<(), String> {
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!(
            "file exceeds {} byte limit ({} bytes)",
            MAX_FILE_BYTES,
            meta.len()
        ));
    }

    let raw_bytes = fs::read(path).map_err(|e| e.to_string())?;
    let hash = sha256_hex(&raw_bytes);
    let canonical = fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .to_string();

    if let Some(existing) = store
        .get_watched_file(&canonical)
        .map_err(|e| e.to_string())?
    {
        if existing.sha256 == hash {
            report.files_skipped_unchanged += 1;
            return Ok(());
        }
    }

    let content = String::from_utf8_lossy(&raw_bytes).to_string();
    let modified_ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or_else(now_epoch_ms);

    let file_title = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file")
        .to_string();

    let outcome = store
        .ingest_event(IngestEventInput {
            source: "file".to_string(),
            app_name: "watched_file".to_string(),
            window_title: file_title,
            project_hint: project_hint.map(str::to_string),
            content,
            created_at_ms: Some(modified_ms),
            dedup_threshold: None,
        })
        .map_err(|e| e.to_string())?;

    store
        .upsert_watched_file(&WatchedFileRecord {
            path: canonical,
            sha256: hash,
            modified_ms,
            last_event_id: outcome.event_id,
        })
        .map_err(|e| e.to_string())?;

    report.files_ingested += 1;
    Ok(())
}

fn is_supported_text_file(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(ext.to_lowercase().as_str(), "md" | "txt" | "rst")
}
