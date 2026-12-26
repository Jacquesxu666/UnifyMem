import type {
  AssetInventory,
  AutoEvictMode,
  ClusterSnapshot,
  DashboardState,
  DiscoveredService,
  EngineStatus,
  LoadResult,
  ManagedWorkerStatus,
  PeerNodeConfig,
  PinPolicy,
  ProfilePreset,
  PurgeResult,
  RequestLogEntry,
  RouteAlias,
  UnloadResult,
} from "./types";
import {
  INITIAL_MOCK_ALIASES,
  INITIAL_MOCK_ASSETS,
  INITIAL_MOCK_CLUSTER,
  INITIAL_MOCK_DISCOVERED,
  INITIAL_MOCK_REQUEST_LOGS,
  INITIAL_MOCK_STATE,
  INITIAL_MOCK_WORKERS,
} from "./mockData";

declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
  }
}

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && Boolean(window.__TAURI_INTERNALS__);
}

async function invokeTauri<T>(
  cmd: string,
  args?: Record<string, unknown>
): Promise<T> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<T>(cmd, args);
}

export function formatBytes(bytes: number, decimals = 1): string {
  if (!bytes || bytes <= 0) return "0 GB";
  const gb = bytes / 1024 ** 3;
  if (gb >= 1) return `${gb.toFixed(decimals)} GB`;
  const mb = bytes / 1024 ** 2;
  return `${Math.round(mb)} MB`;
}

export function computePressure(
  usedBytes: number,
  totalBytes: number,
  swapUsedBytes: number
): "nominal" | "elevated" | "critical" {
  const ratio = totalBytes > 0 ? usedBytes / totalBytes : 0;
  const swapGb = swapUsedBytes / 1024 ** 3;
  if (ratio > 0.88 || swapGb > 8) return "critical";
  if (ratio > 0.75 || swapGb > 3) return "elevated";
  return "nominal";
}

export async function fetchDashboardState(): Promise<DashboardState> {
  if (isTauriRuntime()) {
    try {
      const state = await invokeTauri<DashboardState>("get_dashboard_state");
      return { ...state, isPreviewMode: false };
    } catch (err) {
      console.warn("[UnifyMem] Tauri backend fallback to mock state:", err);
    }
  }
  return structuredClone(INITIAL_MOCK_STATE);
}

export async function updateSystemReserve(
  reserveGb: number,
  current: DashboardState
): Promise<DashboardState> {
  if (isTauriRuntime()) {
    try {
      return await invokeTauri<DashboardState>("set_memory_reserve", {
        reserveGb,
      });
    } catch (err) {
      console.warn("[UnifyMem] set_memory_reserve failed:", err);
    }
  }
  const totalGb = current.memory.totalBytes / 1024 ** 3;
  const clamped = Math.max(8, Math.min(Math.round(totalGb - 16), reserveGb));
  return {
    ...current,
    memory: {
      ...current.memory,
      systemReserveGb: clamped,
      modelBudgetGb: Math.max(0, totalGb - clamped),
      updatedAt: new Date().toISOString(),
    },
  };
}

export async function setModelPinPolicy(
  engineId: string,
  modelId: string,
  pinPolicy: PinPolicy,
  current: DashboardState
): Promise<DashboardState> {
  if (isTauriRuntime()) {
    try {
      return await invokeTauri<DashboardState>("set_pin_policy", {
        engineId,
        modelId,
        pinPolicy,
      });
    } catch (err) {
      console.warn("[UnifyMem] set_pin_policy failed:", err);
    }
  }
  return {
    ...current,
    engines: current.engines.map((eng) =>
      eng.id !== engineId
        ? eng
        : {
            ...eng,
            models: eng.models.map((m) =>
              m.id !== modelId ? m : { ...m, pinPolicy }
            ),
          }
    ),
  };
}

