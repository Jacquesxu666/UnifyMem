use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::OnceLock;

/// Output of secret redaction over arbitrary text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedactionResult {
    pub text: String,
    pub redaction_count: usize,
    pub types_found: Vec<String>,
}

struct CompiledRules {
    direct: Vec<(&'static str, Regex)>,
    bearer: Regex,
    env_secret: Regex,
}

fn rules() -> &'static CompiledRules {
    static RULES: OnceLock<CompiledRules> = OnceLock::new();
    RULES.get_or_init(|| {
        let direct = vec![
            (
                "pem_private_key",
                Regex::new(
                    r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*?-----END [A-Z0-9 ]*PRIVATE KEY-----",
                )
                .expect("pem regex"),
            ),
            (
                "unifymem_key",
                Regex::new(r"\bum-sk-[A-Za-z0-9_-]{16,}\b").expect("unifymem key regex"),
            ),
            (
                "anthropic_key",
                Regex::new(r"\bsk-ant-[A-Za-z0-9_-]{16,}\b").expect("anthropic key regex"),
            ),
            (
                "openai_key",
                Regex::new(r"\bsk-(?:proj-|svcacct-|live-|test-)?[A-Za-z0-9_-]{20,}\b")
                    .expect("openai key regex"),
            ),
            (
                "github_token",
                Regex::new(
                    r"\b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{20,}\b|\bgithub_pat_[A-Za-z0-9_]{20,}\b",
                )
                .expect("github token regex"),
            ),
            (
                "slack_token",
                Regex::new(r"\bxox[baprs]-[A-Za-z0-9-]{10,}\b").expect("slack token regex"),
            ),
            (
                "google_api_key",
                Regex::new(r"\bAIza[0-9A-Za-z_-]{35}\b").expect("google key regex"),
            ),
            (
                "jwt",
                Regex::new(r"\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\b")
                    .expect("jwt regex"),
            ),
            (
                "credit_card",
                Regex::new(r"\b\d{4}(?:[ -]?\d{4}){3}\b").expect("credit card regex"),
            ),
        ];

        let bearer = Regex::new(r"(?i)\b(Bearer\s+)([A-Za-z0-9._~+/=-]{12,})\b")
            .expect("bearer token regex");

        let env_secret = Regex::new(
            r#"(?m)(\b[A-Za-z0-9_]*(?:PASSWORD|PASSWD|API_KEY|SECRET|TOKEN)\s*=\s*)("[^"\r\n]*"|'[^'\r\n]*'|[^\s#;,\r\n]+)"#,
        )
        .expect("env secret regex");

        CompiledRules {
            direct,
            bearer,
            env_secret,
        }
    })
}

/// Redacts API keys, tokens, JWTs, PEM private keys, `.env` secrets, and 16-digit card numbers.
pub fn redact_secrets(input: &str) -> RedactionResult {
    let compiled = rules();
    let mut text = input.to_string();
    let mut redaction_count: usize = 0;
    let mut types_found: Vec<String> = Vec::new();

    let mut record = |kind: &str| {
        redaction_count += 1;
        if !types_found.iter().any(|t| t == kind) {
            types_found.push(kind.to_string());
        }
    };

    for (kind, re) in &compiled.direct {
        let replacement = format!("[REDACTED:{kind}]");
        let mut matched = 0usize;
        let updated = re.replace_all(&text, |_caps: &Captures| {
            matched += 1;
            replacement.as_str()
        });
        if matched > 0 {
            text = updated.into_owned();
            for _ in 0..matched {
                record(kind);
            }
        }
    }

    // Bearer <token> (skip if already replaced by [REDACTED:...])
    {
        let mut matched = 0usize;
        let updated = compiled.bearer.replace_all(&text, |caps: &Captures| {
            let prefix = caps.get(1).map(|m| m.as_str()).unwrap_or("Bearer ");
            let val = caps.get(2).map(|m| m.as_str()).unwrap_or("");
            if val.starts_with("[REDACTED:") {
                return caps.get(0).map(|m| m.as_str()).unwrap_or("").to_string();
            }
            matched += 1;
            format!("{prefix}[REDACTED:bearer_token]")
        });
        if matched > 0 {
            text = updated.into_owned();
            for _ in 0..matched {
                record("bearer_token");
            }
        }
    }

    // .env style secrets: KEY=value
    {
        let mut matched = 0usize;
        let updated = compiled.env_secret.replace_all(&text, |caps: &Captures| {
            let prefix = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            let raw_val = caps.get(2).map(|m| m.as_str()).unwrap_or("");
            let trimmed = raw_val.trim_matches(|c| c == '"' || c == '\'');
            if trimmed.is_empty() || trimmed.starts_with("[REDACTED:") {
                return caps.get(0).map(|m| m.as_str()).unwrap_or("").to_string();
            }
            matched += 1;
            format!("{prefix}[REDACTED:env_secret]")
        });
        if matched > 0 {
            text = updated.into_owned();
            for _ in 0..matched {
                record("env_secret");
            }
        }
    }

    RedactionResult {
        text,
        redaction_count,
        types_found,
    }
}

/// Computes normalized Jaccard shingle similarity in `0.0..=1.0` for Magpie-style frame dedup.
/// Uses character 3-gram shingles over whitespace-normalized lowercased text so both English
/// and CJK text compare accurately without language-specific word segmentation.
pub fn text_similarity(a: &str, b: &str) -> f32 {
    let norm_a = normalize_for_similarity(a);
    let norm_b = normalize_for_similarity(b);

    if norm_a.is_empty() && norm_b.is_empty() {
        return 1.0;
    }
    if norm_a.is_empty() || norm_b.is_empty() {
        return 0.0;
    }
    if norm_a == norm_b {
        return 1.0;
    }

    let shingles_a = char_shingles(&norm_a, 3);
    let shingles_b = char_shingles(&norm_b, 3);

    if shingles_a.is_empty() || shingles_b.is_empty() {
        return 0.0;
    }

    let intersection = shingles_a.intersection(&shingles_b).count();
    let union = shingles_a.len() + shingles_b.len() - intersection;
    if union == 0 {
        return 0.0;
    }
    (intersection as f32 / union as f32).clamp(0.0, 1.0)
}

fn normalize_for_similarity(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_space = true;
    for ch in input.chars().flat_map(|c| c.to_lowercase()) {
        if ch.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

fn char_shingles(text: &str, k: usize) -> HashSet<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut set = HashSet::new();
    if chars.is_empty() {
        return set;
    }
    if chars.len() <= k {
        set.insert(chars.iter().collect());
        return set;
    }
    for win in chars.windows(k) {
        set.insert(win.iter().collect());
    }
    set
}

/// Case-insensitive substring check against an app/window blocklist.
pub fn is_app_excluded(app_name: &str, window_title: &str, blocklist: &[String]) -> bool {
    let app_lower = app_name.to_lowercase();
    let title_lower = window_title.to_lowercase();
    blocklist.iter().any(|entry| {
        let needle = entry.trim().to_lowercase();
        if needle.is_empty() {
            return false;
        }
        app_lower.contains(&needle) || title_lower.contains(&needle)
    })
}
