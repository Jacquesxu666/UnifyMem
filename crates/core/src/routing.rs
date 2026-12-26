use crate::models::Capability;
use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

/// Controls how UnifyMem injects global memory context into gateway requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MemoryInjectMode {
    #[default]
    Off,
    Brief,
    Auto,
}

/// Virtual model alias mapped to an ordered list of candidate engine/model IDs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteAlias {
    pub alias: String,
    pub capability: Capability,
    #[serde(default)]
    pub candidates: Vec<String>,
    #[serde(default = "default_true")]
    pub fallback_on_error: bool,
    #[serde(default)]
    pub inject_memory: Option<MemoryInjectMode>,
}

/// Built-in default route aliases for Unified Invocation.
pub fn default_aliases() -> Vec<RouteAlias> {
    vec![
        RouteAlias {
            alias: "text-default".to_string(),
            capability: Capability::Chat,
            candidates: Vec::new(),
            fallback_on_error: true,
            inject_memory: None,
        },
        RouteAlias {
            alias: "fast".to_string(),
            capability: Capability::Chat,
            candidates: Vec::new(),
            fallback_on_error: true,
            inject_memory: None,
        },
        RouteAlias {
            alias: "coder".to_string(),
            capability: Capability::Chat,
            candidates: Vec::new(),
            fallback_on_error: true,
            inject_memory: None,
        },
        RouteAlias {
            alias: "vision".to_string(),
            capability: Capability::Vision,
            candidates: Vec::new(),
            fallback_on_error: true,
            inject_memory: None,
        },
        RouteAlias {
            alias: "embed".to_string(),
            capability: Capability::Embedding,
            candidates: Vec::new(),
            fallback_on_error: true,
            inject_memory: None,
        },
        RouteAlias {
            alias: "rerank".to_string(),
            capability: Capability::Rerank,
            candidates: Vec::new(),
            fallback_on_error: true,
            inject_memory: None,
        },
        RouteAlias {
            alias: "stt".to_string(),
            capability: Capability::Stt,
            candidates: Vec::new(),
            fallback_on_error: true,
            inject_memory: None,
        },
        RouteAlias {
            alias: "tts".to_string(),
            capability: Capability::Tts,
            candidates: Vec::new(),
            fallback_on_error: true,
            inject_memory: None,
        },
        RouteAlias {
            alias: "image".to_string(),
            capability: Capability::ImageGen,
            candidates: Vec::new(),
            fallback_on_error: false,
            inject_memory: None,
        },
        RouteAlias {
            alias: "video".to_string(),
            capability: Capability::VideoGen,
            candidates: Vec::new(),
            fallback_on_error: false,
            inject_memory: None,
        },
    ]
}

pub fn find_alias<'a>(aliases: &'a [RouteAlias], name: &str) -> Option<&'a RouteAlias> {
    aliases.iter().find(|a| a.alias.eq_ignore_ascii_case(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_aliases_cover_all_modalities() {
        let aliases = default_aliases();
        assert_eq!(aliases.len(), 10);
        assert!(find_alias(&aliases, "vision").is_some());
        assert!(find_alias(&aliases, "embed").is_some());
        assert!(find_alias(&aliases, "stt").is_some());
        assert!(find_alias(&aliases, "tts").is_some());
        assert!(find_alias(&aliases, "image").is_some());
        assert!(find_alias(&aliases, "video").is_some());
    }
}