export async function unloadModelOrEngine(
  engineId: string,
  modelId: string | null,
  forceKill: boolean,
  current: DashboardState
): Promise<{ state: DashboardState; result: UnloadResult }> {
  const targetEngine = current.engines.find((e) => e.id === engineId);
  if (isTauriRuntime()) {
    try {
      const result = await invokeTauri<UnloadResult>("unload_model", {
        engineId,
        modelId,
        forceKill,
        port: targetEngine?.port ?? null,
      });
      const state = await fetchDashboardState();
      return { state, result };
    } catch (err) {
      console.warn("[UnifyMem] unload_model failed:", err);
      return {
        state: current,
        result: {
          ok: false,
          message: err instanceof Error ? err.message : String(err),
          freedBytes: 0,
          method: forceKill ? "force_kill" : "graceful_api",
        },
      };
    }
  }

  // Preview mode simulation
  let freedBytes = 0;
  const engines = current.engines.map((eng) => {
    if (eng.id !== engineId) return eng;
    if (modelId) {
      const target = eng.models.find((m) => m.id === modelId);
      freedBytes = target?.footprintBytes ?? 0;
      const remainingModels = eng.models.filter((m) => m.id !== modelId);
      const remainingRss = Math.max(0, eng.rssBytes - freedBytes);
      return {
        ...eng,
        models: remainingModels,
        rssBytes: remainingModels.length === 0 ? 0 : remainingRss,
        status:
          remainingModels.length === 0 && forceKill ? "offline" : eng.status,
      };
    } else {
      freedBytes = eng.rssBytes;
      return {
        ...eng,
        models: [],
        rssBytes: 0,
        status: (forceKill ? "offline" : "idle") as EngineStatus,
      };
    }
  });

  const newModelPool = Math.max(0, current.memory.modelPoolBytes - freedBytes);
  const newUsed = Math.max(
    current.memory.wiredBytes,
    current.memory.usedBytes - freedBytes
  );
  const newFree = Math.max(0, current.memory.totalBytes - newUsed);
  const removedPrefix = modelId ? `${engineId}/${modelId}` : `${engineId}/`;

  return {
    state: {
      ...current,
      engines,
      memory: {
        ...current.memory,
        modelPoolBytes: newModelPool,
        usedBytes: newUsed,
        freeBytes: newFree,
        pressure: computePressure(
          newUsed,
          current.memory.totalBytes,
          current.memory.swapUsedBytes
        ),
        updatedAt: new Date().toISOString(),
      },
      gateway: {
        ...current.gateway,
        models: current.gateway.models.filter((gm) =>
          modelId
            ? !(gm.engine === current.engines.find((e) => e.id === engineId)?.kind && gm.id.includes(modelId))
            : !gm.id.startsWith(removedPrefix)
        ),
      },
    },
    result: {
      ok: true,
      message: forceKill
        ? `Force terminated ${modelId ?? engineId} (preview)`
        : `Gracefully released ${modelId ?? engineId} (preview)`,
      freedBytes,
      method: forceKill ? "force_kill" : "graceful_api",
    },
  };
}

export async function unloadIdleModels(
  current: DashboardState
): Promise<{ state: DashboardState; result: UnloadResult }> {
  if (isTauriRuntime()) {
    try {
      const result = await invokeTauri<UnloadResult>("unload_idle_models");
      const state = await fetchDashboardState();
      return { state, result };
    } catch (err) {
      console.warn("[UnifyMem] unload_idle_models failed:", err);
    }
  }

  let freedBytes = 0;
  const engines = current.engines.map((eng) => {
    const keptModels = eng.models.filter((m) => m.pinPolicy !== "idle");
    const removed = eng.models.filter((m) => m.pinPolicy === "idle");
    const removedBytes = removed.reduce((s, m) => s + m.footprintBytes, 0);
    freedBytes += removedBytes;
    if (removed.length === 0) return eng;
    return {
      ...eng,
      models: keptModels,
      rssBytes: Math.max(0, eng.rssBytes - removedBytes),
      status: keptModels.length === 0 ? "idle" : eng.status,
    };
  });

  const newModelPool = Math.max(0, current.memory.modelPoolBytes - freedBytes);
  const newUsed = Math.max(
    current.memory.wiredBytes,
    current.memory.usedBytes - freedBytes
  );
  const newFree = Math.max(0, current.memory.totalBytes - newUsed);

  return {
    state: {
      ...current,
      engines,
      memory: {
        ...current.memory,
        modelPoolBytes: newModelPool,
        usedBytes: newUsed,
        freeBytes: newFree,
        pressure: computePressure(
          newUsed,
          current.memory.totalBytes,
          current.memory.swapUsedBytes
        ),
        updatedAt: new Date().toISOString(),
      },
    },
    result: {
      ok: true,
      message:
        freedBytes > 0
          ? `Reclaimed ${formatBytes(freedBytes)} from idle models`
          : "No idle models to reclaim",
      freedBytes,
      method: freedBytes > 0 ? "graceful_api" : "noop",
    },
  };
}

