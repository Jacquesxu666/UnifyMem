use crate::models::{Capability, ModelRecord, PressureLevel};
use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

/// Role of a node in a UnifyMem dual-Mac / multi-Mac cluster.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum NodeRole {
    Primary,
    #[default]
    Worker,
}

/// Network transport connecting a peer Mac node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PeerTransport {
    Thunderbolt5,
    Lan,
    Tailscale,
    #[default]
    Custom,
}

/// Persistent configuration for a remote peer node (e.g. `peer-mac` over Thunderbolt, LAN, or Tailscale).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerNodeConfig {
    pub id: String,
    pub name: String,
    pub base_url: String,
    #[serde(default)]
    pub api_key_ref: Option<String>,
    #[serde(default)]
    pub role: NodeRole,
    #[serde(default)]
    pub transport: PeerTransport,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

/// Default peer nodes for fresh installations (empty until configured by the user).
pub fn default_peers() -> Vec<PeerNodeConfig> {
    Vec::new()
}

/// Live health, memory, and resident model status for a cluster node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PeerNodeStatus {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub role: NodeRole,
    pub transport: PeerTransport,
    pub online: bool,
    pub latency_ms: Option<u64>,
    pub chip: Option<String>,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub free_bytes: u64,
    pub pressure_level: PressureLevel,
    pub engine_count: usize,
    pub loaded_model_count: usize,
    #[serde(default)]
    pub models: Vec<ModelRecord>,
    pub error: Option<String>,
}

/// Aggregated unified memory totals across all online nodes in the cluster.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ClusterMemorySummary {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub free_bytes: u64,
    pub node_count: usize,
    pub online_count: usize,
}

/// Full point-in-time snapshot of local + peer cluster nodes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClusterSnapshot {
    pub local_node: PeerNodeStatus,
    #[serde(default)]
    pub peers: Vec<PeerNodeStatus>,
    pub summary: ClusterMemorySummary,
}

impl ClusterSnapshot {
    /// Computes the aggregated `ClusterMemorySummary` from `local_node` and `peers`.
    pub fn summarize(
        local_node: &PeerNodeStatus,
        peers: &[PeerNodeStatus],
    ) -> ClusterMemorySummary {
        let mut total_bytes = 0u64;
        let mut used_bytes = 0u64;
        let mut free_bytes = 0u64;
        let mut online_count = 0usize;

        for node in std::iter::once(local_node).chain(peers.iter()) {
            if node.online {
                online_count += 1;
                total_bytes = total_bytes.saturating_add(node.total_bytes);
                used_bytes = used_bytes.saturating_add(node.used_bytes);
                free_bytes = free_bytes.saturating_add(node.free_bytes);
            }
        }

        ClusterMemorySummary {
            total_bytes,
            used_bytes,
            free_bytes,
            node_count: 1 + peers.len(),
            online_count,
        }
    }

    pub fn from_nodes(local_node: PeerNodeStatus, peers: Vec<PeerNodeStatus>) -> Self {
        let summary = Self::summarize(&local_node, &peers);
        Self {
            local_node,
            peers,
            summary,
        }
    }
}

/// Result of scoring online cluster nodes for placing an inference request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacementDecision {
    pub node_id: String,
    pub node_name: String,
    pub is_local: bool,
    pub base_url: Option<String>,
    pub reason: String,
    pub score: i64,
}

fn model_matches_name(model: &ModelRecord, target: &str) -> bool {
    let target_lower = target.to_ascii_lowercase();
    let slash_id = format!("{}/{}", model.engine.as_str(), model.name).to_ascii_lowercase();
    model.id.eq_ignore_ascii_case(target)
        || model.name.eq_ignore_ascii_case(target)
        || slash_id == target_lower
}

