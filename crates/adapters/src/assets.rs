use crate::AdapterError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use unifymem_core::EngineKind;

/// Metadata for a discovered on-disk model weight asset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelAsset {
    pub id: String,
    pub name: String,
    pub path: String,
    pub source: String,
    pub format: String,
    pub size_bytes: u64,
    pub modified_epoch_ms: u64,
    pub duplicate_group: Option<String>,
}

/// Aggregated disk model inventory across local caches and engine roots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct AssetInventory {
    pub total_bytes: u64,
    pub total_count: usize,
    pub duplicate_reclaimable_bytes: u64,
    #[serde(default)]
    pub by_source: BTreeMap<String, u64>,
    #[serde(default)]
    pub assets: Vec<ModelAsset>,
}

/// Default read-only model storage roots inspected on macOS.
pub fn default_asset_roots() -> Vec<(String, PathBuf)> {
    let mut roots = Vec::new();
    if let Some(home) = dirs::home_dir() {
        roots.push(("ollama".to_string(), home.join(".ollama").join("models")));
        roots.push((
            "huggingface".to_string(),
            home.join(".cache").join("huggingface").join("hub"),
        ));
        roots.push((
            "lmstudio".to_string(),
            home.join(".lmstudio").join("models"),
        ));
        roots.push(("comfyui".to_string(), home.join("ComfyUI").join("models")));
    }
    roots
}

/// Returns the list of allowed root paths for safe deletion checks.
pub fn allowed_asset_root_paths(extra_dirs: &[String]) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = default_asset_roots().into_iter().map(|(_, p)| p).collect();
    for dir in extra_dirs {
        let p = PathBuf::from(dir);
        if !p.as_os_str().is_empty() {
            paths.push(p);
        }
    }
    paths
}

/// Scans default + extra directories (read-only) for model weights and flags potential duplicates.
pub fn scan_model_assets(extra_dirs: &[String]) -> AssetInventory {
    let mut roots = default_asset_roots();
    for dir in extra_dirs {
        if !dir.trim().is_empty() {
            roots.push(("custom".to_string(), PathBuf::from(dir)));
        }
    }
    scan_roots(&roots)
}

pub fn scan_roots(roots: &[(String, PathBuf)]) -> AssetInventory {
    scan_roots_with_min_dup(roots, 10 * 1024 * 1024)
}

fn scan_roots_with_min_dup(roots: &[(String, PathBuf)], min_dup_bytes: u64) -> AssetInventory {
    let mut assets = Vec::new();

    for (source, root) in roots {
        if !root.exists() || !root.is_dir() {
            continue;
        }
        collect_assets_in_root(source, root, root, 0, &mut assets);
    }

    // Group duplicates by normalized filename stem (only for substantial weights >= min_dup_bytes).
    // For Ollama blobs (`sha256-...`), key on full `asset.id` (full hash) rather than truncated display name
    // so distinct layers never falsely collide.
    let mut name_counts: HashMap<String, Vec<usize>> = HashMap::new();
    for (idx, asset) in assets.iter().enumerate() {
        if asset.size_bytes < min_dup_bytes {
            continue;
        }
        let key = if asset.format == "ollama_blob" {
            asset.id.to_ascii_lowercase()
        } else {
            normalize_asset_key(&asset.name)
        };
        if !key.is_empty() {
            name_counts.entry(key).or_default().push(idx);
        }
    }

    let mut duplicate_reclaimable_bytes = 0u64;
    for (group_key, indices) in name_counts {
        if indices.len() >= 2 {
            let mut sizes: Vec<u64> = indices.iter().map(|&i| assets[i].size_bytes).collect();
            sizes.sort_unstable();
            // Assume keeping the largest copy and reclaiming the rest.
            for size in sizes.iter().take(sizes.len() - 1) {
                duplicate_reclaimable_bytes = duplicate_reclaimable_bytes.saturating_add(*size);
            }
            for &i in &indices {
                assets[i].duplicate_group = Some(group_key.clone());
            }
        }
    }

    assets.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes).then(a.name.cmp(&b.name)));

    let mut total_bytes = 0u64;
    let mut by_source: BTreeMap<String, u64> = BTreeMap::new();
    for asset in &assets {
        total_bytes = total_bytes.saturating_add(asset.size_bytes);
        *by_source.entry(asset.source.clone()).or_insert(0) += asset.size_bytes;
    }

    AssetInventory {
        total_bytes,
        total_count: assets.len(),
        duplicate_reclaimable_bytes,
        by_source,
        assets,
    }
}

