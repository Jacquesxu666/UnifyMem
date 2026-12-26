import React from "react";
import { Brain, Boxes, LayoutGrid, Monitor, Search, Settings, Sparkles, Eye } from "lucide-react";
import type { DashboardState } from "../types";
import { formatBytes } from "../api";
import { isDemoMode } from "../theme";
import { BrandMark } from "./BrandMark";
import { Badge, Kbd, ProgressBar, Skeleton, StatusDot, cn, type Tone } from "./ui";

export type SectionId = "overview" | "memory" | "models" | "playground" | "devices" | "settings";

export interface NavItem {
  id: SectionId;
  label: string;
  icon: React.ReactNode;
}

const ic = "h-[17px] w-[17px] stroke-[1.6]";

export const NAV_ITEMS: NavItem[] = [
  { id: "overview", label: "Overview", icon: <LayoutGrid className={ic} /> },
  { id: "memory", label: "Memory", icon: <Brain className={ic} /> },
  { id: "models", label: "Models", icon: <Boxes className={ic} /> },
  { id: "playground", label: "Playground", icon: <Sparkles className={ic} /> },
  { id: "devices", label: "Devices", icon: <Monitor className={ic} /> },
  { id: "settings", label: "Settings", icon: <Settings className={ic} /> },
];

export const pressureTone = (p?: string): Tone =>
  p === "critical" ? "danger" : p === "elevated" ? "warning" : "success";

interface SidebarProps {
  active: SectionId;
  onSelect: (id: SectionId) => void;
  onOpenPalette: () => void;
  state: DashboardState | null;
}

export const Sidebar: React.FC<SidebarProps> = ({ active, onSelect, onOpenPalette, state }) => {
  const mem = state?.memory;
  const usedPct = mem && mem.totalBytes > 0 ? (mem.usedBytes / mem.totalBytes) * 100 : 0;
  const tone = pressureTone(mem?.pressure);

  return (
    <aside className="relative flex h-full w-[216px] shrink-0 flex-col bg-sidebar shadow-[inset_-0.5px_0_0_var(--separator)] backdrop-blur-2xl backdrop-saturate-150">
      {/* Traffic-light inset + window drag area */}
      <div data-tauri-drag-region className="drag-region h-[46px] shrink-0" />

      <div data-tauri-drag-region className="drag-region flex items-center gap-2.5 px-4 pb-3">
        <BrandMark className="h-8 w-8" />
        <div data-tauri-drag-region className="min-w-0 leading-tight">
          <div data-tauri-drag-region className="text-headline text-label">UnifyMem</div>
          <div data-tauri-drag-region className="truncate text-caption text-label-2">
            {state ? (state.chip || state.hostname).replace(/\s*Unified(\s+Memory)?$/i, "") : "Starting…"}
          </div>
        </div>
      </div>

      <div className="px-3 pb-2">
        <button
          type="button"
          onClick={onOpenPalette}
          className="no-drag flex h-7 w-full items-center gap-2 rounded-[7px] bg-fill px-2 text-callout text-label-3 transition-colors hover:bg-fill-2"
        >
          <Search className="h-3.5 w-3.5 stroke-[2]" />
          <span className="flex-1 text-left">Search</span>
          <Kbd className="bg-transparent">⌘K</Kbd>
        </button>
      </div>

      <nav className="flex flex-col gap-px px-3" aria-label="Sections">
        {NAV_ITEMS.map((item, i) => {
          const selected = item.id === active;
          return (
            <button
              key={item.id}
              type="button"
              onClick={() => onSelect(item.id)}
              aria-current={selected ? "page" : undefined}
              title={`${item.label}  ⌘${i + 1}`}
              className={cn(
                "no-drag group flex h-[30px] items-center gap-2.5 rounded-[7px] px-2 text-body",
                selected ? "bg-fill-2 font-medium text-label" : "text-label hover:bg-fill"
              )}
            >
              <span className={cn("flex w-[18px] justify-center", selected ? "text-accent" : "text-label-2")}>{item.icon}</span>
              <span className="flex-1 text-left">{item.label}</span>
              <span className="text-footnote text-label-3 opacity-0 transition-opacity group-hover:opacity-100">⌘{i + 1}</span>
            </button>
          );
        })}
      </nav>

      <div className="flex-1" />

      {/* Live memory gauge + gateway status */}
      <div className="mx-3 mb-3 flex flex-col gap-2.5 rounded-[10px] bg-surface/60 p-3 shadow-card dark:bg-surface/50">
        {mem ? (
          <>
            <div className="flex items-baseline justify-between">
              <span className="text-caption font-medium text-label-2">Memory</span>
              <span className="text-caption tabular-nums text-label">
                {formatBytes(mem.usedBytes, 0)} <span className="text-label-3">/ {formatBytes(mem.totalBytes, 0)}</span>
              </span>
            </div>
            <ProgressBar value={usedPct} tone={tone === "success" ? "accent" : tone} height={5} />
            <div className="flex items-center justify-between text-caption text-label-2">
              <button
                type="button"
                onClick={() => onSelect("settings")}
                className="no-drag inline-flex items-center gap-1.5 whitespace-nowrap hover:text-label"
                title="Gateway & API settings"
              >
                <StatusDot tone={state?.gateway.running ? "success" : "danger"} />
                <span className="tabular-nums">
                  {state?.gateway.running ? "Gateway" : "Gateway off"} :{state?.gateway.port}
                </span>
              </button>
              {state?.isPreviewMode && !isDemoMode() && (
                <Badge tone="accent" icon={<Eye />}>
                  Preview
                </Badge>
              )}
            </div>
          </>
        ) : (
          <>
            <Skeleton className="h-3 w-2/3" />
            <Skeleton className="h-[5px] w-full" />
            <Skeleton className="h-3 w-1/2" />
          </>
        )}
      </div>
    </aside>
  );
};