export async function switchProfile(
  profileId: ProfilePreset["id"],
  current: DashboardState
): Promise<DashboardState> {
  if (isTauriRuntime()) {
    try {
      return await invokeTauri<DashboardState>("apply_profile", { profileId });
    } catch (err) {
      console.warn("[UnifyMem] apply_profile failed:", err);
    }
  }
  const preset = current.profiles.find((p) => p.id === profileId);
  if (!preset) return current;
  const totalGb = current.memory.totalBytes / 1024 ** 3;
  return {
    ...current,
    activeProfileId: profileId,
    memory: {
      ...current.memory,
      systemReserveGb: preset.reserveGb,
      modelBudgetGb: Math.max(0, totalGb - preset.reserveGb),
      updatedAt: new Date().toISOString(),
    },
  };
}

export async function toggleGatewayRemote(
  enabled: boolean,
  current: DashboardState
): Promise<DashboardState> {
  if (isTauriRuntime()) {
    try {
      return await invokeTauri<DashboardState>("set_gateway_remote", {
        enabled,
      });
    } catch (err) {
      console.warn("[UnifyMem] set_gateway_remote failed:", err);
    }
  }
  return {
    ...current,
    gateway: {
      ...current.gateway,
      remoteEnabled: enabled,
      hasApiKey: enabled ? true : current.gateway.hasApiKey,
      apiKeyHint:
        enabled && !current.gateway.hasApiKey
          ? "um-sk-••••••••••••••••9f4a"
          : current.gateway.apiKeyHint,
    },
  };
}

export async function setAutoEvictMode(
  mode: AutoEvictMode,
  current: DashboardState
): Promise<DashboardState> {
  if (isTauriRuntime()) {
    try {
      return await invokeTauri<DashboardState>("set_auto_evict_mode", { mode });
    } catch (err) {
      console.warn("[UnifyMem] set_auto_evict_mode failed:", err);
    }
  }
  return {
    ...current,
    memory: {
      ...current.memory,
      autoEvictMode: mode,
      updatedAt: new Date().toISOString(),
    },
  };
}

export async function setIdleEvictSeconds(
  seconds: number,
  current: DashboardState
): Promise<DashboardState> {
  if (isTauriRuntime()) {
    try {
      return await invokeTauri<DashboardState>("set_idle_evict_seconds", {
        seconds,
      });
    } catch (err) {
      console.warn("[UnifyMem] set_idle_evict_seconds failed:", err);
    }
  }
  return {
    ...current,
    memory: {
      ...current.memory,
      idleEvictSeconds: seconds,
      updatedAt: new Date().toISOString(),
    },
  };
}

export async function getApiKey(): Promise<string | null> {
  if (isTauriRuntime()) {
    try {
      return await invokeTauri<string | null>("get_api_key");
    } catch (err) {
      console.warn("[UnifyMem] get_api_key failed:", err);
      return null;
    }
  }
  return "um-sk-preview-demo-key-9f4a";
}

export async function regenerateApiKey(
  current: DashboardState
): Promise<{ state: DashboardState; apiKey: string | null }> {
  if (isTauriRuntime()) {
    try {
      const apiKey = await invokeTauri<string>("regenerate_api_key");
      const state = await fetchDashboardState();
      return { state, apiKey };
    } catch (err) {
      console.warn("[UnifyMem] regenerate_api_key failed:", err);
      return { state: current, apiKey: null };
    }
  }
  const suffix = Math.random().toString(16).slice(2, 6);
  const apiKey = `um-sk-preview-${Math.random().toString(16).slice(2, 10)}${suffix}`;
  return {
    state: {
      ...current,
      gateway: {
        ...current.gateway,
        hasApiKey: true,
        apiKeyHint: `um-sk-••••••••••••••••${suffix}`,
      },
    },
    apiKey,
  };
}

export function getGatewayHttpBase(state: DashboardState): string {
  const host = state.gateway.host === "0.0.0.0" ? "127.0.0.1" : state.gateway.host;
  return `http://${host}:${state.gateway.port}`;
}

