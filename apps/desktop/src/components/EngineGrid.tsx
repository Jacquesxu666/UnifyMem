import React, { useState } from "react";
import {
  Cpu,
  Pin,
  Search,
  Power,
  OctagonX,
  Sparkles,
  Server,
  Layers,
  Mic,
  Terminal,
  Boxes,
} from "lucide-react";
import type { EngineInstance, EngineKind, PinPolicy, ResidentModel } from "../types";
import { formatBytes } from "../api";
import {
  Badge,
  Button,
  Card,
  ConfirmDialog,
  EmptyState,
  Input,
  SegmentedControl,
  Section,
  StatusDot,
  cn,
  type Tone,
} from "./ui";

interface EngineGridProps {
  engines: EngineInstance[];
  onCyclePin: (engineId: string, modelId: string, next: PinPolicy) => void;
  onGracefulUnload: (engineId: string, modelId: string | null) => void;
  onRequestForceKill: (engineId: string, modelId: string | null, label: string) => void;
  busyKey: string | null;
}

const PIN_ORDER: PinPolicy[] = ["pinned", "high", "normal", "idle"];

const PIN_META: Record<PinPolicy, { label: string; tone: Tone }> = {
  pinned: { label: "Pinned", tone: "accent" },
  high: { label: "High", tone: "success" },
  normal: { label: "Normal", tone: "neutral" },
  idle: { label: "Idle", tone: "warning" },
};

/** Same residency rule as the Model Library: explicit flag first, else anything not "on-disk". */
function isResident(m: ResidentModel): boolean {
  return m.resident ?? m.lastUsedAgo !== "on-disk";
}

function nextPin(current: PinPolicy): PinPolicy {
  const idx = PIN_ORDER.indexOf(current);
  return PIN_ORDER[(idx + 1) % PIN_ORDER.length];
}

function engineIcon(kind: EngineKind): { icon: React.ReactNode; bg: string } {
  switch (kind) {
    case "ollama":
      return { icon: <Terminal />, bg: "bg-label-2" };
    case "mlx":
    case "omlx":
      return { icon: <Cpu />, bg: "bg-indigo" };
    case "comfyui":
      return { icon: <Layers />, bg: "bg-purple" };
    case "lmstudio":
      return { icon: <Sparkles />, bg: "bg-teal" };
    case "llama_server":
    case "openai_compat":
      return { icon: <Server />, bg: "bg-accent" };
    case "whisper_server":
    case "custom_worker":
    default:
      return { icon: <Mic />, bg: "bg-warning" };
  }
}

const STATUS_TONE: Record<EngineInstance["status"], Tone> = {
  running: "success",
  idle: "warning",
  starting: "accent",
  offline: "neutral",
};

