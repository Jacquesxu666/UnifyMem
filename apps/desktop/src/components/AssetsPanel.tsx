import React, { useState } from "react";
import {
  HardDrive,
  RefreshCw,
  Trash2,
  Play,
  Square,
  Terminal,
  Copy,
  ChevronDown,
  ChevronRight,
  Cpu,
} from "lucide-react";
import type { AssetInventory, ManagedWorkerStatus } from "../types";
import { formatBytes } from "../api";
import {
  Badge,
  Button,
  Card,
  ConfirmDialog,
  EmptyState,
  Section,
  SegmentedControl,
  Skeleton,
  StackedBar,
  StatusDot,
  Table,
  TBody,
  TD,
  TH,
  THead,
  TR,
} from "./ui";

interface AssetsPanelProps {
  assets: AssetInventory | null;
  workers: ManagedWorkerStatus[];
  onRefresh: () => void;
  onDeleteAsset: (path: string) => Promise<void>;
  onStartWorker: (id: string) => Promise<void>;
  onStopWorker: (id: string) => Promise<void>;
}

const SOURCE_COLORS: Record<string, string> = {
  ollama: "bg-accent",
  huggingface: "bg-indigo",
  comfyui: "bg-purple",
  lmstudio: "bg-teal",
  custom: "bg-warning",
};

const SOURCE_LABELS: Record<string, string> = {
  ollama: "Ollama",
  huggingface: "Hugging Face",
  comfyui: "ComfyUI",
  lmstudio: "LM Studio",
  custom: "Custom",
};

const sourceLabel = (s: string) => SOURCE_LABELS[s] ?? s;

function formatUptime(secs: number): string {
  if (secs < 60) return `${secs}s`;
  const m = Math.floor(secs / 60);
  if (m < 60) return `${m}m`;
  const h = Math.floor(m / 60);
  return `${h}h ${m % 60}m`;
}

