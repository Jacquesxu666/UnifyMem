import { useCallback, useEffect, useRef, useState } from "react";
import { Flame, RefreshCw } from "lucide-react";
import type {
  AssetInventory,
  AutoEvictMode,
  ClusterSnapshot,
  DashboardState,
  DiscoveredService,
  ManagedWorkerStatus,
  PeerNodeConfig,
  PinPolicy,
  ProfilePreset,
  RequestLogEntry,
  RouteAlias,
} from "./types";
import {
  deleteModelAsset,
  discoverServices,
  fetchAliases,
  fetchClusterStatus,
  fetchDashboardState,
  fetchModelAssets,
  fetchRequestLogs,
  formatBytes,
  getApiKey,
  getGatewayHttpBase,
  listManagedWorkers,
  loadModelOnEngine,
  purgeMemory,
  regenerateApiKey,
  removePeerNode,
  saveAliases,
  setAutoEvictMode,
  setIdleEvictSeconds,
  setModelPinPolicy,
  setUpstreamCredential,
  startManagedWorker,
  stopManagedWorker,
  switchProfile,
  toggleGatewayRemote,
  unloadIdleModels,
  unloadModelOrEngine,
  unloadPeerModel,
  updateSystemReserve,
  upsertPeerNode,
} from "./api";
import { Sidebar, NAV_ITEMS, type SectionId } from "./components/Sidebar";
import { CommandPalette } from "./components/CommandPalette";
import { OverviewPanel } from "./components/OverviewPanel";
import { ModelsPanel, type ModelsTab } from "./components/ModelsPanel";
import { SettingsPanel, type SettingsSection } from "./components/SettingsPanel";
import { MemoryTelemetryPanel } from "./components/MemoryTelemetry";
import { EngineGrid } from "./components/EngineGrid";
import { GatewayPanel } from "./components/GatewayPanel";
import { ModelLibrary } from "./components/ModelLibrary";
import { Playground } from "./components/Playground/Playground";
import { RoutesPanel } from "./components/RoutesPanel";
import { ClusterPanel } from "./components/ClusterPanel";
import { AssetsPanel } from "./components/AssetsPanel";
import { MemoryPanel, MemoryPrivacySection } from "./components/MemoryPanel";
import {
  Button,
  Card,
  Checkbox,
  ConfirmDialog,
  IconButton,
  PageHeader,
  Skeleton,
  SkeletonText,
  Toast,
  type ToastData,
} from "./components/ui";

interface ForceKillTarget {
  engineId: string;
  modelId: string | null;
  label: string;
}

const PAGE_META: Record<SectionId, { title: string; subtitle?: string }> = {
  overview: { title: "Overview" },
  memory: { title: "Memory", subtitle: "Timeline, answers, facts and open loops — stored only on this Mac" },
  models: { title: "Models", subtitle: "Engines, model library and on-disk assets" },
  playground: { title: "Playground", subtitle: "Try chat, speech, image and video through the local gateway" },
  devices: { title: "Devices", subtitle: "Pool memory and models across your Macs" },
  settings: { title: "Settings" },
};

function LoadingShell() {
  return (
    <div className="flex flex-col gap-6" aria-busy="true" aria-label="Loading">
      <Card padding="lg" className="flex flex-col gap-4">
        <Skeleton className="h-4 w-40" />
        <Skeleton className="h-3 w-full" />
        <div className="grid grid-cols-4 gap-4">
          {[0, 1, 2, 3].map((i) => (
            <div key={i} className="flex flex-col gap-2">
              <Skeleton className="h-3 w-16" />
              <Skeleton className="h-6 w-20" />
            </div>
          ))}
        </div>
      </Card>
      <div className="grid grid-cols-2 gap-6">
        <Card>
          <SkeletonText lines={4} />
        </Card>
        <Card>
          <SkeletonText lines={4} />
        </Card>
      </div>
    </div>
  );
}