export const EngineGrid: React.FC<EngineGridProps> = ({
  engines,
  onCyclePin,
  onGracefulUnload,
  onRequestForceKill,
  busyKey,
}) => {
  const [query, setQuery] = useState("");
  const [statusFilter, setStatusFilter] = useState<"all" | "active" | "offline">("all");
  const [releaseAllTarget, setReleaseAllTarget] = useState<EngineInstance | null>(null);

  const filtered = engines.filter((eng) => {
    const matchesStatus =
      statusFilter === "all"
        ? true
        : statusFilter === "active"
          ? eng.status === "running" || eng.status === "idle"
          : eng.status === "offline";
    if (!matchesStatus) return false;
    if (!query.trim()) return true;
    const q = query.toLowerCase();
    return (
      eng.name.toLowerCase().includes(q) ||
      String(eng.port).includes(q) ||
      eng.kind.toLowerCase().includes(q) ||
      eng.models.some((m) => m.name.toLowerCase().includes(q))
    );
  });

  const activeCount = engines.filter((e) => e.status !== "offline").length;
  const modelCount = engines.reduce((s, e) => s + e.models.length, 0);
  const residentCount = engines.reduce((s, e) => s + e.models.filter(isResident).length, 0);
  const onDiskCount = Math.max(0, modelCount - residentCount);

  return (
    <Section
      title="Engines"
      description={
        <span className="tabular-nums">
          {activeCount} online · {residentCount} loaded · {onDiskCount} on disk
        </span>
      }
      actions={
        <>
          <Input
            size="sm"
            className="w-52"
            leadingIcon={<Search />}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Filter engine, port, model"
          />
          <SegmentedControl
            size="sm"
            value={statusFilter}
            onChange={setStatusFilter}
            options={[
              { value: "all", label: "All" },
              { value: "active", label: "Active" },
              { value: "offline", label: "Offline" },
            ]}
          />
        </>
      }
    >
      {engines.length === 0 ? (
        <Card>
          <EmptyState
            icon={<Boxes />}
            title="No engines detected"
            description="UnifyMem looks for Ollama, MLX, LM Studio, llama.cpp and ComfyUI on their default ports. Start one, then refresh."
          />
        </Card>
      ) : filtered.length === 0 ? (
        <Card>
          <EmptyState
            icon={<Search />}
            title="No matches"
            description="No engine or model matches the current filter."
            action={
              <Button
                size="sm"
                variant="plain"
                onClick={() => {
                  setQuery("");
                  setStatusFilter("all");
                }}
              >
                Clear filter
              </Button>
            }
          />
        </Card>
      ) : (
        <div className="grid grid-cols-1 gap-3 xl:grid-cols-2">
          {filtered.map((engine) => {
            const isOnline = engine.status !== "offline";
            const engBusy = busyKey === `eng:${engine.id}`;
            const ico = engineIcon(engine.kind);
            return (
              <Card key={engine.id} padding="none" className={cn("flex flex-col", !isOnline && "opacity-70")}>
                <div className="flex items-start justify-between gap-3 px-4 pb-3 pt-3.5">
                  <div className="flex min-w-0 items-start gap-3">
                    <span
                      className={cn(
                        "flex h-7 w-7 shrink-0 items-center justify-center rounded-[7px] text-white [&_svg]:h-4 [&_svg]:w-4 [&_svg]:stroke-[1.75]",
                        isOnline ? ico.bg : "bg-label-3"
                      )}
                    >
                      {ico.icon}
                    </span>
                    <div className="min-w-0">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="text-headline text-label">{engine.name}</span>
                        <Badge tone={STATUS_TONE[engine.status]} dot className="capitalize">
                          {engine.status}
                        </Badge>
                      </div>
                      <div className="mt-0.5 flex items-center gap-1.5 truncate text-caption text-label-2">
                        <span className="font-mono tabular-nums">:{engine.port}</span>
                        {engine.pid ? <span className="tabular-nums">· PID {engine.pid}</span> : null}
                        {engine.description && <span className="truncate">· {engine.description}</span>}
                      </div>
                    </div>
                  </div>
                  <div className="shrink-0 text-right">
                    <div className="text-headline tabular-nums text-label">
                      {engine.rssBytes > 0 ? formatBytes(engine.rssBytes) : "—"}
                    </div>
                    <div className="text-footnote text-label-3">Memory</div>
                  </div>
                </div>

                <div className="flex-1 border-t border-separator">
                  {engine.models.length > 0 ? (
                    <div className="[&>*+*]:shadow-[inset_0_0.5px_0_var(--separator)]">
                      {engine.models.map((model) => (
                        <ModelRow
                          key={model.id}
                          engine={engine}
                          model={model}
                          busy={busyKey === `mod:${engine.id}:${model.id}`}
                          onCyclePin={() => onCyclePin(engine.id, model.id, nextPin(model.pinPolicy))}
                          onGracefulUnload={() => onGracefulUnload(engine.id, model.id)}
                          onForceKill={() =>
                            onRequestForceKill(engine.id, model.id, `${engine.name} · ${model.name}`)
                          }
                        />
                      ))}
                    </div>
                  ) : (
                    <div className="px-4 py-3 text-caption text-label-2">
                      {isOnline
                        ? "Nothing loaded. Load a model from the Library or send a request through the gateway."
                        : `Not running on port ${engine.port}. Start the engine and UnifyMem will detect it.`}
                    </div>
                  )}
                </div>

                {isOnline && (
                  <div className="flex items-center justify-between gap-2 border-t border-separator px-4 py-2">
                    <span className="truncate text-caption text-label-3">
                      {engine.supportsGracefulUnload
                        ? "Supports graceful unload"
                        : "No unload API · terminates the process"}
                    </span>
                    <div className="flex items-center gap-1.5">
                      {engine.supportsGracefulUnload && engine.models.length > 0 && (
                        <Button
                          size="sm"
                          variant="secondary"
                          icon={<Power />}
                          loading={engBusy}
                          onClick={() => setReleaseAllTarget(engine)}
                        >
                          Release All
                        </Button>
                      )}
                      <Button
                        size="sm"
                        variant="destructive-secondary"
                        icon={<OctagonX />}
                        disabled={engBusy}
                        onClick={() =>
                          onRequestForceKill(engine.id, null, `${engine.name} (PID ${engine.pid ?? "—"})`)
                        }
                      >
                        Force Kill
                      </Button>
                    </div>
                  </div>
                )}
              </Card>
            );
          })}
        </div>
      )}

      <ConfirmDialog
        open={!!releaseAllTarget}
        title={`Release all models on ${releaseAllTarget?.name ?? ""}?`}
        message="Every loaded model on this engine will be unloaded, including Pinned ones. Requests in flight may fail."
        confirmLabel="Release All"
        destructive
        icon={<Power />}
        onCancel={() => setReleaseAllTarget(null)}
        onConfirm={() => {
          if (releaseAllTarget) onGracefulUnload(releaseAllTarget.id, null);
          setReleaseAllTarget(null);
        }}
      />
    </Section>
  );
};

