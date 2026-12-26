use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const DEFAULT_OCR_TIMEOUT: Duration = Duration::from_secs(8);

/// Result of a native macOS Apple Vision OCR screen perception call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScreenCaptureResult {
    pub ok: bool,
    pub permission_granted: bool,
    pub app_name: String,
    pub window_title: String,
    pub idle_secs: f64,
    pub text: String,
    pub error: Option<String>,
}

impl ScreenCaptureResult {
    pub fn error_result(error: impl Into<String>) -> Self {
        Self {
            ok: false,
            permission_granted: false,
            app_name: String::new(),
            window_title: String::new(),
            idle_secs: 0.0,
            text: String::new(),
            error: Some(error.into()),
        }
    }
}

/// Locates the native `unifymem-ocr` helper binary by checking:
/// 1. `UNIFYMEM_OCR_BIN` env var override (if set)
/// 2. Sibling next to the current executable
/// 3. App bundle `Resources/unifymem-ocr` (`../Resources/` or `./Resources/`)
/// 4. `~/.local/bin/unifymem-ocr`
/// 5. Workspace `tools/unifymem-ocr/bin/unifymem-ocr` (cwd or manifest parent)
pub fn find_ocr_helper() -> Option<PathBuf> {
    if let Ok(env_path) = std::env::var("UNIFYMEM_OCR_BIN") {
        let p = PathBuf::from(env_path.trim());
        if is_executable_file(&p) {
            return Some(p);
        }
    }

    let mut candidates: Vec<PathBuf> = Vec::new();

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("unifymem-ocr"));
            candidates.push(dir.join("Resources").join("unifymem-ocr"));
            if let Some(parent) = dir.parent() {
                candidates.push(parent.join("Resources").join("unifymem-ocr"));
            }
        }
    }

    if let Some(home) = std::env::var_os("HOME") {
        candidates.push(
            PathBuf::from(home)
                .join(".local")
                .join("bin")
                .join("unifymem-ocr"),
        );
    }

    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(
            cwd.join("tools")
                .join("unifymem-ocr")
                .join("bin")
                .join("unifymem-ocr"),
        );
    }

    // Dev workspace fallback relative to crates/adapters Cargo manifest directory
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    if let Some(workspace_root) = manifest_dir.parent().and_then(|p| p.parent()) {
        candidates.push(
            workspace_root
                .join("tools")
                .join("unifymem-ocr")
                .join("bin")
                .join("unifymem-ocr"),
        );
    }

    candidates.into_iter().find(|p| is_executable_file(p))
}

fn is_executable_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .map(|m| m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Parses JSON emitted on stdout by `unifymem-ocr`.
pub fn parse_ocr_output_json(raw: &str) -> ScreenCaptureResult {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return ScreenCaptureResult::error_result("ocr_helper_empty_output");
    }

    if let Ok(parsed) = serde_json::from_str::<ScreenCaptureResult>(trimmed) {
        return parsed;
    }

    // If any log line preceded the JSON object, try the last non-empty line.
    if let Some(last_line) = trimmed.lines().rev().find(|l| !l.trim().is_empty()) {
        if let Ok(parsed) = serde_json::from_str::<ScreenCaptureResult>(last_line.trim()) {
            return parsed;
        }
    }

    ScreenCaptureResult::error_result(format!(
        "ocr_helper_invalid_json: {}",
        trimmed.chars().take(160).collect::<String>()
    ))
}

/// Invokes a specific `unifymem-ocr` binary with `args` and a hard wall-clock `timeout`.
pub fn invoke_ocr_helper(
    helper_path: &Path,
    args: &[&str],
    timeout: Duration,
) -> ScreenCaptureResult {
    if !helper_path.is_file() {
        return ScreenCaptureResult::error_result(format!(
            "ocr_helper_not_found: {}",
            helper_path.display()
        ));
    }

    let mut child = match Command::new(helper_path)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(err) => {
            return ScreenCaptureResult::error_result(format!("ocr_helper_spawn_failed: {err}"));
        }
    };

    // Drain stdout/stderr on helper threads so pipes never fill and deadlock before timeout.
    let stdout_handle = child.stdout.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut buf = String::new();
            let _ = pipe.read_to_string(&mut buf);
            buf
        })
    });
    let stderr_handle = child.stderr.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut buf = String::new();
            let _ = pipe.read_to_string(&mut buf);
            buf
        })
    });

    let start = Instant::now();
    let mut timed_out = false;
    loop {
        match child.try_wait() {
            Ok(Some(_status)) => break,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    timed_out = true;
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(err) => {
                let _ = child.kill();
                return ScreenCaptureResult::error_result(format!("ocr_helper_wait_failed: {err}"));
            }
        }
    }

    if timed_out {
        return ScreenCaptureResult::error_result(format!(
            "ocr_helper_timeout_after_{}s",
            timeout.as_secs()
        ));
    }

    let stdout_str = stdout_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let stderr_str = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();

    let mut parsed = parse_ocr_output_json(&stdout_str);
    if !parsed.ok && parsed.error.as_deref() == Some("ocr_helper_empty_output") {
        let err_trim = stderr_str.trim();
        if !err_trim.is_empty() {
            parsed.error = Some(format!(
                "ocr_helper_failed: {}",
                err_trim.chars().take(200).collect::<String>()
            ));
        }
    }
    parsed
}

