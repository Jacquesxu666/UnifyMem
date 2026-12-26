import React from "react";
import { Sparkles, SlidersHorizontal, Timer } from "lucide-react";
import type { AutoEvictMode, MemoryTelemetry } from "../types";
import { formatBytes } from "../api";
import { Button, Card, GroupedList, ListRow, SegmentedControl, Select, cn } from "./ui";

interface MemoryTelemetryProps {
  memory: MemoryTelemetry;
  onReserveChange: (gb: number) => void;
  onAutoEvictModeChange: (mode: AutoEvictMode) => void;
  onIdleTimeoutChange: (seconds: number) => void;
  onUnloadIdle: () => void;
  busy: boolean;
}

const IDLE_TIMEOUT_OPTIONS = [
  { label: "2 min", seconds: 120 },
  { label: "5 min", seconds: 300 },
  { label: "10 min", seconds: 600 },
  { label: "30 min", seconds: 1800 },
];

const GB = 1024 ** 3;

export const MemoryTelemetryPanel: React.FC<MemoryTelemetryProps> = ({
  memory,
  onReserveChange,
  onAutoEvictModeChange,
  onIdleTimeoutChange,
  onUnloadIdle,
  busy,
}) => {
  const total = Math.max(memory.totalBytes, 1);
  const totalGb = Math.round(total / GB);
  const otherUsed = Math.max(
    0,
    memory.usedBytes - memory.modelPoolBytes - memory.wiredBytes - memory.compressedBytes
  );
  const usedPct = Math.round((memory.usedBytes / total) * 100);
  const budgetMarkerPct = Math.min(100, Math.max(0, (memory.modelBudgetGb / Math.max(totalGb, 1)) * 100));
  const modelOverBudget = memory.modelPoolBytes / GB > memory.modelBudgetGb;
  const swapHigh = memory.swapUsedBytes / GB > 4;

  const segments = [
    { value: memory.modelPoolBytes, className: "bg-accent", label: "Models" },
    { value: memory.wiredBytes, className: "bg-indigo", label: "Wired" },
    { value: memory.compressedBytes, className: "bg-purple", label: "Compressed" },
    { value: otherUsed, className: "bg-label-3", label: "macOS & Apps" },
  ];

  // Clamp segment widths so they never exceed 100% combined.
  let remaining = 100;
  const widths = segments.map((s) => {
    const w = Math.min(remaining, (s.value / total) * 100);
    remaining -= w;
    return w;
  });

  return (
    <div className="flex flex-col gap-4">
      <Card padding="lg" className="flex flex-col gap-5">
        <div className="flex flex-wrap items-start justify-between gap-4">
          <div>
            <div className="text-callout font-medium text-label-2">Unified Memory</div>
            <div className="mt-1 flex items-baseline gap-2 tabular-nums">
              <span className="text-largetitle text-label">{formatBytes(memory.usedBytes)}</span>
              <span className="text-body text-label-2">
                of {formatBytes(memory.totalBytes, 0)} · {usedPct}%
              </span>
            </div>
          </div>
          <Button
            variant="secondary"
            icon={<Sparkles strokeWidth={1.5} />}
            onClick={onUnloadIdle}
            loading={busy}
          >
            Unload Idle Models
          </Button>
        </div>

        <div className="flex flex-col gap-2">
          <div className="relative">
            <div className="flex h-3 w-full gap-px overflow-hidden rounded-full bg-fill">
              {segments.map((s, i) =>
                widths[i] > 0 ? (
                  <div
                    key={s.label}
                    title={`${s.label}: ${formatBytes(s.value)}`}
                    className={cn("h-full transition-[width] duration-500 ease-apple", s.className)}
                    style={{ width: `${widths[i]}%` }}
                  />
                ) : null
              )}
            </div>
            <div
              className="pointer-events-none absolute -bottom-1 -top-1 w-0.5 -translate-x-1/2 rounded-full bg-label"
              style={{ left: `${budgetMarkerPct}%` }}
              title={`Model budget: ${Math.round(memory.modelBudgetGb)} GB`}
            />
          </div>
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex flex-wrap gap-x-4 gap-y-1">
              {segments.map((s) => (
                <span key={s.label} className="inline-flex items-center gap-1.5 text-caption text-label-2">
                  <span className={cn("h-2 w-2 rounded-[3px]", s.className)} />
                  {s.label}
                </span>
              ))}
            </div>
            <span className="inline-flex items-center gap-1.5 text-caption text-label-2">
              <span className="h-2.5 w-0.5 rounded-full bg-label" />
              Model budget <span className="tabular-nums text-label">{Math.round(memory.modelBudgetGb)} GB</span>
            </span>
          </div>
        </div>

        <div className="grid grid-cols-2 gap-x-6 gap-y-4 border-t border-separator pt-4 sm:grid-cols-3 lg:grid-cols-5">
          <Metric
            dot="bg-accent"
            label="Models"
            value={formatBytes(memory.modelPoolBytes)}
            sub={modelOverBudget ? "Over budget" : `${Math.round((memory.modelPoolBytes / total) * 100)}% of total`}
            subTone={modelOverBudget ? "text-warning" : undefined}
          />
          <Metric dot="bg-indigo" label="Wired" value={formatBytes(memory.wiredBytes)} sub="Kernel & GPU" />
          <Metric dot="bg-purple" label="Compressed" value={formatBytes(memory.compressedBytes)} sub="macOS compressor" />
          <Metric dot="bg-success" label="Available" value={formatBytes(memory.freeBytes)} sub="Reclaimable" />
          <Metric
            dot={swapHigh ? "bg-danger" : "bg-label-3"}
            label="Swap"
            value={formatBytes(memory.swapUsedBytes)}
            sub={`of ${formatBytes(memory.swapTotalBytes, 0)}`}
            subTone={swapHigh ? "text-danger" : undefined}
          />
        </div>
      </Card>

      <GroupedList
        header="Memory policy"
        footer="UnifyMem never unloads Pinned models automatically. Suggest Only leaves every decision to you."
      >
        <ListRow
          icon={<SlidersHorizontal />}
          iconBg="bg-accent"
          title="macOS system reserve"
          subtitle="Headroom kept free before pressure warnings trigger"
          accessory={
            <div className="flex w-56 items-center gap-3">
              <input
                type="range"
                min={8}
                max={Math.max(16, totalGb - 16)}
                step={2}
                value={memory.systemReserveGb}
                onChange={(e) => onReserveChange(Number(e.target.value))}
                className="budget-slider w-full"
                aria-label="macOS system memory reserve in gigabytes"
              />
              <span className="w-12 shrink-0 text-right text-body tabular-nums text-label">
                {memory.systemReserveGb} GB
              </span>
            </div>
          }
        />
        <ListRow
          icon={<Timer />}
          iconBg="bg-indigo"
          title="Auto-evict"
          subtitle={
            memory.autoEvictMode === "idle_only"
              ? "Unloads idle models automatically under memory pressure"
              : "Suggests idle models to unload — never acts on its own"
          }
          accessory={
            <>
              <SegmentedControl<AutoEvictMode>
                size="sm"
                value={memory.autoEvictMode}
                onChange={onAutoEvictModeChange}
                options={[
                  { value: "suggest", label: "Suggest Only" },
                  { value: "idle_only", label: "Auto-Unload Idle" },
                ]}
              />
              <Select
                size="sm"
                value={memory.idleEvictSeconds}
                onChange={(e) => onIdleTimeoutChange(Number(e.target.value))}
                aria-label="Idle timeout before auto-unload"
              >
                {IDLE_TIMEOUT_OPTIONS.map((opt) => (
                  <option key={opt.seconds} value={opt.seconds}>
                    Idle {opt.label}
                  </option>
                ))}
              </Select>
            </>
          }
        />
      </GroupedList>
    </div>
  );
};

const Metric: React.FC<{ dot: string; label: string; value: string; sub: string; subTone?: string }> = ({
  dot,
  label,
  value,
  sub,
  subTone,
}) => (
  <div className="min-w-0">
    <div className="flex items-center gap-1.5 text-caption font-medium text-label-2">
      <span className={cn("h-1.5 w-1.5 rounded-full", dot)} />
      {label}
    </div>
    <div className="mt-0.5 text-title3 tabular-nums text-label">{value}</div>
    <div className={cn("truncate text-caption", subTone ?? "text-label-3")}>{sub}</div>
  </div>
);
