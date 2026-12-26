import React, { useMemo, useState } from "react";
import {
  Brain,
  Eye,
  Database,
  Mic,
  Image as ImageIcon,
  Film,
  Pin,
  Search,
  Star,
  Boxes,
} from "lucide-react";
import type { Capability, EngineInstance, PinPolicy, ResidentModel, RouteAlias } from "../types";
import { formatBytes } from "../api";
import {
  Badge,
  Button,
  Card,
  EmptyState,
  Input,
  SegmentedControl,
  StatusDot,
  Table,
  TBody,
  TD,
  TH,
  THead,
  TR,
  cn,
  type Tone,
} from "./ui";

interface ModelLibraryProps {
  engines: EngineInstance[];
  aliases: RouteAlias[];
  busyKey: string | null;
  onLoad: (engineId: string, modelId: string) => void;
  onUnload: (engineId: string, modelId: string) => void;
  onCyclePin: (engineId: string, modelId: string, next: PinPolicy) => void;
  onSetDefaultAlias: (alias: string, modelRef: string) => void;
}

type GroupKey = "text" | "vision" | "embedding" | "speech" | "image" | "video";

const GROUPS: {
  key: GroupKey;
  label: string;
  short: string;
  alias: string;
  icon: React.ReactNode;
  iconBg: string;
  caps: Capability[];
}[] = [
  { key: "text", label: "Text & Reasoning", short: "Text", alias: "text-default", icon: <Brain />, iconBg: "bg-accent", caps: ["chat", "completion", "tools", "thinking"] },
  { key: "vision", label: "Vision & Multimodal", short: "Vision", alias: "vision", icon: <Eye />, iconBg: "bg-indigo", caps: ["vision", "audio_input"] },
  { key: "embedding", label: "Embedding & Rerank", short: "Embedding", alias: "embed", icon: <Database />, iconBg: "bg-success", caps: ["embedding", "rerank"] },
  { key: "speech", label: "Speech", short: "Speech", alias: "stt", icon: <Mic />, iconBg: "bg-warning", caps: ["stt", "tts"] },
  { key: "image", label: "Image Generation", short: "Image", alias: "image", icon: <ImageIcon />, iconBg: "bg-purple", caps: ["image_gen", "image_edit"] },
  { key: "video", label: "Video Generation", short: "Video", alias: "video", icon: <Film />, iconBg: "bg-danger", caps: ["video_gen"] },
];

const PIN_ORDER: PinPolicy[] = ["pinned", "high", "normal", "idle"];
function nextPin(p: PinPolicy): PinPolicy {
  return PIN_ORDER[(PIN_ORDER.indexOf(p) + 1) % PIN_ORDER.length];
}
const PIN_TONE: Record<PinPolicy, Tone> = { pinned: "accent", high: "success", normal: "neutral", idle: "warning" };

