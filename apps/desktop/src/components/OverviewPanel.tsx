import React, { useEffect, useMemo, useState } from "react";
import { ArrowDownToLine, ArrowRight, Boxes, Brain, Monitor, Sparkles } from "lucide-react";
import type { ClusterSnapshot, DashboardState, ProfilePreset } from "../types";
import { formatBytes } from "../api";
import type { SectionId } from "./Sidebar";
import { pressureTone } from "./Sidebar";
import {
  Badge,
  Button,
  Card,
  EmptyState,
  ProgressBar,
  Section,
  SegmentedControl,
  SkeletonText,
  StackedBar,
  Stat,
  StatusDot,
} from "./ui";

interface OverviewPanelProps {
  state: DashboardState;
  cluster: ClusterSnapshot | null;
  baseUrl: string;
  onNavigate: (id: SectionId) => void;
  onUnloadIdle: () => void;
  unloadBusy: boolean;
  onSwitchProfile: (id: ProfilePreset["id"]) => void;
}

const GB = 1024 ** 3;
const gb = (b: number, d = 1) => (b / GB).toFixed(d);

const PREVIEW_BRIEF = `Today you worked mostly on the UnifyMem desktop redesign and reviewed two pull requests.
Open loops: renew the car insurance before Friday; reply to the school newsletter.
Frequently used models: qwen3-coder (chat), whisper-large (speech).`;