/// Selects the best online node in `snapshot` for a request.
///
/// Scoring factors:
/// - Explicit node match (`explicit_node`): hard preference when online.
/// - Model already resident affinity: `+1000`.
/// - Model available (on disk / engine) on node: `+250`.
/// - Capability match (when `required_cap` is set): `+150`.
/// - Free memory headroom vs `est_bytes`: `+200` if sufficient, `-300` if tight.
/// - Pressure penalty: `Normal` (`+0`), `Warning` (`-150`), `Critical` (`-500`).
/// - Lower latency bonus: up to `+50` (local node treated as 0 ms).
pub fn select_best_node(
    snapshot: &ClusterSnapshot,
    required_cap: Option<Capability>,
    est_bytes: u64,
    preferred_model: Option<&str>,
    explicit_node: Option<&str>,
) -> Option<PlacementDecision> {
    let candidates: Vec<(bool, &PeerNodeStatus)> = std::iter::once((true, &snapshot.local_node))
        .chain(snapshot.peers.iter().map(|p| (false, p)))
        .filter(|(_, n)| n.online)
        .collect();

    if candidates.is_empty() {
        return None;
    }

    if let Some(target_id) = explicit_node {
        let wants_local = target_id.eq_ignore_ascii_case("local")
            || target_id.eq_ignore_ascii_case(&snapshot.local_node.id);
        if let Some((is_local, node)) = candidates
            .iter()
            .copied()
            .find(|(is_loc, n)| (wants_local && *is_loc) || n.id.eq_ignore_ascii_case(target_id))
        {
            return Some(PlacementDecision {
                node_id: node.id.clone(),
                node_name: node.name.clone(),
                is_local,
                base_url: if is_local {
                    None
                } else {
                    Some(node.base_url.clone())
                },
                reason: format!("explicit node selection ({target_id})"),
                score: 10_000,
            });
        }
        return None;
    }

    let mut best: Option<PlacementDecision> = None;

    for (is_local, node) in candidates {
        let mut score: i64 = 0;
        let mut reasons: Vec<String> = Vec::new();

        if let Some(pref) = preferred_model {
            if let Some(m) = node.models.iter().find(|m| model_matches_name(m, pref)) {
                if m.is_resident() {
                    score += 1000;
                    reasons.push(format!("model {pref} already resident"));
                } else {
                    score += 250;
                    reasons.push(format!("model {pref} available"));
                }
            }
        }

        if let Some(cap) = required_cap {
            if node.models.iter().any(|m| m.has_capability(cap)) {
                score += 150;
                reasons.push(format!("capability {cap} matched"));
            }
        }

        if est_bytes > 0 {
            if node.free_bytes >= est_bytes {
                score += 200;
                let headroom_gb =
                    (node.free_bytes.saturating_sub(est_bytes)) / (1024 * 1024 * 1024);
                score += headroom_gb.min(64) as i64;
                reasons.push("sufficient free memory".to_string());
            } else {
                score -= 300;
                reasons.push("insufficient free memory".to_string());
            }
        } else {
            let free_gb = node.free_bytes / (1024 * 1024 * 1024);
            score += free_gb.min(64) as i64;
        }

        match node.pressure_level {
            PressureLevel::Normal => {}
            PressureLevel::Warning => {
                score -= 150;
                reasons.push("warning pressure".to_string());
            }
            PressureLevel::Critical => {
                score -= 500;
                reasons.push("critical pressure".to_string());
            }
        }

        let latency = if is_local {
            0
        } else {
            node.latency_ms.unwrap_or(50)
        };
        let latency_bonus = (50i64.saturating_sub(latency as i64)).max(0);
        score += latency_bonus;

        if reasons.is_empty() {
            reasons.push(if is_local {
                "local primary node".to_string()
            } else {
                format!("peer node ({}ms)", latency)
            });
        }

        let decision = PlacementDecision {
            node_id: node.id.clone(),
            node_name: node.name.clone(),
            is_local,
            base_url: if is_local {
                None
            } else {
                Some(node.base_url.clone())
            },
            reason: reasons.join(", "),
            score,
        };

        if best
            .as_ref()
            .map(|b| decision.score > b.score)
            .unwrap_or(true)
        {
            best = Some(decision);
        }
    }

    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{EngineKind, ModelState, PinPolicy};
    use crate::GIB;
    use std::collections::{BTreeMap, BTreeSet};

    fn make_node(
        id: &str,
        role: NodeRole,
        total_gb: u64,
        used_gb: u64,
        pressure: PressureLevel,
        latency_ms: Option<u64>,
        models: Vec<ModelRecord>,
    ) -> PeerNodeStatus {
        PeerNodeStatus {
            id: id.to_string(),
            name: id.to_string(),
            base_url: "http://10.0.0.2:11435".to_string(),
            role,
            transport: PeerTransport::Thunderbolt5,
            online: true,
            latency_ms,
            chip: Some("Apple M4 Max".to_string()),
            total_bytes: total_gb * GIB,
            used_bytes: used_gb * GIB,
            free_bytes: total_gb.saturating_sub(used_gb) * GIB,
            pressure_level: pressure,
            engine_count: 1,
            loaded_model_count: models.iter().filter(|m| m.is_resident()).count(),
            models,
            error: None,
        }
    }

    fn make_model(name: &str, loaded: bool, cap: Capability) -> ModelRecord {
        let mut caps = BTreeSet::new();
        caps.insert(cap);
        ModelRecord {
            id: format!("ollama:{name}"),
            name: name.to_string(),
            engine: EngineKind::Ollama,
            state: if loaded {
                ModelState::Loaded
            } else {
                ModelState::Available
            },
            size_bytes: 8 * GIB,
            vram_bytes: if loaded { 8 * GIB } else { 0 },
            ram_bytes: 0,
            pid: None,
            port: Some(11434),
            endpoint: None,
            pin_policy: PinPolicy::Normal,
            last_used_epoch_ms: 0,
            context_length: None,
            quantization: None,
            family: None,
            unload_supported: true,
            capabilities: caps,
            est_load_bytes: Some(8 * GIB),
            max_context: None,
            metadata: BTreeMap::new(),
        }
    }

    #[test]
    fn summarizes_multi_mac_cluster() {
        let local = make_node(
            "local",
            NodeRole::Primary,
            128,
            80,
            PressureLevel::Normal,
            Some(0),
            vec![],
        );
        let peer = make_node(
            "peer-mac",
            NodeRole::Worker,
            64,
            16,
            PressureLevel::Normal,
            Some(1),
            vec![],
        );
        let snap = ClusterSnapshot::from_nodes(local, vec![peer]);
        assert_eq!(snap.summary.total_bytes, 192 * GIB);
        assert_eq!(snap.summary.used_bytes, 96 * GIB);
        assert_eq!(snap.summary.free_bytes, 96 * GIB);
        assert_eq!(snap.summary.node_count, 2);
        assert_eq!(snap.summary.online_count, 2);
    }

    #[test]
    fn prefers_peer_when_model_is_resident_or_local_under_pressure() {
        let local = make_node(
            "local",
            NodeRole::Primary,
            128,
            118,
            PressureLevel::Critical,
            Some(0),
            vec![make_model("qwen3:8b", false, Capability::Chat)],
        );
        let peer = make_node(
            "peer-mac",
            NodeRole::Worker,
            64,
            12,
            PressureLevel::Normal,
            Some(1),
            vec![make_model("qwen3:8b", true, Capability::Chat)],
        );
        let snap = ClusterSnapshot::from_nodes(local, vec![peer]);
        let decision = select_best_node(
            &snap,
            Some(Capability::Chat),
            8 * GIB,
            Some("qwen3:8b"),
            None,
        )
        .expect("decision");
        assert_eq!(decision.node_id, "peer-mac");
        assert!(!decision.is_local);
        assert!(decision.reason.contains("already resident"));
    }

    #[test]
    fn explicit_node_overrides_scoring() {
        let local = make_node(
            "local",
            NodeRole::Primary,
            128,
            10,
            PressureLevel::Normal,
            Some(0),
            vec![],
        );
        let peer = make_node(
            "peer-mac",
            NodeRole::Worker,
            64,
            50,
            PressureLevel::Warning,
            Some(2),
            vec![],
        );
        let snap = ClusterSnapshot::from_nodes(local, vec![peer]);
        let decision = select_best_node(&snap, None, 0, None, Some("peer-mac")).expect("decision");
        assert_eq!(decision.node_id, "peer-mac");
        assert!(!decision.is_local);
        assert_eq!(decision.score, 10_000);
    }
}