export const ModelLibrary: React.FC<ModelLibraryProps> = ({
  engines,
  aliases,
  busyKey,
  onLoad,
  onUnload,
  onCyclePin,
  onSetDefaultAlias,
}) => {
  const [query, setQuery] = useState("");
  const [groupFilter, setGroupFilter] = useState<"all" | GroupKey>("all");

  const totalModels = engines.reduce((s, e) => s + e.models.length, 0);

  const entries = useMemo(() => {
    const rows: { engine: EngineInstance; model: ResidentModel; modelRef: string }[] = [];
    const q = query.trim().toLowerCase();
    for (const eng of engines) {
      for (const m of eng.models) {
        const modelRef = `${eng.kind}/${m.id}`;
        if (q) {
          const hit =
            m.name.toLowerCase().includes(q) ||
            modelRef.toLowerCase().includes(q) ||
            eng.name.toLowerCase().includes(q) ||
            (m.capabilities ?? []).some((c) => c.toLowerCase().includes(q));
          if (!hit) continue;
        }
        rows.push({ engine: eng, model: m, modelRef });
      }
    }
    return rows;
  }, [engines, query]);

  const aliasPrimaryMap = useMemo(() => {
    const map = new Map<string, string>();
    for (const a of aliases) if (a.candidates[0]) map.set(a.alias, a.candidates[0]);
    return map;
  }, [aliases]);

  const visibleGroups = GROUPS.filter((g) => (groupFilter === "all" ? true : g.key === groupFilter));
  let renderedGroups = 0;

  const groupCards = visibleGroups.map((group) => {
    const groupRows = entries.filter(({ model }) => {
      const caps = model.capabilities?.length ? model.capabilities : ["chat"];
      return caps.some((c) => group.caps.includes(c as Capability));
    });
    if (groupRows.length === 0 && groupFilter === "all") return null;
    renderedGroups += 1;

    const targetAlias =
      group.key === "speech"
        ? (m: ResidentModel) => (m.capabilities?.includes("tts") ? "tts" : "stt")
        : () => group.alias;

    return (
      <Card key={group.key} padding="none" className="overflow-hidden">
        <div className="flex items-center justify-between gap-3 px-4 py-2.5">
          <div className="flex items-center gap-2.5">
            <span
              className={cn(
                "flex h-6 w-6 items-center justify-center rounded-[6px] text-white [&_svg]:h-3.5 [&_svg]:w-3.5 [&_svg]:stroke-[2]",
                group.iconBg
              )}
            >
              {group.icon}
            </span>
            <span className="text-headline text-label">{group.label}</span>
            <span className="text-callout tabular-nums text-label-3">{groupRows.length}</span>
          </div>
          <span className="text-caption text-label-2">
            Default alias <span className="font-mono text-label">{group.alias}</span>
          </span>
        </div>

        {groupRows.length === 0 ? (
          <div className="border-t border-separator px-4 py-4 text-callout text-label-2">
            No discovered model supports {group.label.toLowerCase()}. Pull one with your engine (e.g. Ollama or
            LM Studio) and it will appear here.
          </div>
        ) : (
          <div className="border-t border-separator">
            <Table>
              <THead>
                <tr>
                  <TH className="pl-4">Model</TH>
                  <TH>Engine</TH>
                  <TH numeric>Size</TH>
                  <TH>Capabilities</TH>
                  <TH>Priority</TH>
                  <TH className="pr-4 text-right">Actions</TH>
                </tr>
              </THead>
              <TBody>
                {groupRows.map(({ engine, model, modelRef }) => {
                  const isResident = model.resident ?? model.lastUsedAgo !== "on-disk";
                  const aliasName = targetAlias(model);
                  const isDefault = aliasPrimaryMap.get(aliasName) === modelRef;
                  const busy = busyKey === `mod:${engine.id}:${model.id}`;
                  const caps = model.capabilities?.length ? model.capabilities : (["chat"] as Capability[]);
                  return (
                    <TR key={`${group.key}:${modelRef}`} interactive>
                      <TD className="max-w-[280px] pl-4">
                        <div className="flex items-center gap-2">
                          <StatusDot
                            tone={isResident ? "success" : "neutral"}
                            title={isResident ? "Loaded in memory" : "On disk"}
                          />
                          <div className="min-w-0">
                            <div className="truncate text-body text-label">{model.name}</div>
                            <div className="truncate text-caption tabular-nums text-label-3">
                              {[model.quant, model.contextLength ? `${(model.contextLength / 1024).toFixed(0)}k ctx` : null]
                                .filter(Boolean)
                                .join(" · ") || (isResident ? "Loaded" : "On disk")}
                            </div>
                          </div>
                        </div>
                      </TD>
                      <TD muted className="whitespace-nowrap">
                        {engine.name}
                      </TD>
                      <TD numeric muted className="whitespace-nowrap">
                        {formatBytes(model.footprintBytes || model.estLoadBytes || 0)}
                      </TD>
                      <TD>
                        <div className="flex flex-wrap gap-1">
                          {caps.slice(0, 4).map((cap) => (
                            <Badge key={cap}>{cap}</Badge>
                          ))}
                          {caps.length > 4 && <Badge>+{caps.length - 4}</Badge>}
                        </div>
                      </TD>
                      <TD>
                        <button
                          type="button"
                          onClick={() => onCyclePin(engine.id, model.id, nextPin(model.pinPolicy))}
                          title="Eviction priority — click to cycle"
                          className="no-drag rounded-[5px] hover:opacity-80"
                        >
                          <Badge tone={PIN_TONE[model.pinPolicy]} icon={<Pin />} className="capitalize">
                            {model.pinPolicy}
                          </Badge>
                        </button>
                      </TD>
                      <TD className="pr-4">
                        <div className="flex items-center justify-end gap-1.5">
                          <Button
                            size="sm"
                            variant="plain"
                            icon={<Star className={cn(isDefault && "fill-warning text-warning")} />}
                            onClick={() => onSetDefaultAlias(aliasName, modelRef)}
                            title={
                              isDefault
                                ? `Primary model for alias "${aliasName}"`
                                : `Make this the default for alias "${aliasName}"`
                            }
                            className={cn(isDefault ? "text-label" : "text-label-2")}
                          >
                            {isDefault ? aliasName : "Default"}
                          </Button>
                          {isResident ? (
                            <Button size="sm" variant="secondary" loading={busy} onClick={() => onUnload(engine.id, model.id)}>
                              Unload
                            </Button>
                          ) : (
                            <Button size="sm" variant="primary" loading={busy} onClick={() => onLoad(engine.id, model.id)}>
                              Load
                            </Button>
                          )}
                        </div>
                      </TD>
                    </TR>
                  );
                })}
              </TBody>
            </Table>
          </div>
        )}
      </Card>
    );
  });

  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <SegmentedControl<"all" | GroupKey>
          value={groupFilter}
          onChange={setGroupFilter}
          options={[{ value: "all", label: "All" }, ...GROUPS.map((g) => ({ value: g.key, label: g.short }))]}
        />
        <Input
          className="w-60"
          leadingIcon={<Search />}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Search models or capabilities"
        />
      </div>

      {totalModels === 0 ? (
        <Card>
          <EmptyState
            icon={<Boxes />}
            title="No models discovered yet"
            description="UnifyMem lists every model your local engines report. Start Ollama, LM Studio or MLX and pull a model to see it here."
          />
        </Card>
      ) : (
        <>
          {groupCards}
          {renderedGroups === 0 && (
            <Card>
              <EmptyState
                icon={<Search />}
                title="No matching models"
                description="Try a different name or capability, or clear the search."
                action={
                  <Button size="sm" variant="plain" onClick={() => setQuery("")}>
                    Clear search
                  </Button>
                }
              />
            </Card>
          )}
        </>
      )}
    </div>
  );
};
