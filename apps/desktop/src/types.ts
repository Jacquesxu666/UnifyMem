export type PressureLevel = "nominal" | "elevated" | "critical";

export type EngineKind =
  | "ollama"
  | "lmstudio"
  | "llama_server"
  | "mlx"
  | "omlx"
  | "openai_compat"
  | "whisper_server"
  | "comfyui"
  | "custom_worker";

export type Capability =
  | "chat"
  | "completion"
  | "vision"
  | "audio_input"
  | "tools"
  | "thinking"
  | "embedding"
  | "rerank"
  | "stt"
  | "tts"
  | "image_gen"
  | "image_edit"
  | "video_gen";

export type PinPolicy = "pinned" | "high" | "normal" | "idle";

export type AutoEvictMode = "suggest" | "idle_only";

export type EngineStatus = "running" | "idle" | "offline" | "starting";

export interface MemoryTelemetry {
  totalBytes: number;
  usedBytes: number;
  modelPoolBytes: number;
  wiredBytes: number;
  compressedBytes: number;
  freeBytes: number;
  swapUsedBytes: number;
  swapTotalBytes: number;
  pressure: PressureLevel;
  systemReserveGb: number;
  modelBudgetGb: number;
  autoEvictMode: AutoEvictMode;
  idleEvictSeconds: number;
  updatedAt: string;
}

export interface ResidentModel {
  id: string;
  name: string;
  engine: EngineKind;
  quant?: string;
  contextLength?: number;
  footprintBytes: number;
  estLoadBytes?: number;
  pinPolicy: PinPolicy;
  lastUsedAgo: string;
  activeRequests: number;
  resident?: boolean;
  capabilities: Capability[];
}

export interface EngineInstance {
  id: string;
  name: string;
  kind: EngineKind;
  status: EngineStatus;
  port: number;
  endpoint: string;
  pid?: number;
  rssBytes: number;
  vramBytes?: number;
  supportsGracefulUnload: boolean;
  description: string;
  models: ResidentModel[];
}

export interface ProfilePreset {
  id: "coding" | "media" | "quiet" | string;
  name: string;
  tagline: string;
  reserveGb: number;
  pinnedEngines: EngineKind[];
  evictEngines: EngineKind[];
}

export interface GatewayModelEntry {
  id: string;
  object: string;
  ownedBy: string;
  engine: EngineKind;
  port: number;
  resident: boolean;
  footprintBytes?: number;
  capabilities?: Capability[];
  maxContext?: number;
}

export interface GatewayStatus {
  running: boolean;
  host: string;
  port: number;
  remoteEnabled: boolean;
  tailscaleIp?: string;
  apiKeyHint: string;
  hasApiKey: boolean;
  lastError?: string | null;
  activeClients: number;
  models: GatewayModelEntry[];
}

export interface RouteAlias {
  alias: string;
  capability: Capability;
  candidates: string[];
  fallbackOnError: boolean;
}

export interface DiscoveredService {
  port: number;
  endpoint: string;
  serviceKind:
    | "omlx"
    | "ollama"
    | "comfy_ui"
    | "open_ai_compat"
    | "whisper_server"
    | "non_model_service"
    | "unknown";
  displayName: string;
  version?: string | null;
  requiresAuth: boolean;
  isModelService: boolean;
  adopted: boolean;
  ignored: boolean;
  detail?: string | null;
}

export interface RequestLogEntry {
  id: string;
  timestamp: string;
  clientIp: string;
  alias: string;
  resolvedModel: string;
  capability: Capability;
  status: number;
  coldStartMs: number;
  ttftMs: number;
  tokPerSec: number;
  bytes: number;
}

export interface MediaJob {
  id: string;
  kind: "image" | "video";
  status: "queued" | "running" | "succeeded" | "failed" | "cancelled";
  progress: number;
  message?: string;
  prompt: string;
  model: string;
  artifacts: { filename: string; url: string }[];
  createdAt: string;
}

export interface DashboardState {
  hostname: string;
  chip: string;
  memory: MemoryTelemetry;
  engines: EngineInstance[];
  profiles: ProfilePreset[];
  activeProfileId: ProfilePreset["id"];
  gateway: GatewayStatus;
  aliases: RouteAlias[];
  isPreviewMode: boolean;
}

export interface UnloadResult {
  ok: boolean;
  message: string;
  freedBytes: number;
  method: "graceful_api" | "force_kill" | "noop";
}