/// Performs a read-only Screen Recording permission + frontmost app + idle check via `unifymem-ocr --check`.
/// Never triggers a TCC permission prompt or captures the screen.
pub fn check_screen_permission() -> ScreenCaptureResult {
    #[cfg(not(target_os = "macos"))]
    {
        return ScreenCaptureResult::error_result("screen_capture_unsupported_platform");
    }

    #[cfg(target_os = "macos")]
    {
        let Some(helper) = find_ocr_helper() else {
            return ScreenCaptureResult::error_result("ocr_helper_not_found");
        };
        invoke_ocr_helper(&helper, &["--check"], DEFAULT_OCR_TIMEOUT)
    }
}

/// Captures the frontmost window / main display in-memory and runs Apple Vision OCR via `unifymem-ocr`.
/// Returns cleanly with `error: Some("screen_recording_permission_required")` if permission is not granted.
pub fn capture_screen_ocr() -> ScreenCaptureResult {
    #[cfg(not(target_os = "macos"))]
    {
        return ScreenCaptureResult::error_result("screen_capture_unsupported_platform");
    }

    #[cfg(target_os = "macos")]
    {
        let Some(helper) = find_ocr_helper() else {
            return ScreenCaptureResult::error_result("ocr_helper_not_found");
        };
        invoke_ocr_helper(&helper, &[], DEFAULT_OCR_TIMEOUT)
    }
}

/// Runs Apple Vision OCR on an existing local image file via `unifymem-ocr --ocr-image <path>`.
pub fn ocr_image_file(image_path: &Path) -> ScreenCaptureResult {
    #[cfg(not(target_os = "macos"))]
    {
        let _ = image_path;
        return ScreenCaptureResult::error_result("screen_capture_unsupported_platform");
    }

    #[cfg(target_os = "macos")]
    {
        let Some(helper) = find_ocr_helper() else {
            return ScreenCaptureResult::error_result("ocr_helper_not_found");
        };
        let path_str = image_path.to_string_lossy().to_string();
        invoke_ocr_helper(&helper, &["--ocr-image", &path_str], DEFAULT_OCR_TIMEOUT)
    }
}

/// Runs `unifymem-ocr --self-test` (synthetic in-memory CGImage -> Vision OCR, no TCC permission needed).
pub fn run_ocr_self_test() -> ScreenCaptureResult {
    #[cfg(not(target_os = "macos"))]
    {
        return ScreenCaptureResult::error_result("screen_capture_unsupported_platform");
    }

    #[cfg(target_os = "macos")]
    {
        let Some(helper) = find_ocr_helper() else {
            return ScreenCaptureResult::error_result("ocr_helper_not_found");
        };
        invoke_ocr_helper(&helper, &["--self-test"], DEFAULT_OCR_TIMEOUT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_and_permission_denied_json_outputs() {
        let ok_json = r#"{"ok":true,"permission_granted":true,"app_name":"Cursor","window_title":"lib.rs","idle_secs":2.5,"text":"UnifyMem Global Memory","error":null}"#;
        let parsed = parse_ocr_output_json(ok_json);
        assert!(parsed.ok);
        assert!(parsed.permission_granted);
        assert_eq!(parsed.app_name, "Cursor");
        assert_eq!(parsed.window_title, "lib.rs");
        assert_eq!(parsed.idle_secs, 2.5);
        assert_eq!(parsed.text, "UnifyMem Global Memory");
        assert!(parsed.error.is_none());

        let denied_json = r#"{"ok":false,"permission_granted":false,"app_name":"Safari","window_title":"Docs","idle_secs":0.0,"text":"","error":"screen_recording_permission_required"}"#;
        let denied = parse_ocr_output_json(denied_json);
        assert!(!denied.ok);
        assert!(!denied.permission_granted);
        assert_eq!(
            denied.error.as_deref(),
            Some("screen_recording_permission_required")
        );

        let bad = parse_ocr_output_json("not json");
        assert!(!bad.ok);
        assert!(bad
            .error
            .as_deref()
            .unwrap_or("")
            .starts_with("ocr_helper_invalid_json"));
    }

    #[test]
    fn missing_binary_returns_graceful_fallback() {
        let bogus = PathBuf::from("/nonexistent/path/to/unifymem-ocr-missing");
        let res = invoke_ocr_helper(&bogus, &["--check"], Duration::from_secs(2));
        assert!(!res.ok);
        assert!(!res.permission_granted);
        assert!(res
            .error
            .as_deref()
            .unwrap_or("")
            .contains("ocr_helper_not_found"));
    }

    #[test]
    fn invokes_self_test_when_ocr_helper_present() {
        if let Some(helper) = find_ocr_helper() {
            let res = invoke_ocr_helper(&helper, &["--self-test"], Duration::from_secs(15));
            assert!(
                res.ok,
                "expected unifymem-ocr --self-test to succeed, got: {res:?}"
            );
            assert!(
                res.text.contains("UnifyMem"),
                "expected recognized text to contain `UnifyMem`, got: {:?}",
                res.text
            );
        }
    }
}