export async function loadModelOnEngine(
  engineId: string,
  modelId: string,
  current: DashboardState
): Promise<{ state: DashboardState; result: LoadResult }> {
  const targetEngine = current.engines.find((e) => e.id === engineId);
  if (isTauriRuntime()) {
    try {
      const result = await invokeTauri<LoadResult>("load_model", {
        engineId,
        modelId,
        port: targetEngine?.port ?? null,
      });
      const state = await fetchDashboardState();
      return { state, result };
    } catch (err) {
      return {
        state: current,
        result: {
          ok: false,
          message: err instanceof Error ? err.message : String(err),
          engine: engineId,
          modelId,
        },
      };
    }
  }
  const engines = current.engines.map((eng) =>
    eng.id !== engineId
      ? eng
      : {
          ...eng,
          status: "running" as EngineStatus,
          models: eng.models.map((m) =>
            m.id !== modelId ? m : { ...m, resident: true, lastUsedAgo: "just now" }
          ),
        }
  );
  return {
    state: { ...current, engines },
    result: {
      ok: true,
      message: `Loaded ${engineId}/${modelId} (preview)`,
      engine: engineId,
      modelId,
    },
  };
}

export async function discoverServices(): Promise<DiscoveredService[]> {
  if (isTauriRuntime()) {
    try {
      return await invokeTauri<DiscoveredService[]>("discover_services");
    } catch (err) {
      console.warn("[UnifyMem] discover_services failed:", err);
    }
  }
  return structuredClone(INITIAL_MOCK_DISCOVERED);
}

export async function fetchAliases(): Promise<RouteAlias[]> {
  if (isTauriRuntime()) {
    try {
      return await invokeTauri<RouteAlias[]>("get_aliases");
    } catch (err) {
      console.warn("[UnifyMem] get_aliases failed:", err);
    }
  }
  return structuredClone(INITIAL_MOCK_ALIASES);
}

export async function saveAliases(
  aliases: RouteAlias[],
  current: DashboardState
): Promise<DashboardState> {
  if (isTauriRuntime()) {
    try {
      return await invokeTauri<DashboardState>("save_aliases", { aliases });
    } catch (err) {
      console.warn("[UnifyMem] save_aliases failed:", err);
    }
  }
  return { ...current, aliases };
}

export async function setUpstreamCredential(
  engineId: string,
  secret: string
): Promise<{ ok: boolean; message: string }> {
  if (isTauriRuntime()) {
    try {
      await invokeTauri<void>("set_upstream_credential", { engineId, secret });
      return { ok: true, message: `Saved credential for ${engineId} in macOS Keychain` };
    } catch (err) {
      return {
        ok: false,
        message: err instanceof Error ? err.message : String(err),
      };
    }
  }
  return {
    ok: true,
    message: `Stored credential for ${engineId} (preview only — not persisted)`,
  };
}

export async function fetchRequestLogs(): Promise<RequestLogEntry[]> {
  if (isTauriRuntime()) {
    try {
      return await invokeTauri<RequestLogEntry[]>("get_request_logs");
    } catch (err) {
      console.warn("[UnifyMem] get_request_logs failed:", err);
    }
  }
  return structuredClone(INITIAL_MOCK_REQUEST_LOGS);
}

// --- v0.4 Cluster, Assets, Workers & Instant Purge ---

export async function fetchClusterStatus(): Promise<ClusterSnapshot> {
  if (isTauriRuntime()) {
    try {
      return await invokeTauri<ClusterSnapshot>("get_cluster_status");
    } catch (err) {
      console.warn("[UnifyMem] get_cluster_status failed:", err);
    }
  }
  return structuredClone(INITIAL_MOCK_CLUSTER);
}

export async function upsertPeerNode(
  peer: PeerNodeConfig,
  apiKey?: string
): Promise<ClusterSnapshot> {
  if (isTauriRuntime()) {
    try {
      return await invokeTauri<ClusterSnapshot>("upsert_peer_node", {
        peer,
        apiKey: apiKey && apiKey.trim() ? apiKey.trim() : null,
      });
    } catch (err) {
      console.warn("[UnifyMem] upsert_peer_node failed:", err);
    }
  }
  const snap = structuredClone(INITIAL_MOCK_CLUSTER);
  const idx = snap.peers.findIndex((p) => p.id === peer.id);
  const entry = {
    id: peer.id,
    name: peer.name,
    baseUrl: peer.baseUrl,
    role: peer.role,
    transport: peer.transport,
    online: false,
    latencyMs: null,
    chip: null,
    totalBytes: 0,
    usedBytes: 0,
    freeBytes: 0,
    pressure: "nominal" as const,
    engineCount: 0,
    loadedModelCount: 0,
    models: [],
    error: "Preview mode — peer not probed",
  };
  if (idx >= 0) snap.peers[idx] = entry;
  else snap.peers.push(entry);
  snap.summary.nodeCount = 1 + snap.peers.length;
  return snap;
}