export interface LoadResult {
  ok: boolean;
  message: string;
  engine: string;
  modelId: string;
}

export type NodeRole = "primary" | "worker";
export type PeerTransport = "thunderbolt5" | "lan" | "tailscale" | "custom";

export interface PeerNodeConfig {
  id: string;
  name: string;
  baseUrl: string;
  apiKeyRef?: string | null;
  role: NodeRole;
  transport: PeerTransport;
  enabled: boolean;
}

export interface PeerModelSummary {
  id: string;
  name: string;
  engine: string;
  sizeBytes: number;
  resident: boolean;
  pinPolicy: PinPolicy;
}

export interface PeerNodeStatus {
  id: string;
  name: string;
  baseUrl: string;
  role: NodeRole;
  transport: PeerTransport;
  online: boolean;
  latencyMs?: number | null;
  chip?: string | null;
  totalBytes: number;
  usedBytes: number;
  freeBytes: number;
  pressure: PressureLevel;
  engineCount: number;
  loadedModelCount: number;
  models: PeerModelSummary[];
  error?: string | null;
}

export interface ClusterMemorySummary {
  totalBytes: number;
  usedBytes: number;
  freeBytes: number;
  nodeCount: number;
  onlineCount: number;
}

export interface ClusterSnapshot {
  localNode: PeerNodeStatus;
  peers: PeerNodeStatus[];
  summary: ClusterMemorySummary;
}

export interface ModelAsset {
  id: string;
  name: string;
  path: string;
  source: string;
  format: string;
  sizeBytes: number;
  modifiedEpochMs: number;
  duplicateGroup?: string | null;
}

export interface AssetInventory {
  totalBytes: number;
  totalCount: number;
  duplicateReclaimableBytes: number;
  bySource: Record<string, number>;
  assets: ModelAsset[];
}

export interface ManagedWorkerStatus {
  id: string;
  name: string;
  engine: string;
  port: number;
  running: boolean;
  pid?: number | null;
  uptimeSecs: number;
  lastUsedEpochMs: number;
  command: string;
  recentLogs: string[];
}

export interface PurgeResult {
  ok: boolean;
  unloadedLocal: number;
  unloadedPeers: number;
  freedBytesEst: number;
  skippedPinned: number;
  message: string;
}

// --- v0.5 Global Memory & Context Hub ---

export type MemoryInjectMode = "off" | "brief" | "auto";
export type MemorySource = "screen" | "chat" | "file" | "audio" | "manual";

export interface MemoryConfigState {
  enabled: boolean;
  screenCaptureEnabled: boolean;
  screenCaptureIntervalSecs: number;
  idlePauseSecs: number;
  captureGatewayChats: boolean;
  defaultInjectMode: MemoryInjectMode;
  mcpEnabled: boolean;
  preferPeerForBackground: boolean;
  preferredBackgroundNode: string | null;
  embeddingModel: string;
  distillModel: string;
  rawRetentionDays: number;
  watchedDirs: string[];
  excludedApps: string[];
}

export interface MemoryStatusSummary {
  eventCount: number;
  chunkCount: number;
  embeddingCount: number;
  factCount: number;
  openLoopCount: number;
  digestCount: number;
  dbSizeBytes: number;
  screenCaptureEnabled: boolean;
  screenCapturePaused: boolean;
  ocrHelperFound: boolean;
  screenPermissionGranted: boolean;
  mcpEnabled: boolean;
  backgroundNode: string | null;
  config: MemoryConfigState;
}

export interface MemoryFact {
  id: string;
  category: string;
  content: string;
  tags: string[];
  pinned: boolean;
  confidence: number;
  updatedAtMs: number;
}

export interface MemoryOpenLoop {
  id: string;
  title: string;
  status: "open" | "done" | "dismissed";
  dueHint?: string | null;
  updatedAtMs: number;
}

export interface MemoryTimelineItem {
  id: string;
  source: MemorySource | string;
  appName?: string | null;
  windowTitle?: string | null;
  content: string;
  score?: number;
  createdAtMs: number;
}

export interface MemoryDailyDigest {
  date: string;
  summaryMd: string;
  generatedBy: string;
  createdAtMs: number;
}

export interface MemoryAskCitation {
  eventId: string;
  source: string;
  appName?: string | null;
  excerpt: string;
  score: number;
}

export interface MemoryAskResponse {
  answer: string;
  modelUsed: string;
  citations: MemoryAskCitation[];
}