export const AssetsPanel: React.FC<AssetsPanelProps> = ({
  assets,
  workers,
  onRefresh,
  onDeleteAsset,
  onStartWorker,
  onStopWorker,
}) => {
  const [confirmPath, setConfirmPath] = useState<string | null>(null);
  const [confirmStop, setConfirmStop] = useState<ManagedWorkerStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [pendingWorker, setPendingWorker] = useState<string | null>(null);
  const [openLogs, setOpenLogs] = useState<Record<string, boolean>>({});
  const [sourceFilter, setSourceFilter] = useState<string>("all");

  const sources = assets ? Object.keys(assets.bySource) : [];
  const filteredAssets = assets
    ? assets.assets.filter((a) => (sourceFilter === "all" ? true : a.source === sourceFilter))
    : [];
  const confirmAsset = assets?.assets.find((a) => a.path === confirmPath) ?? null;

  const doDelete = async () => {
    if (!confirmPath) return;
    setBusy(true);
    try {
      await onDeleteAsset(confirmPath);
      setConfirmPath(null);
    } finally {
      setBusy(false);
    }
  };

  const doStop = async () => {
    if (!confirmStop) return;
    setBusy(true);
    try {
      await onStopWorker(confirmStop.id);
      setConfirmStop(null);
    } finally {
      setBusy(false);
    }
  };

  const doStart = async (id: string) => {
    setPendingWorker(id);
    try {
      await onStartWorker(id);
    } finally {
      setPendingWorker(null);
    }
  };

  return (
    <div className="flex flex-col gap-6">
      {/* Managed workers */}
      <Section
        title="Managed Workers"
        description={
          <>
            Supervised local runtimes such as <code className="font-mono">llama-server</code>,{" "}
            <code className="font-mono">mlx_lm.server</code> and <code className="font-mono">whisper-server</code>.
          </>
        }
        actions={
          <Button size="sm" icon={<RefreshCw strokeWidth={1.5} />} onClick={onRefresh}>
            Refresh
          </Button>
        }
      >
        {workers.length === 0 ? (
          <Card padding="none">
            <EmptyState
              icon={<Cpu strokeWidth={1.5} />}
              title="No managed workers"
              description={
                <>
                  Define workers under <code className="font-mono">[[workers]]</code> in{" "}
                  <code className="font-mono">config.toml</code> to let UnifyMem start, stop and watch local inference
                  servers.
                </>
              }
            />
          </Card>
        ) : (
          <div className="grid grid-cols-1 gap-3 lg:grid-cols-2 2xl:grid-cols-3">
            {workers.map((w) => {
              const expanded = Boolean(openLogs[w.id]);
              return (
                <Card key={w.id} padding="md" className="flex flex-col gap-3">
                  <div className="flex items-start justify-between gap-2">
                    <div className="min-w-0">
                      <div className="flex items-center gap-2">
                        <StatusDot tone={w.running ? "success" : "neutral"} />
                        <span className="truncate text-headline text-label">{w.name}</span>
                      </div>
                      <div className="mt-0.5 font-mono text-caption tabular-nums text-label-2">
                        :{w.port}
                        {w.pid ? ` · PID ${w.pid}` : ""}
                        {w.running ? ` · up ${formatUptime(w.uptimeSecs)}` : " · stopped"}
                      </div>
                    </div>
                    {w.running ? (
                      <Button
                        size="sm"
                        variant="destructive-secondary"
                        icon={<Square strokeWidth={1.5} />}
                        onClick={() => setConfirmStop(w)}
                      >
                        Stop
                      </Button>
                    ) : (
                      <Button
                        size="sm"
                        icon={<Play strokeWidth={1.5} />}
                        loading={pendingWorker === w.id}
                        onClick={() => void doStart(w.id)}
                      >
                        Start
                      </Button>
                    )}
                  </div>

                  <div
                    className="truncate rounded-[6px] bg-surface-2 px-2.5 py-1.5 font-mono text-caption text-label-2"
                    title={w.command}
                  >
                    {w.command}
                  </div>

                  {w.recentLogs.length > 0 && (
                    <div>
                      <button
                        type="button"
                        onClick={() => setOpenLogs((prev) => ({ ...prev, [w.id]: !expanded }))}
                        className="inline-flex items-center gap-1 text-caption font-medium text-label-2 hover:text-label"
                      >
                        {expanded ? (
                          <ChevronDown className="h-3 w-3" strokeWidth={1.5} />
                        ) : (
                          <ChevronRight className="h-3 w-3" strokeWidth={1.5} />
                        )}
                        <Terminal className="h-3 w-3" strokeWidth={1.5} />
                        Logs <span className="tabular-nums">({w.recentLogs.length})</span>
                      </button>
                      {expanded && (
                        <pre className="mt-1.5 max-h-32 overflow-y-auto whitespace-pre-wrap break-all rounded-[6px] bg-surface-2 p-2 font-mono text-caption leading-relaxed text-label-2">
                          {w.recentLogs.join("\n")}
                        </pre>
                      )}
                    </div>
                  )}
                </Card>
              );
            })}
          </div>
        )}
      </Section>

      {/* Disk assets */}
      <Section
        title="Model Files on Disk"
        description="Read-only scan of Ollama, Hugging Face, ComfyUI and LM Studio weights."
        actions={
          assets && (
            <>
              <Badge tone="neutral">
                <span className="tabular-nums">
                  {formatBytes(assets.totalBytes)} · {assets.totalCount} items
                </span>
              </Badge>
              {assets.duplicateReclaimableBytes > 0 && (
                <Badge tone="warning" icon={<Copy strokeWidth={1.5} />}>
                  <span className="tabular-nums">{formatBytes(assets.duplicateReclaimableBytes)} reclaimable</span>
                </Badge>
              )}
            </>
          )
        }
      >
        <Card padding="none">
          {!assets ? (
            <div className="flex flex-col gap-3 p-4">
              <Skeleton className="h-2.5 w-full" />
              <Skeleton className="h-6 w-64" />
              <Skeleton className="h-32 w-full" />
            </div>
          ) : (
            <>
              {assets.totalBytes > 0 && (
                <div className="flex flex-col gap-3 p-4">
                  <StackedBar
                    total={assets.totalBytes}
                    height={8}
                    legend
                    format={(v) => formatBytes(v)}
                    segments={sources.map((src) => ({
                      value: assets.bySource[src] ?? 0,
                      className: SOURCE_COLORS[src] ?? "bg-label-3",
                      label: sourceLabel(src),
                    }))}
                  />
                  {sources.length > 1 && (
                    <SegmentedControl
                      size="sm"
                      aria-label="Filter by source"
                      value={sourceFilter}
                      onChange={setSourceFilter}
                      options={[
                        { value: "all", label: "All" },
                        ...sources.map((src) => ({ value: src, label: sourceLabel(src) })),
                      ]}
                    />
                  )}
                </div>
              )}

              {filteredAssets.length === 0 ? (
                <EmptyState
                  icon={<HardDrive strokeWidth={1.5} />}
                  title={sourceFilter === "all" ? "No model files found" : `No ${sourceLabel(sourceFilter)} files`}
                  description={
                    sourceFilter === "all"
                      ? "UnifyMem scans the default Ollama, Hugging Face, ComfyUI and LM Studio folders. Download a model or add scan directories in config.toml, then rescan."
                      : "Choose another source above to see its files."
                  }
                  action={
                    sourceFilter === "all" ? (
                      <Button icon={<RefreshCw strokeWidth={1.5} />} onClick={onRefresh}>
                        Rescan
                      </Button>
                    ) : (
                      <Button onClick={() => setSourceFilter("all")}>Show all</Button>
                    )
                  }
                />
              ) : (
                <div className="px-1 pb-1 shadow-[inset_0_0.5px_0_var(--separator)]">
                  <Table className="table-fixed">
                    <THead>
                      <tr>
                        <TH>Name</TH>
                        <TH className="w-28">Source</TH>
                        <TH className="w-28">Format</TH>
                        <TH numeric className="w-24">
                          Size
                        </TH>
                        <TH className="w-12" />
                      </tr>
                    </THead>
                    <TBody>
                      {filteredAssets.map((a) => (
                        <TR key={a.id} interactive className="group">
                          <TD className="py-1.5">
                            <div className="flex min-w-0 items-center gap-1.5">
                              <span className="truncate font-mono text-callout">{a.name}</span>
                              {a.duplicateGroup && <Badge tone="warning">Duplicate</Badge>}
                            </div>
                            <div className="truncate font-mono text-caption text-label-3" title={a.path}>
                              {a.path}
                            </div>
                          </TD>
                          <TD muted className="text-callout">
                            <span className="inline-flex items-center gap-1.5">
                              <span className={`h-2 w-2 rounded-[3px] ${SOURCE_COLORS[a.source] ?? "bg-label-3"}`} />
                              {sourceLabel(a.source)}
                            </span>
                          </TD>
                          <TD muted className="font-mono text-caption">
                            {a.format}
                          </TD>
                          <TD numeric className="whitespace-nowrap text-callout">
                            {formatBytes(a.sizeBytes)}
                          </TD>
                          <TD className="text-right">
                            <button
                              type="button"
                              aria-label={`Delete ${a.name}`}
                              title="Delete from disk"
                              onClick={() => setConfirmPath(a.path)}
                              className="inline-flex h-6 w-6 items-center justify-center rounded-[6px] text-label-3 opacity-0 transition hover:bg-danger/10 hover:text-danger focus-visible:opacity-100 group-hover:opacity-100"
                            >
                              <Trash2 className="h-3.5 w-3.5" strokeWidth={1.5} />
                            </button>
                          </TD>
                        </TR>
                      ))}
                    </TBody>
                  </Table>
                </div>
              )}
            </>
          )}
        </Card>
      </Section>

      <ConfirmDialog
        open={confirmPath !== null}
        destructive
        busy={busy}
        icon={<Trash2 />}
        title={`Delete ${confirmAsset?.name ?? "this file"}?`}
        message={
          <>
            {confirmAsset && <span className="tabular-nums">{formatBytes(confirmAsset.sizeBytes)} · </span>}
            The file is permanently removed from disk. Apps that use it will need to download it again.
          </>
        }
        confirmLabel="Delete"
        onConfirm={() => void doDelete()}
        onCancel={() => setConfirmPath(null)}
      >
        {confirmPath && (
          <div className="break-all rounded-[6px] bg-surface-2 px-2.5 py-1.5 font-mono text-caption text-label-2">
            {confirmPath}
          </div>
        )}
      </ConfirmDialog>

      <ConfirmDialog
        open={confirmStop !== null}
        destructive
        busy={busy}
        icon={<Square />}
        title={`Stop ${confirmStop?.name ?? "worker"}?`}
        message="The process is terminated and its models are unloaded. Requests routed to it will fall back or fail until it is started again."
        confirmLabel="Stop"
        onConfirm={() => void doStop()}
        onCancel={() => setConfirmStop(null)}
      />
    </div>
  );
};