export async function removePeerNode(peerId: string): Promise<ClusterSnapshot> {
  if (isTauriRuntime()) {
    try {
      return await invokeTauri<ClusterSnapshot>("remove_peer_node", { peerId });
    } catch (err) {
      console.warn("[UnifyMem] remove_peer_node failed:", err);
    }
  }
  const snap = structuredClone(INITIAL_MOCK_CLUSTER);
  snap.peers = snap.peers.filter((p) => p.id !== peerId);
  snap.summary.nodeCount = 1 + snap.peers.length;
  snap.summary.onlineCount = 1 + snap.peers.filter((p) => p.online).length;
  return snap;
}

export async function unloadPeerModel(
  peerId: string,
  modelId: string
): Promise<{ ok: boolean; message: string }> {
  if (isTauriRuntime()) {
    try {
      return await invokeTauri<{ ok: boolean; message: string }>(
        "unload_peer_model",
        { peerId, modelId }
      );
    } catch (err) {
      return {
        ok: false,
        message: err instanceof Error ? err.message : String(err),
      };
    }
  }
  return { ok: true, message: `Requested unload of ${modelId} on ${peerId} (preview)` };
}

export async function fetchModelAssets(): Promise<AssetInventory> {
  if (isTauriRuntime()) {
    try {
      return await invokeTauri<AssetInventory>("get_model_assets");
    } catch (err) {
      console.warn("[UnifyMem] get_model_assets failed:", err);
    }
  }
  return structuredClone(INITIAL_MOCK_ASSETS);
}

export async function deleteModelAsset(
  path: string
): Promise<{ ok: boolean; freedBytes: number; message: string }> {
  if (isTauriRuntime()) {
    try {
      const freedBytes = await invokeTauri<number>("delete_model_asset", { path });
      return { ok: true, freedBytes, message: `Deleted asset (${formatBytes(freedBytes)})` };
    } catch (err) {
      return {
        ok: false,
        freedBytes: 0,
        message: err instanceof Error ? err.message : String(err),
      };
    }
  }
  return { ok: true, freedBytes: 0, message: `Removed ${path} (preview only)` };
}

export async function listManagedWorkers(): Promise<ManagedWorkerStatus[]> {
  if (isTauriRuntime()) {
    try {
      return await invokeTauri<ManagedWorkerStatus[]>("list_managed_workers");
    } catch (err) {
      console.warn("[UnifyMem] list_managed_workers failed:", err);
    }
  }
  return structuredClone(INITIAL_MOCK_WORKERS);
}

export async function startManagedWorker(
  id: string
): Promise<{ ok: boolean; message: string }> {
  if (isTauriRuntime()) {
    try {
      await invokeTauri<ManagedWorkerStatus>("start_managed_worker", { id });
      return { ok: true, message: `Started worker ${id}` };
    } catch (err) {
      return {
        ok: false,
        message: err instanceof Error ? err.message : String(err),
      };
    }
  }
  return { ok: true, message: `Started worker ${id} (preview)` };
}

export async function stopManagedWorker(
  id: string
): Promise<{ ok: boolean; message: string }> {
  if (isTauriRuntime()) {
    try {
      await invokeTauri<boolean>("stop_managed_worker", { id });
      return { ok: true, message: `Stopped worker ${id}` };
    } catch (err) {
      return {
        ok: false,
        message: err instanceof Error ? err.message : String(err),
      };
    }
  }
  return { ok: true, message: `Stopped worker ${id} (preview)` };
}

export async function purgeMemory(
  includePeers: boolean
): Promise<PurgeResult> {
  if (isTauriRuntime()) {
    try {
      return await invokeTauri<PurgeResult>("purge_memory", { includePeers });
    } catch (err) {
      return {
        ok: false,
        unloadedLocal: 0,
        unloadedPeers: 0,
        freedBytesEst: 0,
        skippedPinned: 0,
        message: err instanceof Error ? err.message : String(err),
      };
    }
  }
  return {
    ok: true,
    unloadedLocal: 2,
    unloadedPeers: includePeers ? 1 : 0,
    freedBytesEst: 11.4 * 1024 ** 3,
    skippedPinned: 1,
    message: includePeers
      ? "Purged 2 local + 1 peer model (skipped 1 Pinned, preview)"
      : "Purged 2 local models (skipped 1 Pinned, preview)",
  };
}
