pub mod budget;
pub mod cluster;
pub mod config;
pub mod eviction;
pub mod models;
pub mod profile;
pub mod routing;
pub mod secrets;

pub use budget::{BudgetError, MemoryBudget};
pub use cluster::{
    default_peers, select_best_node, ClusterMemorySummary, ClusterSnapshot, NodeRole,
    PeerNodeConfig, PeerNodeStatus, PeerTransport, PlacementDecision,
};
pub use config::{
    AutoEvictMode, ConfigError, CustomWorkerConfig, ManagedWorkerConfig, MemoryConfig,
    OpenAiCompatEndpointConfig, UnifyMemConfig,
};
pub use eviction::{plan_eviction, EvictionCandidate, EvictionPlan};
pub use models::{Capability, EngineKind, ModelRecord, ModelState, PinPolicy, PressureLevel};
pub use profile::{default_profiles, find_profile, Profile};
pub use routing::{default_aliases, find_alias, MemoryInjectMode, RouteAlias};
pub use secrets::{SecretError, SecretStore, KEYRING_SERVICE};

pub const GIB: u64 = 1024 * 1024 * 1024;
pub const MIB: u64 = 1024 * 1024;