interface ModelRowProps {
  engine: EngineInstance;
  model: ResidentModel;
  busy: boolean;
  onCyclePin: () => void;
  onGracefulUnload: () => void;
  onForceKill: () => void;
}

const ModelRow: React.FC<ModelRowProps> = ({ engine, model, busy, onCyclePin, onGracefulUnload, onForceKill }) => {
  const pinMeta = PIN_META[model.pinPolicy];
  const active = model.activeRequests > 0;
  return (
    <div className="flex items-center gap-3 px-4 py-2 transition-colors hover:bg-fill">
      <StatusDot tone={isResident(model) ? "success" : "neutral"} pulse={active} title={isResident(model) ? "Loaded in memory" : "On disk"} />
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-1.5">
          <span className="truncate text-body text-label">{model.name}</span>
          {model.quant && <Badge>{model.quant}</Badge>}
          {active && <Badge tone="success">{model.activeRequests} req</Badge>}
        </div>
        <div className="mt-0.5 text-caption tabular-nums text-label-2">
          {formatBytes(model.footprintBytes)}
          {model.contextLength ? ` · ${(model.contextLength / 1024).toFixed(0)}k ctx` : ""} · {model.lastUsedAgo}
        </div>
      </div>
      <button
        type="button"
        onClick={onCyclePin}
        title="Eviction priority — click to cycle Pinned → High → Normal → Idle"
        className="no-drag rounded-[5px] transition-opacity hover:opacity-80"
      >
        <Badge tone={pinMeta.tone} icon={<Pin />}>
          {pinMeta.label}
        </Badge>
      </button>
      {engine.supportsGracefulUnload ? (
        <Button size="sm" variant="secondary" loading={busy} onClick={onGracefulUnload} title="Unload via engine API">
          Release
        </Button>
      ) : (
        <Button
          size="sm"
          variant="destructive-secondary"
          disabled={busy}
          onClick={onForceKill}
          title="No native unload API — terminates the process after confirmation"
        >
          Release
        </Button>
      )}
    </div>
  );
};