fn collect_assets_in_root(
    source: &str,
    _root: &Path,
    dir: &Path,
    depth: usize,
    out: &mut Vec<ModelAsset>,
) {
    if depth > 6 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            let name = entry.file_name().to_string_lossy().to_string();
            // Treat HuggingFace `models--org--name` directories as top-level assets for fast scanning.
            if source == "huggingface" && name.starts_with("models--") {
                let size_bytes = dir_size_bytes(&path, 0);
                let modified_epoch_ms = modified_ms(&meta);
                out.push(ModelAsset {
                    id: format!("{source}:{name}"),
                    name: name.trim_start_matches("models--").replace("--", "/"),
                    path: path.to_string_lossy().to_string(),
                    source: source.to_string(),
                    format: "hf_cache".to_string(),
                    size_bytes,
                    modified_epoch_ms,
                    duplicate_group: None,
                });
                continue;
            }
            collect_assets_in_root(source, _root, &path, depth + 1, out);
            continue;
        }

        if meta.is_file() {
            let file_name = entry.file_name().to_string_lossy().to_string();
            let format = detect_weight_format(&file_name, source);
            let is_weight = if format == "ollama_blob" {
                meta.len() >= 1024 * 1024
            } else {
                format != "other"
                    || (source == "ollama"
                        && path
                            .parent()
                            .and_then(|p| p.file_name())
                            .and_then(|n| n.to_str())
                            == Some("blobs")
                        && meta.len() >= 1024 * 1024)
            };
            if !is_weight {
                continue;
            }

            let size_bytes = meta.len();
            let modified_epoch_ms = modified_ms(&meta);
            let display_name = if source == "ollama" && format == "ollama_blob" {
                format!("ollama-blob-{}", &file_name[..file_name.len().min(16)])
            } else {
                file_name.clone()
            };

            out.push(ModelAsset {
                id: format!("{source}:{file_name}"),
                name: display_name,
                path: path.to_string_lossy().to_string(),
                source: source.to_string(),
                format: format.to_string(),
                size_bytes,
                modified_epoch_ms,
                duplicate_group: None,
            });
        }
    }
}

fn dir_size_bytes(dir: &Path, depth: usize) -> u64 {
    if depth > 6 {
        return 0;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_file() {
            total = total.saturating_add(meta.len());
        } else if meta.is_dir() {
            total = total.saturating_add(dir_size_bytes(&path, depth + 1));
        }
    }
    total
}

fn modified_ms(meta: &fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn detect_weight_format(file_name: &str, source: &str) -> &'static str {
    let lower = file_name.to_ascii_lowercase();
    if lower.ends_with(".gguf") {
        "gguf"
    } else if lower.ends_with(".safetensors") {
        "safetensors"
    } else if lower.ends_with(".bin") || lower.ends_with(".pt") || lower.ends_with(".pth") {
        "bin"
    } else if lower.ends_with(".onnx") {
        "onnx"
    } else if source == "ollama" && lower.starts_with("sha256-") && !lower.ends_with(".json") {
        "ollama_blob"
    } else {
        "other"
    }
}

fn normalize_asset_key(name: &str) -> String {
    name.to_ascii_lowercase()
        .trim_end_matches(".gguf")
        .trim_end_matches(".safetensors")
        .trim_end_matches(".bin")
        .trim_end_matches(".onnx")
        .replace(['_', ' '], "-")
}