export default function App() {
  const [state, setState] = useState<DashboardState | null>(null);
  const [cluster, setCluster] = useState<ClusterSnapshot | null>(null);
  const [assets, setAssets] = useState<AssetInventory | null>(null);
  const [workers, setWorkers] = useState<ManagedWorkerStatus[]>([]);
  const [logs, setLogs] = useState<RequestLogEntry[]>([]);
  const [section, setSection] = useState<SectionId>(() => {
    const h = window.location.hash.replace(/^#\/?/, "");
    return NAV_ITEMS.some((n) => n.id === h) ? (h as SectionId) : "overview";
  });
  const [modelsTab, setModelsTab] = useState<ModelsTab>("engines");
  const [settingsSection, setSettingsSection] = useState<SettingsSection>("appearance");
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [memoryQuery, setMemoryQuery] = useState<{ q: string; nonce: number }>({ q: "", nonce: 0 });
  const [refreshing, setRefreshing] = useState(false);
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [forceKillTarget, setForceKillTarget] = useState<ForceKillTarget | null>(null);
  const [purgeOpen, setPurgeOpen] = useState(false);
  const [purgeIncludePeers, setPurgeIncludePeers] = useState(false);
  const [purging, setPurging] = useState(false);
  const [toast, setToast] = useState<ToastData | null>(null);
  const toastTimer = useRef<number>();
  const stateRef = useRef<DashboardState | null>(null);
  stateRef.current = state;

  const showToast = useCallback((message: string, tone: "success" | "warn" = "success") => {
    window.clearTimeout(toastTimer.current);
    setToast({ id: Date.now(), message, tone });
    toastTimer.current = window.setTimeout(() => setToast(null), 3400);
  }, []);

  const loadState = useCallback(async (spin = false) => {
    if (spin) setRefreshing(true);
    try {
      const [next, aliasList, reqLogs, clusterSnap, assetInv, workerList] = await Promise.all([
        fetchDashboardState(),
        fetchAliases(),
        fetchRequestLogs(),
        fetchClusterStatus(),
        fetchModelAssets(),
        listManagedWorkers(),
      ]);
      setState({ ...next, aliases: next.aliases?.length ? next.aliases : aliasList });
      setLogs(reqLogs);
      setCluster(clusterSnap);
      setAssets(assetInv);
      setWorkers(workerList);
    } finally {
      if (spin) window.setTimeout(() => setRefreshing(false), 350);
    }
  }, []);

  const refreshLogs = useCallback(async () => setLogs(await fetchRequestLogs()), []);
  const refreshCluster = useCallback(async () => setCluster(await fetchClusterStatus()), []);
  const refreshAssetsAndWorkers = useCallback(async () => {
    const [inv, list] = await Promise.all([fetchModelAssets(), listManagedWorkers()]);
    setAssets(inv);
    setWorkers(list);
  }, []);

  useEffect(() => {
    void loadState(false);
  }, [loadState]);

  // Live polling for the pages that show telemetry.
  useEffect(() => {
    const wantsState = section === "overview" || (section === "models" && modelsTab === "engines");
    const wantsCluster = section === "devices" || section === "overview";
    if (section === "devices") void refreshCluster();
    if (!wantsState && !wantsCluster) return;
    const timer = window.setInterval(() => {
      if (wantsCluster) void refreshCluster();
      if (wantsState) {
        void fetchDashboardState().then((next) =>
          setState((prev) =>
            prev ? { ...next, aliases: next.aliases?.length ? next.aliases : prev.aliases } : next
          )
        );
      }
    }, 15000);
    return () => window.clearInterval(timer);
  }, [section, modelsTab, refreshCluster]);

  // Global shortcuts: ⌘K palette, ⌘1–⌘6 sections.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.metaKey || e.ctrlKey) || e.altKey || e.shiftKey) return;
      if (e.key.toLowerCase() === "k") {
        e.preventDefault();
        setPaletteOpen((o) => !o);
        return;
      }
      const n = Number(e.key);
      if (n >= 1 && n <= NAV_ITEMS.length) {
        e.preventDefault();
        setPaletteOpen(false);
        setSection(NAV_ITEMS[n - 1].id);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  /* ───────────── Handlers (all read the latest state via ref) ───────────── */

  const withState = <A extends unknown[]>(fn: (s: DashboardState, ...a: A) => Promise<void>) =>
    async (...a: A) => {
      const s = stateRef.current;
      if (s) await fn(s, ...a);
    };

  const handleReserveChange = withState(async (s, gb: number) => setState(await updateSystemReserve(gb, s)));

  const handleCyclePin = withState(async (s, engineId: string, modelId: string, pin: PinPolicy) => {
    setState(await setModelPinPolicy(engineId, modelId, pin, s));
    showToast(`Priority set to ${pin} for ${modelId}`);
  });

  const handleLoadModel = withState(async (s, engineId: string, modelId: string) => {
    setBusyKey(`mod:${engineId}:${modelId}`);
    try {
      const { state: next, result } = await loadModelOnEngine(engineId, modelId, s);
      setState(next);
      showToast(result.message, result.ok ? "success" : "warn");
    } finally {
      setBusyKey(null);
    }
  });

  const runUnload = async (s: DashboardState, engineId: string, modelId: string | null, force: boolean) => {
    setBusyKey(modelId ? `mod:${engineId}:${modelId}` : `eng:${engineId}`);
    try {
      const { state: next, result } = await unloadModelOrEngine(engineId, modelId, force, s);
      setState(next);
      showToast(
        result.freedBytes > 0 ? `${result.message} · Freed ${formatBytes(result.freedBytes)}` : result.message,
        result.ok ? "success" : "warn"
      );
    } finally {
      setBusyKey(null);
    }
  };

  const handleGracefulUnload = withState(async (s, engineId: string, modelId: string | null) =>
    runUnload(s, engineId, modelId, false)
  );

  const handleConfirmForceKill = withState(async (s) => {
    if (!forceKillTarget) return;
    const { engineId, modelId } = forceKillTarget;
    setForceKillTarget(null);
    await runUnload(s, engineId, modelId, true);
  });

  const handleUnloadIdle = useCallback(async () => {
    const s = stateRef.current;
    if (!s) return;
    setBusyKey("idle");
    try {
      const { state: next, result } = await unloadIdleModels(s);
      setState(next);
      showToast(result.message, result.ok ? "success" : "warn");
    } finally {
      setBusyKey(null);
    }
  }, [showToast]);

  const handleConfirmPurge = async () => {
    setPurging(true);
    try {
      const res = await purgeMemory(purgeIncludePeers);
      setPurgeOpen(false);
      showToast(res.message, res.ok ? "success" : "warn");
      await loadState(false);
    } finally {
      setPurging(false);
    }
  };

  const handleSwitchProfile = withState(async (s, profileId: ProfilePreset["id"]) => {
    setState(await switchProfile(profileId, s));
    showToast(`Switched to ${s.profiles.find((p) => p.id === profileId)?.name ?? profileId} profile`);
  });

  const handleToggleRemote = withState(async (s, enabled: boolean) => {
    setState(await toggleGatewayRemote(enabled, s));
    showToast(enabled ? "Remote access enabled (API key required)" : "Gateway restricted to this Mac (127.0.0.1)");
  });

  const handleAutoEvictModeChange = withState(async (s, mode: AutoEvictMode) => {
    setState(await setAutoEvictMode(mode, s));
    showToast(mode === "idle_only" ? "Idle models will unload automatically" : "Auto-evict set to suggestions only");
  });

  const handleIdleTimeoutChange = withState(async (s, seconds: number) => {
    setState(await setIdleEvictSeconds(seconds, s));
    showToast(`Idle timeout set to ${Math.round(seconds / 60)} min`);
  });

  const handleCopyApiKey = async () => {
    const key = await getApiKey();
    if (!key) return showToast("No API key available to copy", "warn");
    try {
      await navigator.clipboard.writeText(key);
      showToast("API key copied to clipboard");
    } catch {
      showToast("Clipboard unavailable — copy the key manually", "warn");
    }
  };

  const handleRegenerateApiKey = async () => {
    const s = stateRef.current;
    if (!s) return;
    const { state: next, apiKey } = await regenerateApiKey(s);
    setState(next);
    if (!apiKey) return showToast("Failed to regenerate API key", "warn");
    try {
      await navigator.clipboard.writeText(apiKey);
      showToast("New API key generated and copied");
    } catch {
      showToast("New API key generated");
    }
  };

  const handleSaveAliases = async (aliases: RouteAlias[]) => {
    const s = stateRef.current;
    if (!s) return;
    setState(await saveAliases(aliases, s));
    showToast("Routing aliases saved");
  };

  const handleSetDefaultAlias = withState(async (s, aliasName: string, modelRef: string) => {
    const updated = (s.aliases ?? []).map((a) =>
      a.alias !== aliasName ? a : { ...a, candidates: [modelRef, ...a.candidates.filter((c) => c !== modelRef)] }
    );
    setState(await saveAliases(updated, s));
    showToast(`${modelRef} is now the default for “${aliasName}”`);
  });

  const handleDiscover = async (): Promise<DiscoveredService[]> => {
    const found = await discoverServices();
    showToast(`Scanned local ports — found ${found.length} service(s)`);
    return found;
  };

  const handleSaveCredential = async (engineId: string, secret: string) => {
    const res = await setUpstreamCredential(engineId, secret);
    showToast(res.message, res.ok ? "success" : "warn");
  };

  const handleAddPeer = async (peer: PeerNodeConfig, apiKey?: string) => {
    setCluster(await upsertPeerNode(peer, apiKey));
    showToast(`Saved “${peer.name}”`);
  };

  const handleRemovePeer = async (peerId: string) => {
    setCluster(await removePeerNode(peerId));
    showToast(`Removed “${peerId}”`);
  };

  const handleUnloadPeerModel = async (peerId: string, modelId: string) => {
    const res = await unloadPeerModel(peerId, modelId);
    showToast(res.message, res.ok ? "success" : "warn");
    await refreshCluster();
  };

  const handleDeleteAsset = async (path: string) => {
    const res = await deleteModelAsset(path);
    showToast(res.message, res.ok ? "success" : "warn");
    await refreshAssetsAndWorkers();
  };

  const handleStartWorker = async (id: string) => {
    const res = await startManagedWorker(id);
    showToast(res.message, res.ok ? "success" : "warn");
    await refreshAssetsAndWorkers();
  };

  const handleStopWorker = async (id: string) => {
    const res = await stopManagedWorker(id);
    showToast(res.message, res.ok ? "success" : "warn");
    await refreshAssetsAndWorkers();
  };

  const navigate = useCallback((id: SectionId) => setSection(id), []);
  const openPurge = useCallback(() => setPurgeOpen(true), []);
  const refreshAll = useCallback(() => void loadState(true), [loadState]);
  const searchMemory = useCallback((q: string) => {
    setMemoryQuery((prev) => ({ q, nonce: prev.nonce + 1 }));
    setSection("memory");
  }, []);
  const onAppearanceChanged = useCallback((label: string) => showToast(`Appearance: ${label}`), [showToast]);

  /* ───────────── Page header ───────────── */

  const refreshButton = (
    <IconButton
      label="Refresh"
      icon={<RefreshCw className={refreshing ? "animate-spin" : undefined} />}
      onClick={() => void loadState(true)}
    />
  );
  const purgeButton = (
    <Button variant="destructive-secondary" icon={<Flame />} onClick={openPurge}>
      Purge
    </Button>
  );

  const headerActions = (): React.ReactNode => {
    if (!state) return null;
    switch (section) {
      case "overview":
        return (
          <>
            {refreshButton}
            {purgeButton}
          </>
        );
      case "models":
        return (
          <>
            {refreshButton}
            {purgeButton}
          </>
        );
      case "devices":
        return <IconButton label="Refresh devices" icon={<RefreshCw />} onClick={() => void refreshCluster()} />;
      default:
        return null;
    }
  };

  const meta = PAGE_META[section];
  const subtitle =
    section === "overview" && state
      ? [state.hostname, state.chip].filter(Boolean).join(" · ")
      : meta.subtitle;

  const gatewayHttpBase = state ? getGatewayHttpBase(state) : "";

  /* ───────────── Pages ───────────── */

  const renderPage = () => {
    if (!state) return <LoadingShell />;
    switch (section) {
      case "overview":
        return (
          <OverviewPanel
            state={state}
            cluster={cluster}
            baseUrl={gatewayHttpBase}
            onNavigate={navigate}
            onUnloadIdle={() => void handleUnloadIdle()}
            unloadBusy={busyKey === "idle"}
            onSwitchProfile={(id) => void handleSwitchProfile(id)}
          />
        );
      case "memory":
        return (
          <MemoryPanel
            baseUrl={gatewayHttpBase}
            isPreviewMode={state.isPreviewMode}
            onNotify={showToast}
            initialQuery={memoryQuery.q}
            queryNonce={memoryQuery.nonce}
          />
        );
      case "models":
        return (
          <ModelsPanel
            tab={modelsTab}
            onTabChange={setModelsTab}
            engines={
              <>
                <MemoryTelemetryPanel
                  memory={state.memory}
                  onReserveChange={(gb) => void handleReserveChange(gb)}
                  onAutoEvictModeChange={(mode) => void handleAutoEvictModeChange(mode)}
                  onIdleTimeoutChange={(secs) => void handleIdleTimeoutChange(secs)}
                  onUnloadIdle={() => void handleUnloadIdle()}
                  busy={busyKey === "idle"}
                />
                <EngineGrid
                  engines={state.engines}
                  onCyclePin={(e, m, p) => void handleCyclePin(e, m, p)}
                  onGracefulUnload={(e, m) => void handleGracefulUnload(e, m)}
                  onRequestForceKill={(engineId, modelId, label) => setForceKillTarget({ engineId, modelId, label })}
                  busyKey={busyKey}
                />
              </>
            }
            library={
              <ModelLibrary
                engines={state.engines}
                aliases={state.aliases}
                busyKey={busyKey}
                onLoad={(e, m) => void handleLoadModel(e, m)}
                onUnload={(e, m) => void handleGracefulUnload(e, m)}
                onCyclePin={(e, m, p) => void handleCyclePin(e, m, p)}
                onSetDefaultAlias={(alias, ref) => void handleSetDefaultAlias(alias, ref)}
              />
            }
            disk={
              <AssetsPanel
                assets={assets}
                workers={workers}
                onRefresh={() => void refreshAssetsAndWorkers()}
                onDeleteAsset={handleDeleteAsset}
                onStartWorker={handleStartWorker}
                onStopWorker={handleStopWorker}
              />
            }
          />
        );
      case "playground":
        return (
          <Playground
            baseUrl={gatewayHttpBase}
            aliases={state.aliases}
            modelIds={state.gateway.models.map((m) => m.id)}
            isPreviewMode={state.isPreviewMode}
          />
        );
      case "devices":
        return (
          <ClusterPanel
            cluster={cluster}
            onRefresh={() => void refreshCluster()}
            onAddPeer={handleAddPeer}
            onRemovePeer={handleRemovePeer}
            onUnloadPeerModel={handleUnloadPeerModel}
          />
        );
      case "settings":
        return (
          <SettingsPanel
            section={settingsSection}
            onSectionChange={setSettingsSection}
            hostname={state.hostname}
            chip={state.chip}
            onNotify={showToast}
            routing={
              <RoutesPanel
                aliases={state.aliases}
                onSaveAliases={handleSaveAliases}
                onDiscover={handleDiscover}
                onSaveCredential={handleSaveCredential}
              />
            }
            gateway={
              <GatewayPanel
                gateway={state.gateway}
                logs={logs}
                onRefreshLogs={() => void refreshLogs()}
                onToggleRemote={(enabled) => void handleToggleRemote(enabled)}
                onCopyApiKey={handleCopyApiKey}
                onRegenerateApiKey={handleRegenerateApiKey}
              />
            }
            privacy={
              <MemoryPrivacySection baseUrl={gatewayHttpBase} isPreviewMode={state.isPreviewMode} onNotify={showToast} />
            }
          />
        );
    }
  };

  const hasPeers = (cluster?.peers.length ?? 0) > 0;

  return (
    <div className="flex h-full bg-canvas text-label">
      <Sidebar active={section} onSelect={navigate} onOpenPalette={() => setPaletteOpen(true)} state={state} />

      <main className="flex min-w-0 flex-1 flex-col">
        {/* Toolbar strip: window drag area aligned with the traffic lights */}
        <div data-tauri-drag-region className="drag-region h-[28px] shrink-0" />
        <div className="min-h-0 flex-1 overflow-y-auto">
          <div className="mx-auto flex w-full max-w-[1280px] flex-col gap-6 px-8 pb-10 pt-2">
            <div data-tauri-drag-region className="drag-region">
              <PageHeader title={meta.title} subtitle={subtitle} actions={headerActions()} />
            </div>
            {renderPage()}
          </div>
        </div>
      </main>

      <CommandPalette
        open={paletteOpen}
        onClose={() => setPaletteOpen(false)}
        onNavigate={navigate}
        onUnloadIdle={() => void handleUnloadIdle()}
        onPurge={openPurge}
        onSearchMemory={searchMemory}
        onRefresh={refreshAll}
        onAppearanceChanged={onAppearanceChanged}
      />

      <ConfirmDialog
        open={purgeOpen}
        destructive
        icon={<Flame />}
        title="Purge model memory?"
        message="Unloads every resident model that isn’t pinned. Running requests on those models will be interrupted."
        confirmLabel="Purge"
        busy={purging}
        onConfirm={() => void handleConfirmPurge()}
        onCancel={() => setPurgeOpen(false)}
      >
        {hasPeers && (
          <div className="rounded-control bg-fill px-3 py-2">
            <Checkbox
              checked={purgeIncludePeers}
              onChange={setPurgeIncludePeers}
              label="Also purge models on other online Macs"
            />
          </div>
        )}
      </ConfirmDialog>

      <ConfirmDialog
        open={!!forceKillTarget}
        destructive
        title="Force quit this engine process?"
        message="Active generations and unsaved work in the engine will be lost. Prefer Unload when possible."
        confirmLabel="Force Quit"
        onConfirm={() => void handleConfirmForceKill()}
        onCancel={() => setForceKillTarget(null)}
      >
        {forceKillTarget && (
          <div className="truncate rounded-control bg-fill px-3 py-2 text-center font-mono text-callout text-label">
            {forceKillTarget.label}
          </div>
        )}
      </ConfirmDialog>

      <Toast toast={toast} onDismiss={() => setToast(null)} />
    </div>
  );
}