/** Strip common markdown syntax for a compact plain-text excerpt. */
function excerpt(md: string, maxLines = 6): string[] {
  return md
    .split("\n")
    .map((l) =>
      l
        .replace(/^#{1,6}\s+/, "")
        .replace(/^\s*[-*+]\s+/, "• ")
        .replace(/\*\*(.+?)\*\*/g, "$1")
        .replace(/`([^`]+)`/g, "$1")
        .replace(/\[(.+?)\]\(.+?\)/g, "$1")
        .trim()
    )
    .filter(Boolean)
    .slice(0, maxLines);
}

export const OverviewPanel: React.FC<OverviewPanelProps> = ({
  state,
  cluster,
  baseUrl,
  onNavigate,
  onUnloadIdle,
  unloadBusy,
  onSwitchProfile,
}) => {
  const m = state.memory;
  const [brief, setBrief] = useState<string | null>(null);
  const [briefError, setBriefError] = useState(false);

  useEffect(() => {
    if (state.isPreviewMode) {
      setBrief(PREVIEW_BRIEF);
      return;
    }
    let cancelled = false;
    fetch(`${baseUrl}/v1/unify/memory/brief`)
      .then((r) => (r.ok ? r.json() : Promise.reject(new Error(String(r.status)))))
      .then((b) => {
        if (!cancelled) setBrief(typeof b?.markdown === "string" ? b.markdown : "");
      })
      .catch(() => {
        if (!cancelled) {
          setBriefError(true);
          setBrief("");
        }
      });
    return () => {
      cancelled = true;
    };
  }, [baseUrl, state.isPreviewMode]);

  const resident = useMemo(
    () =>
      state.engines
        .flatMap((e) =>
          e.models
            .filter((md) => md.resident !== false && md.footprintBytes > 0)
            .map((md) => ({ ...md, engineName: e.name, engineStatus: e.status }))
        )
        .sort((a, b) => b.footprintBytes - a.footprintBytes),
    [state.engines]
  );

  const otherUsed = Math.max(0, m.usedBytes - m.modelPoolBytes - m.compressedBytes);
  // Whatever is neither "used" nor "free" (file cache, inactive/speculative pages).
  const cached = Math.max(0, m.totalBytes - m.usedBytes - m.freeBytes);
  const tone = pressureTone(m.pressure);
  const pressureLabel = m.pressure === "critical" ? "Critical" : m.pressure === "elevated" ? "Elevated" : "Normal";
  const budgetBytes = m.modelBudgetGb * GB;

  const lines = brief ? excerpt(brief) : [];

  return (
    <div className="flex flex-col gap-6">
      {/* Memory pool */}
      <Card padding="lg" className="flex flex-col gap-5">
        <div className="flex items-start justify-between gap-4">
          <div>
            <div className="text-headline text-label">Unified Memory</div>
            <div className="mt-0.5 text-callout text-label-2">
              {formatBytes(m.usedBytes)} of {formatBytes(m.totalBytes, 0)} in use
            </div>
          </div>
          <Badge tone={tone} dot>
            {pressureLabel} pressure
          </Badge>
        </div>
        <StackedBar
          total={m.totalBytes}
          height={12}
          legend
          format={(v) => `${gb(v)} GB`}
          segments={[
            { value: m.modelPoolBytes, className: "bg-accent", label: "Models" },
            { value: otherUsed, className: "bg-indigo/70", label: "Apps & system" },
            { value: m.compressedBytes, className: "bg-purple/60", label: "Compressed" },
            ...(cached > 0.05 * GB ? [{ value: cached, className: "bg-label-3/50", label: "Cached" }] : []),
            { value: m.freeBytes, className: "bg-fill", label: "Free" },
          ]}
        />
        <div className="grid grid-cols-2 gap-4 border-t border-separator pt-4 md:grid-cols-4">
          <Stat label="Used" value={gb(m.usedBytes)} unit="GB" hint={`${Math.round((m.usedBytes / Math.max(1, m.totalBytes)) * 100)}% of total`} />
          <Stat label="Model pool" value={gb(m.modelPoolBytes)} unit="GB" hint={`Budget ${m.modelBudgetGb} GB`} />
          <Stat label="Available" value={gb(m.freeBytes)} unit="GB" hint={`Reserve ${m.systemReserveGb} GB for macOS`} />
          <Stat
            label="Swap"
            value={gb(m.swapUsedBytes)}
            unit="GB"
            tone={m.swapUsedBytes > 3 * GB ? "warning" : undefined}
            hint={
              m.swapUsedBytes >= 1 * GB && m.pressure !== "nominal"
                ? "Consider unloading idle models"
                : m.swapUsedBytes > 0.05 * GB
                  ? "Light swap activity"
                  : "No swap used"
            }
          />
        </div>
        {budgetBytes > 0 && (
          <div className="flex items-center gap-3">
            <span className="w-28 shrink-0 text-caption text-label-2">Model budget</span>
            <ProgressBar value={m.modelPoolBytes} max={budgetBytes} tone={m.modelPoolBytes > budgetBytes ? "danger" : "accent"} height={4} />
            <span className="w-24 shrink-0 text-right text-caption tabular-nums text-label-2">
              {gb(m.modelPoolBytes)} / {m.modelBudgetGb} GB
            </span>
          </div>
        )}
      </Card>

      <div className="grid grid-cols-1 gap-6 lg:grid-cols-2">
        {/* Quick actions */}
        <Section
          title="Quick Actions"
          actions={
            <Button size="sm" variant="plain" onClick={() => onNavigate("models")}>
              Manage Models
            </Button>
          }
        >
          <Card className="flex flex-col gap-4">
            <div className="flex flex-col gap-2">
              <span className="text-caption font-medium text-label-2">Profile</span>
              <SegmentedControl
                fullWidth
                value={state.activeProfileId}
                onChange={(id) => onSwitchProfile(id)}
                options={state.profiles.map((p) => ({ value: p.id, label: p.name }))}
              />
              <span className="text-caption text-label-3">
                {state.profiles.find((p) => p.id === state.activeProfileId)?.tagline}
              </span>
            </div>
            <div className="flex flex-wrap gap-2 border-t border-separator pt-4">
              <Button icon={<ArrowDownToLine />} onClick={onUnloadIdle} loading={unloadBusy}>
                Unload Idle
              </Button>
              <Button icon={<Sparkles />} onClick={() => onNavigate("playground")}>
                Open Playground
              </Button>
            </div>
          </Card>
        </Section>

        {/* Cluster */}
        <Section
          title="Devices"
          actions={
            <Button size="sm" variant="plain" onClick={() => onNavigate("devices")}>
              Show All
            </Button>
          }
        >
          <Card padding="none" className="flex flex-col">
            {cluster ? (
              <>
                <div className="grid grid-cols-3 gap-4 p-4">
                  <Stat label="Online" value={`${cluster.summary.onlineCount}/${cluster.summary.nodeCount}`} unit="Macs" />
                  <Stat label="Total memory" value={Math.round(cluster.summary.totalBytes / GB)} unit="GB" />
                  <Stat label="Free" value={Math.round(cluster.summary.freeBytes / GB)} unit="GB" />
                </div>
                <div className="border-t border-separator">
                  {[cluster.localNode, ...cluster.peers].slice(0, 4).map((n, i) => (
                    <div key={n.id} className={`flex items-center gap-3 px-4 py-2 ${i > 0 ? "border-t border-separator" : ""}`}>
                      <Monitor className="h-4 w-4 shrink-0 stroke-[1.5] text-label-2" />
                      <span className="min-w-0 flex-1 truncate text-body text-label">
                        {n.name}
                        {i === 0 && <span className="ml-1.5 text-caption text-label-3">This Mac</span>}
                      </span>
                      <span className="text-caption tabular-nums text-label-2">
                        {n.online ? `${gb(n.usedBytes, 0)} / ${gb(n.totalBytes, 0)} GB` : "Offline"}
                      </span>
                      <StatusDot tone={n.online ? pressureTone(n.pressure) : "neutral"} />
                    </div>
                  ))}
                </div>
              </>
            ) : (
              <div className="p-4">
                <SkeletonText lines={3} />
              </div>
            )}
          </Card>
        </Section>

        {/* Active models */}
        <Section
          title={
            <>
              Resident Models
              {resident.length > 0 && (
                <span className="ml-1.5 font-normal text-label-2">
                  {resident.length} loaded · {formatBytes(m.modelPoolBytes)}
                </span>
              )}
            </>
          }
          actions={
            <Button size="sm" variant="plain" onClick={() => onNavigate("models")}>
              Manage
            </Button>
          }
        >
          <Card padding="none">
            {resident.length === 0 ? (
              <EmptyState
                icon={<Boxes />}
                title="No models in memory"
                description="Models load on demand when an app calls the gateway. Load one from the library to keep it warm."
                action={
                  <Button size="sm" onClick={() => onNavigate("models")}>
                    Open Library
                  </Button>
                }
              />
            ) : (
              resident.slice(0, 6).map((md, i) => (
                <div key={`${md.engineName}:${md.id}`} className={`flex items-center gap-3 px-4 py-2.5 ${i > 0 ? "border-t border-separator" : ""}`}>
                  <StatusDot tone={md.activeRequests > 0 ? "accent" : "success"} pulse={md.activeRequests > 0} />
                  <div className="min-w-0 flex-1">
                    <div className="truncate text-body text-label">{md.name}</div>
                    <div className="truncate text-caption text-label-2">
                      {md.engineName} · {md.activeRequests > 0 ? `${md.activeRequests} active` : `used ${md.lastUsedAgo}`}
                    </div>
                  </div>
                  {md.pinPolicy === "pinned" && <Badge tone="accent">Pinned</Badge>}
                  <span className="w-16 text-right text-callout tabular-nums text-label-2">{formatBytes(md.footprintBytes)}</span>
                </div>
              ))
            )}
          </Card>
        </Section>

        {/* Global brief */}
        <Section
          title="Today’s Brief"
          actions={
            <Button size="sm" variant="plain" onClick={() => onNavigate("memory")}>
              Open Memory
            </Button>
          }
        >
          <Card className="min-h-[120px]">
            {brief === null ? (
              <SkeletonText lines={4} />
            ) : lines.length === 0 ? (
              <EmptyState
                className="py-4"
                icon={<Brain />}
                title={briefError ? "Memory service unavailable" : "Nothing captured yet today"}
                description={
                  briefError
                    ? "The gateway did not answer. Check that it is running in Settings → Gateway & API."
                    : "Add a watched folder or a quick note in Memory and your daily brief will appear here."
                }
              />
            ) : (
              <div className="flex flex-col gap-1.5">
                {lines.map((l, i) => (
                  <p key={i} className={i === 0 ? "text-body text-label" : "text-body text-label-2"}>
                    {l}
                  </p>
                ))}
                <button
                  type="button"
                  onClick={() => onNavigate("memory")}
                  className="mt-1 inline-flex items-center gap-1 self-start text-callout font-medium text-accent hover:underline"
                >
                  Read full brief <ArrowRight className="h-3.5 w-3.5 stroke-[2]" />
                </button>
              </div>
            )}
          </Card>
        </Section>
      </div>
    </div>
  );
};