/// Safely deletes a model weight file or directory ONLY if its canonical path
/// resides strictly inside one of `allowed_roots`.
/// Returns the number of reclaimed bytes.
pub fn delete_model_asset(path: &Path, allowed_roots: &[PathBuf]) -> Result<u64, AdapterError> {
    if !path.exists() {
        return Err(AdapterError::Http {
            engine: EngineKind::CustomWorker,
            message: format!("asset path does not exist: {}", path.display()),
        });
    }

    let canonical_target = fs::canonicalize(path).map_err(|e| AdapterError::Http {
        engine: EngineKind::CustomWorker,
        message: format!("failed to canonicalize target {}: {e}", path.display()),
    })?;

    let mut inside_allowed = false;
    for root in allowed_roots {
        if !root.exists() {
            continue;
        }
        if let Ok(canonical_root) = fs::canonicalize(root) {
            // Require strictly inside root (never allow deleting the root directory itself).
            if canonical_target.starts_with(&canonical_root) && canonical_target != canonical_root {
                inside_allowed = true;
                break;
            }
        }
    }

    if !inside_allowed {
        return Err(AdapterError::Http {
            engine: EngineKind::CustomWorker,
            message: format!(
                "refusing to delete path outside allowed model roots: {}",
                canonical_target.display()
            ),
        });
    }

    let meta = fs::symlink_metadata(&canonical_target).map_err(|e| AdapterError::Http {
        engine: EngineKind::CustomWorker,
        message: e.to_string(),
    })?;

    let reclaimed = if meta.is_dir() {
        let size = dir_size_bytes(&canonical_target, 0);
        fs::remove_dir_all(&canonical_target).map_err(|e| AdapterError::Http {
            engine: EngineKind::CustomWorker,
            message: format!(
                "failed to delete directory {}: {e}",
                canonical_target.display()
            ),
        })?;
        size
    } else {
        let size = meta.len();
        fs::remove_file(&canonical_target).map_err(|e| AdapterError::Http {
            engine: EngineKind::CustomWorker,
            message: format!("failed to delete file {}: {e}", canonical_target.display()),
        })?;
        size
    };

    Ok(reclaimed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_detects_duplicates_and_safely_deletes() {
        let base =
            std::env::temp_dir().join(format!("unifymem-assets-test-{}", std::process::id()));
        let root_a = base.join("comfyui");
        let root_b = base.join("lmstudio");
        fs::create_dir_all(&root_a).unwrap();
        fs::create_dir_all(&root_b).unwrap();

        let file_a = root_a.join("Qwen3-8B-Q4.gguf");
        let file_b = root_b.join("qwen3_8b_q4.gguf");
        fs::write(&file_a, vec![0u8; 2048]).unwrap();
        fs::write(&file_b, vec![0u8; 1024]).unwrap();

        let inv = scan_roots_with_min_dup(
            &[
                ("comfyui".to_string(), root_a.clone()),
                ("lmstudio".to_string(), root_b.clone()),
            ],
            1,
        );
        assert_eq!(inv.total_count, 2);
        assert_eq!(inv.total_bytes, 3072);
        assert_eq!(inv.duplicate_reclaimable_bytes, 1024);
        assert!(inv.assets.iter().all(|a| a.duplicate_group.is_some()));

        // Safe delete inside allowed root succeeds.
        let freed = delete_model_asset(&file_b, &[root_a.clone(), root_b.clone()]).unwrap();
        assert_eq!(freed, 1024);
        assert!(!file_b.exists());

        // Traversal / outside path MUST be rejected.
        let outside = base.join("outside.gguf");
        fs::write(&outside, vec![0u8; 16]).unwrap();
        let err = delete_model_asset(&outside, &[root_a.clone(), root_b.clone()]);
        assert!(err.is_err());
        assert!(outside.exists());

        // Deleting root itself MUST be rejected.
        assert!(delete_model_asset(&root_a, &[root_a.clone()]).is_err());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn ollama_metadata_json_not_flagged_as_duplicate_blob() {
        let base =
            std::env::temp_dir().join(format!("unifymem-ollama-meta-test-{}", std::process::id()));
        let blobs = base.join("blobs");
        let metadata = base.join("metadata");
        fs::create_dir_all(&blobs).unwrap();
        fs::create_dir_all(&metadata).unwrap();

        let hash = "sha256-72aafefc45be8afad7503211fe0de4c2bc9c6258dd92fa97ecbfe5a7c7cf8e32";
        fs::write(blobs.join(hash), vec![0u8; 2 * 1024 * 1024]).unwrap();
        fs::write(metadata.join(format!("{hash}.json")), vec![b'{'; 9905]).unwrap();

        let inv = scan_roots(&[("ollama".to_string(), base.clone())]);
        assert_eq!(inv.total_count, 1);
        assert_eq!(inv.duplicate_reclaimable_bytes, 0);
        assert!(inv.assets[0].duplicate_group.is_none());

        let _ = fs::remove_dir_all(&base);
    }
}
