import React, { useCallback, useEffect, useState } from "react";
import {
  AppWindow,
  Brain,
  Check,
  CheckCircle2,
  Circle,
  Clock,
  Copy,
  Eraser,
  FileText,
  Folder,
  FolderPlus,
  ListChecks,
  MessageSquare,
  Monitor,
  Pause,
  Pin,
  Play,
  Plug,
  Plus,
  RefreshCw,
  Search,
  Send,
  Server,
  ShieldOff,
  Sparkles,
  Trash2,
  WifiOff,
  X,
} from "lucide-react";
import type {
  MemoryAskResponse,
  MemoryConfigState,
  MemoryDailyDigest,
  MemoryFact,
  MemoryInjectMode,
  MemoryOpenLoop,
  MemoryStatusSummary,
  MemoryTimelineItem,
} from "../types";
import {
  INITIAL_MOCK_MEMORY_BRIEF,
  INITIAL_MOCK_MEMORY_DIGESTS,
  INITIAL_MOCK_MEMORY_FACTS,
  INITIAL_MOCK_MEMORY_LOOPS,
  INITIAL_MOCK_MEMORY_STATUS,
  INITIAL_MOCK_MEMORY_TIMELINE,
} from "../mockData";
import { Markdown } from "./Markdown";
import { formatBytes } from "../api";
import {
  Badge,
  Button,
  Card,
  ConfirmDialog,
  EmptyState,
  GroupedList,
  IconButton,
  Input,
  ListRow,
  Section,
  SegmentedControl,
  Select,
  Skeleton,
  SkeletonText,
  Stat,
  Toggle,
  cn,
} from "./ui";

type Notify = (message: string, tone?: "success" | "warn") => void;

interface MemoryPanelProps {
  baseUrl: string;
  isPreviewMode: boolean;
  onNotify: Notify;
  /** Pre-fill for the Ask box; applied (and asked) whenever `queryNonce` changes. */
  initialQuery?: string;
  queryNonce?: number;
}

type SubTab = "overview" | "timeline" | "facts";
type SourceFilter = "all" | "screen" | "chat" | "file" | "audio" | "manual";
type PurgeScope = "last_hour" | "raw_events" | "all";
type McpClient = "claude" | "cursor" | "codex" | "antigravity";

const SOURCE_OPTIONS: { value: SourceFilter; label: string }[] = [
  { value: "all", label: "All" },
  { value: "screen", label: "Screen" },
  { value: "chat", label: "Chat" },
  { value: "file", label: "File" },
  { value: "audio", label: "Audio" },
  { value: "manual", label: "Manual" },
];

const ICON = { strokeWidth: 1.5 } as const;

/* ───────────────────────── wire helpers ───────────────────────── */

type Wire = Record<string, unknown>;

const errMsg = (err: unknown) => (err instanceof Error ? err.message : String(err));

function parseStatus(s: Wire): MemoryStatusSummary {
  const c = (s.config ?? {}) as Wire;
  return {
    eventCount: Number(s.event_count ?? 0),
    chunkCount: Number(s.chunk_count ?? 0),
    embeddingCount: Number(s.embedding_count ?? 0),
    factCount: Number(s.fact_count ?? 0),
    openLoopCount: Number(s.open_loop_count ?? 0),
    digestCount: Number(s.digest_count ?? 0),
    dbSizeBytes: Number(s.db_size_bytes ?? 0),
    screenCaptureEnabled: Boolean(s.screen_capture_enabled),
    screenCapturePaused: Boolean(s.screen_capture_paused),
    ocrHelperFound: Boolean(s.ocr_helper_found),
    screenPermissionGranted: Boolean(s.screen_permission_granted),
    mcpEnabled: (s.mcp_enabled as boolean | undefined) ?? true,
    backgroundNode: (s.background_node as string | null | undefined) ?? null,
    config: {
      enabled: (c.enabled as boolean | undefined) ?? true,
      screenCaptureEnabled: Boolean(c.screen_capture_enabled),
      screenCaptureIntervalSecs: Number(c.screen_capture_interval_secs ?? 15),
      idlePauseSecs: Number(c.idle_pause_secs ?? 60),
      captureGatewayChats: Boolean(c.capture_gateway_chats),
      defaultInjectMode: (c.default_inject_mode ?? "off") as MemoryInjectMode,
      mcpEnabled: (c.mcp_enabled as boolean | undefined) ?? true,
      preferPeerForBackground: (c.prefer_peer_for_background as boolean | undefined) ?? true,
      preferredBackgroundNode: String(c.preferred_background_node ?? ""),
      embeddingModel: String(c.embedding_model ?? "embed"),
      distillModel: String(c.distill_model ?? "fast"),
      rawRetentionDays: Number(c.raw_retention_days ?? 30),
      watchedDirs: Array.isArray(c.watched_dirs) ? (c.watched_dirs as string[]) : [],
      excludedApps: Array.isArray(c.excluded_apps) ? (c.excluded_apps as string[]) : [],
    },
  };
}

function configToWire(cfg: MemoryConfigState) {
  return {
    enabled: cfg.enabled,
    screen_capture_enabled: cfg.screenCaptureEnabled,
    screen_capture_interval_secs: cfg.screenCaptureIntervalSecs,
    idle_pause_secs: cfg.idlePauseSecs,
    capture_gateway_chats: cfg.captureGatewayChats,
    default_inject_mode: cfg.defaultInjectMode,
    mcp_enabled: cfg.mcpEnabled,
    prefer_peer_for_background: cfg.preferPeerForBackground,
    preferred_background_node: cfg.preferredBackgroundNode,
    embedding_model: cfg.embeddingModel,
    distill_model: cfg.distillModel,
    raw_retention_days: cfg.rawRetentionDays,
    watched_dirs: cfg.watchedDirs,
    excluded_apps: cfg.excludedApps,
  };
}

function parseTimelineItem(x: Wire): MemoryTimelineItem {
  return {
    id: String(x.event_id ?? x.id ?? ""),
    source: String(x.source ?? "manual"),
    appName: x.app_name ? String(x.app_name) : null,
    windowTitle: x.window_title ? String(x.window_title) : null,
    content: String(x.content ?? ""),
    score: typeof x.score === "number" ? x.score : undefined,
    createdAtMs: Number(x.created_at_ms ?? Date.now()),
  };
}

const asArray = (data: unknown, ...keys: string[]): Wire[] => {
  if (Array.isArray(data)) return data as Wire[];
  const obj = (data ?? {}) as Wire;
  for (const k of keys) if (Array.isArray(obj[k])) return obj[k] as Wire[];
  return [];
};

function useCopy(onNotify: Notify) {
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const copy = async (key: string, text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedKey(key);
      window.setTimeout(() => setCopiedKey(null), 1500);
    } catch {
      onNotify("Clipboard unavailable", "warn");
    }
  };
  return { copiedKey, copy };
}

const formatTime = (ms: number) =>
  new Date(ms).toLocaleString(undefined, {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });

/* ───────────────────────── MemoryPanel ───────────────────────── */

export const MemoryPanel: React.FC<MemoryPanelProps> = ({
  baseUrl,
  isPreviewMode,
  onNotify,
  initialQuery,
  queryNonce,
}) => {
  const [subTab, setSubTab] = useState<SubTab>("overview");

  // In the Tauri runtime nothing is seeded from mock data; we show skeletons until the first fetch resolves.
  const [status, setStatus] = useState<MemoryStatusSummary | null>(
    isPreviewMode ? INITIAL_MOCK_MEMORY_STATUS : null
  );
  const [brief, setBrief] = useState<string>(isPreviewMode ? INITIAL_MOCK_MEMORY_BRIEF : "");
  const [digests, setDigests] = useState<MemoryDailyDigest[]>(isPreviewMode ? INITIAL_MOCK_MEMORY_DIGESTS : []);
  const [facts, setFacts] = useState<MemoryFact[]>(isPreviewMode ? INITIAL_MOCK_MEMORY_FACTS : []);
  const [loops, setLoops] = useState<MemoryOpenLoop[]>(isPreviewMode ? INITIAL_MOCK_MEMORY_LOOPS : []);
  const [timeline, setTimeline] = useState<MemoryTimelineItem[]>(
    isPreviewMode ? INITIAL_MOCK_MEMORY_TIMELINE : []
  );

  const [loaded, setLoaded] = useState(false);
  const [loading, setLoading] = useState(false);
  const { copiedKey, copy } = useCopy(onNotify);

  // Ask
  const [question, setQuestion] = useState("");
  const [asking, setAsking] = useState(false);
  const [askResult, setAskResult] = useState<MemoryAskResponse | null>(null);
  const [genDigestBusy, setGenDigestBusy] = useState(false);

  // Timeline
  const [searchQuery, setSearchQuery] = useState("");
  const [activeQuery, setActiveQuery] = useState("");
  const [sourceFilter, setSourceFilter] = useState<SourceFilter>("all");
  const [noteDraft, setNoteDraft] = useState("");

  // Facts & loops
  const [newFact, setNewFact] = useState("");
  const [newFactCategory, setNewFactCategory] = useState("preference");
  const [newLoopTitle, setNewLoopTitle] = useState("");

  const ready = isPreviewMode || loaded;

  const fetchAll = useCallback(async () => {
    if (isPreviewMode) return;
    setLoading(true);
    try {
      const [sRes, bRes, dRes, fRes, lRes, tRes] = await Promise.all([
        fetch(`${baseUrl}/v1/unify/memory/status`),
        fetch(`${baseUrl}/v1/unify/memory/brief`),
        fetch(`${baseUrl}/v1/unify/memory/digests`),
        fetch(`${baseUrl}/v1/unify/memory/facts`),
        fetch(`${baseUrl}/v1/unify/memory/loops`),
        fetch(`${baseUrl}/v1/unify/memory/timeline?limit=40`),
      ]);
      if (sRes.ok) setStatus(parseStatus(await sRes.json()));
      if (bRes.ok) {
        const b = await bRes.json();
        setBrief(typeof b.markdown === "string" ? b.markdown : "");
      }
      if (dRes.ok) {
        setDigests(
          asArray(await dRes.json(), "digests").map((x) => ({
            date: String(x.date ?? ""),
            summaryMd: String(x.summary_md ?? x.summaryMd ?? ""),
            generatedBy: String(x.generated_by ?? "extractive"),
            createdAtMs: Number(x.created_at_ms ?? Date.now()),
          }))
        );
      }
      if (fRes.ok) {
        setFacts(
          asArray(await fRes.json(), "facts").map((x) => ({
            id: String(x.id ?? ""),
            category: String(x.category ?? "note"),
            content: String(x.content ?? ""),
            tags: Array.isArray(x.tags) ? (x.tags as string[]) : [],
            pinned: Boolean(x.pinned),
            confidence: Number(x.confidence ?? 0.9),
            updatedAtMs: Number(x.updated_at_ms ?? Date.now()),
          }))
        );
      }
      if (lRes.ok) {
        setLoops(
          asArray(await lRes.json(), "loops").map((x) => ({
            id: String(x.id ?? ""),
            title: String(x.title ?? ""),
            status: (x.status as MemoryOpenLoop["status"]) ?? "open",
            dueHint: x.due_hint ? String(x.due_hint) : null,
            updatedAtMs: Number(x.updated_at_ms ?? Date.now()),
          }))
        );
      }
      if (tRes.ok) {
        setTimeline(asArray(await tRes.json(), "events", "hits").map(parseTimelineItem));
        setActiveQuery("");
      }
    } catch {
      // Gateway may still be starting; keep last known state.
    } finally {
      setLoading(false);
      setLoaded(true);
    }
  }, [baseUrl, isPreviewMode]);

  useEffect(() => {
    void fetchAll();
  }, [fetchAll]);

  const handleTogglePause = async () => {
    if (!status) return;
    const nextPaused = !status.screenCapturePaused;
    setStatus((prev) => (prev ? { ...prev, screenCapturePaused: nextPaused } : prev));
    if (isPreviewMode) {
      onNotify(nextPaused ? "Capture paused (preview)" : "Capture resumed (preview)");
      return;
    }
    try {
      const resp = await fetch(`${baseUrl}/v1/unify/memory/screen/toggle`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ paused: nextPaused }),
      });
      if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
      onNotify(nextPaused ? "Capture paused" : "Capture resumed");
    } catch (err) {
      setStatus((prev) => (prev ? { ...prev, screenCapturePaused: !nextPaused } : prev));
      onNotify(`Couldn't change capture state: ${errMsg(err)}`, "warn");
    }
  };

  const handleAsk = (e: React.FormEvent) => {
    e.preventDefault();
    void runAsk(question);
  };

  const runAsk = async (rawQuestion: string) => {
    const q = rawQuestion.trim();
    if (!q || asking) return;
    setAsking(true);
    try {
      if (isPreviewMode) {
        await new Promise((r) => window.setTimeout(r, 350));
        setAskResult({
          answer: `Here's what your memory has on **${q.replace(/[*`_]/g, "")}**:\n\n- The field trip permission slip is due **Thursday**.\n- Car insurance renewal is due **Friday** — two quotes are in \`Household/insurance.md\`.\n- [ ] Reply to the school newsletter`,
          modelUsed: "fast (preview)",
          citations: timeline.slice(0, 2).map((t) => ({
            eventId: t.id,
            source: t.source,
            appName: t.appName,
            excerpt: t.content.slice(0, 110),
            score: t.score ?? 0.85,
          })),
        });
        return;
      }
      const resp = await fetch(`${baseUrl}/v1/unify/memory/ask`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ question: q, limit: 6 }),
      });
      if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
      const data = await resp.json();
      setAskResult({
        answer: data.answer ?? "",
        modelUsed: data.model_used ?? "extractive",
        citations: asArray(data.citations).map((c) => ({
          eventId: String(c.event_id ?? ""),
          source: String(c.source ?? "manual"),
          appName: c.app_name ? String(c.app_name) : null,
          excerpt: String(c.excerpt ?? c.content ?? ""),
          score: Number(c.score ?? 0),
        })),
      });
    } catch (err) {
      onNotify(`Ask failed: ${errMsg(err)}`, "warn");
    } finally {
      setAsking(false);
    }
  };

  // External "ask memory" requests (e.g. from the command palette).
  useEffect(() => {
    if (queryNonce === undefined || !initialQuery?.trim()) return;
    setQuestion(initialQuery);
    setSubTab("overview");
    void runAsk(initialQuery);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [queryNonce]);

  const handleGenerateDigest = async () => {
    setGenDigestBusy(true);
    try {
      if (isPreviewMode) {
        await new Promise((r) => window.setTimeout(r, 350));
        onNotify("Generated today's digest (preview)");
        return;
      }
      const today = new Date().toISOString().slice(0, 10);
      const resp = await fetch(`${baseUrl}/v1/unify/memory/digests/generate`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ date: today }),
      });
      if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
      onNotify(`Generated digest for ${today}`);
      await fetchAll();
    } catch (err) {
      onNotify(`Digest failed: ${errMsg(err)}`, "warn");
    } finally {
      setGenDigestBusy(false);
    }
  };

  const runSearch = async (query: string, source: SourceFilter) => {
    const q = query.trim();
    setActiveQuery(q);
    if (isPreviewMode) {
      const lq = q.toLowerCase();
      setTimeline(
        INITIAL_MOCK_MEMORY_TIMELINE.filter(
          (item) =>
            (source === "all" || item.source === source) && (!lq || item.content.toLowerCase().includes(lq))
        )
      );
      return;
    }
    try {
      const params = new URLSearchParams();
      if (q) params.set("q", q);
      if (source !== "all") params.set("source", source);
      params.set("limit", "40");
      const url = q
        ? `${baseUrl}/v1/unify/memory/search?${params}`
        : `${baseUrl}/v1/unify/memory/timeline?${params}`;
      const resp = await fetch(url);
      if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
      setTimeline(asArray(await resp.json(), "hits", "events").map(parseTimelineItem));
    } catch (err) {
      onNotify(`Search failed: ${errMsg(err)}`, "warn");
    }
  };

  const handleAddNote = async (e: React.FormEvent) => {
    e.preventDefault();
    const content = noteDraft.trim();
    if (!content) return;
    if (isPreviewMode) {
      setTimeline((prev) => [
        { id: `note-${Date.now()}`, source: "manual", appName: "UnifyMem", content, createdAtMs: Date.now() },
        ...prev,
      ]);
      setNoteDraft("");
      onNotify("Added note (preview)", "success");
      return;
    }
    try {
      const resp = await fetch(`${baseUrl}/v1/unify/memory/ingest`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ source: "manual", app_name: "UnifyMem", content }),
      });
      if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
      setNoteDraft("");
      onNotify("Note saved to local memory", "success");
      await fetchAll();
    } catch (err) {
      onNotify(`Couldn't save note: ${errMsg(err)}`, "warn");
    }
  };

  const handleAddFact = async (e: React.FormEvent) => {
    e.preventDefault();
    const content = newFact.trim();
    if (!content) return;
    if (isPreviewMode) {
      setFacts((prev) => [
        {
          id: `fact-${Date.now()}`,
          category: newFactCategory,
          content,
          tags: [],
          pinned: false,
          confidence: 1.0,
          updatedAtMs: Date.now(),
        },
        ...prev,
      ]);
      setNewFact("");
      onNotify("Added fact (preview)", "success");
      return;
    }
    try {
      const resp = await fetch(`${baseUrl}/v1/unify/memory/facts`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ category: newFactCategory, content }),
      });
      if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
      setNewFact("");
      onNotify("Saved fact", "success");
      await fetchAll();
    } catch (err) {
      onNotify(`Couldn't add fact: ${errMsg(err)}`, "warn");
    }
  };

  const handleTogglePinFact = async (fact: MemoryFact) => {
    setFacts((prev) => prev.map((f) => (f.id === fact.id ? { ...f, pinned: !f.pinned } : f)));
    if (isPreviewMode) return;
    try {
      const resp = await fetch(`${baseUrl}/v1/unify/memory/facts/${fact.id}`, {
        method: "PATCH",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ pinned: !fact.pinned }),
      });
      if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
    } catch (err) {
      setFacts((prev) => prev.map((f) => (f.id === fact.id ? { ...f, pinned: fact.pinned } : f)));
      onNotify(`Couldn't update fact: ${errMsg(err)}`, "warn");
    }
  };

  const handleDeleteFact = async (id: string) => {
    const snapshot = facts;
    setFacts((prev) => prev.filter((f) => f.id !== id));
    if (isPreviewMode) {
      onNotify("Removed fact");
      return;
    }
    try {
      const resp = await fetch(`${baseUrl}/v1/unify/memory/facts/${id}`, { method: "DELETE" });
      if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
      onNotify("Removed fact");
    } catch (err) {
      setFacts(snapshot);
      onNotify(`Couldn't remove fact: ${errMsg(err)}`, "warn");
    }
  };

  const handleAddLoop = async (e: React.FormEvent) => {
    e.preventDefault();
    const title = newLoopTitle.trim();
    if (!title) return;
    if (isPreviewMode) {
      setLoops((prev) => [{ id: `loop-${Date.now()}`, title, status: "open", updatedAtMs: Date.now() }, ...prev]);
      setNewLoopTitle("");
      return;
    }
    try {
      const resp = await fetch(`${baseUrl}/v1/unify/memory/loops`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ title }),
      });
      if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
      setNewLoopTitle("");
      await fetchAll();
    } catch (err) {
      onNotify(`Couldn't add loop: ${errMsg(err)}`, "warn");
    }
  };

  const handleLoopStatus = async (loop: MemoryOpenLoop, next: MemoryOpenLoop["status"]) => {
    setLoops((prev) => prev.map((l) => (l.id === loop.id ? { ...l, status: next } : l)));
    if (isPreviewMode) return;
    try {
      const resp = await fetch(`${baseUrl}/v1/unify/memory/loops/${loop.id}`, {
        method: "PATCH",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ status: next }),
      });
      if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
    } catch (err) {
      setLoops((prev) => prev.map((l) => (l.id === loop.id ? { ...l, status: loop.status } : l)));
      onNotify(`Couldn't update loop: ${errMsg(err)}`, "warn");
    }
  };

  const visibleTimeline = timeline.filter((t) => sourceFilter === "all" || t.source === sourceFilter);
  const visibleLoops = loops.filter((l) => l.status !== "dismissed");
  const filtering = sourceFilter !== "all" || activeQuery !== "";

  /* ── toolbar ── */
  const toolbar = (
    <div className="flex flex-wrap items-center justify-between gap-3">
      <SegmentedControl<SubTab>
        aria-label="Memory sections"
        value={subTab}
        onChange={setSubTab}
        options={[
          { value: "overview", label: "Overview & Ask", icon: <Sparkles {...ICON} /> },
          { value: "timeline", label: "Timeline", icon: <Clock {...ICON} /> },
          { value: "facts", label: "Facts & Loops", icon: <ListChecks {...ICON} /> },
        ]}
      />
      <div className="flex items-center gap-2">
        {status && (
          <>
            {status.backgroundNode && (
              <span className="hidden text-caption text-label-3 md:inline">
                Background: <span className="text-label-2">{status.backgroundNode}</span>
              </span>
            )}
            <Badge
              tone={status.screenCapturePaused ? "warning" : status.config.screenCaptureEnabled ? "success" : "neutral"}
              dot
            >
              {status.screenCapturePaused
                ? "Capture paused"
                : status.config.screenCaptureEnabled
                  ? "Capturing"
                  : "Screen capture off"}
            </Badge>
            <Button
              size="md"
              icon={status.screenCapturePaused ? <Play {...ICON} /> : <Pause {...ICON} />}
              onClick={() => void handleTogglePause()}
            >
              {status.screenCapturePaused ? "Resume" : "Pause"}
            </Button>
          </>
        )}
        <IconButton
          label="Refresh memory"
          icon={<RefreshCw {...ICON} className={cn(loading && "animate-spin")} />}
          onClick={() => void fetchAll()}
          disabled={loading || isPreviewMode}
        />
      </div>
    </div>
  );

  if (!ready) {
    return (
      <div className="flex flex-col gap-5">
        {toolbar}
        <MemorySkeleton />
      </div>
    );
  }

  if (!status) {
    return (
      <div className="flex flex-col gap-5">
        {toolbar}
        <Card>
          <EmptyState
            icon={<WifiOff {...ICON} />}
            title="Memory service isn't responding"
            description="The local gateway may still be starting. Your memory stays on this Mac — retry in a few seconds."
            action={
              <Button icon={<RefreshCw {...ICON} />} loading={loading} onClick={() => void fetchAll()}>
                Retry
              </Button>
            }
          />
        </Card>
      </div>
    );
  }

  return (
    <div className="flex flex-col gap-5">
      {toolbar}

      {/* ── Overview & Ask ── */}
      {subTab === "overview" && (
        <div className="flex flex-col gap-5">
          <Card padding="md">
            <div className="grid grid-cols-2 gap-4 sm:grid-cols-3 lg:grid-cols-6">
              <Stat label="Events" value={status.eventCount.toLocaleString()} />
              <Stat label="Chunks" value={status.chunkCount.toLocaleString()} />
              <Stat label="Facts" value={status.factCount.toLocaleString()} />
              <Stat label="Open loops" value={status.openLoopCount.toLocaleString()} />
              <Stat label="Database" value={formatBytes(status.dbSizeBytes)} hint="Local SQLite" />
              <Stat
                label="OCR helper"
                value={status.ocrHelperFound ? "Ready" : "Missing"}
                tone={status.ocrHelperFound ? "success" : "warning"}
              />
            </div>
          </Card>

          <Section
            title="Ask your memory"
            description="Answers come from your local index; secrets are redacted before anything is stored."
          >
            <Card padding="md" className="flex flex-col gap-3">
              <form onSubmit={handleAsk} className="flex gap-2">
                <Input
                  value={question}
                  onChange={(e) => setQuestion(e.target.value)}
                  placeholder="Ask about past decisions, notes, open loops, or activity…"
                  leadingIcon={<Search {...ICON} />}
                  className="flex-1"
                />
                <Button
                  type="submit"
                  variant="primary"
                  icon={<Send {...ICON} />}
                  loading={asking}
                  disabled={!question.trim()}
                >
                  Ask
                </Button>
              </form>

              {askResult && (
                <div className="flex flex-col gap-3 rounded-control bg-surface-2 p-3">
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-caption font-medium text-label-2">Answer</span>
                    <span className="font-mono text-caption text-label-3">{askResult.modelUsed}</span>
                  </div>
                  <Markdown source={askResult.answer} compact />
                  {askResult.citations.length > 0 && (
                    <div className="flex flex-col gap-1.5 border-t border-separator pt-2.5">
                      <span className="text-caption font-medium text-label-2">
                        Sources · <span className="tabular-nums">{askResult.citations.length}</span>
                      </span>
                      {askResult.citations.map((c, idx) => (
                        <div key={`${c.eventId}-${idx}`} className="flex items-start gap-2 text-callout">
                          <Badge>{c.source}</Badge>
                          {c.appName && <span className="shrink-0 text-label-2">{c.appName}</span>}
                          <span className="min-w-0 text-label">{c.excerpt}</span>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              )}
            </Card>
          </Section>

          <div className="grid grid-cols-1 gap-5 lg:grid-cols-2">
            <Section
              title="Context brief"
              description="Injected into AI requests when context injection is on."
              actions={
                <Button
                  size="sm"
                  variant="plain"
                  disabled={!brief}
                  icon={copiedKey === "brief" ? <Check {...ICON} /> : <Copy {...ICON} />}
                  onClick={() => void copy("brief", brief)}
                >
                  {copiedKey === "brief" ? "Copied" : "Copy"}
                </Button>
              }
            >
              <Card padding="md" className="flex-1">
                {brief ? (
                  <div className="max-h-72 overflow-y-auto pr-1">
                    <Markdown source={brief} />
                  </div>
                ) : (
                  <EmptyState
                    className="py-6"
                    icon={<Brain {...ICON} />}
                    title="No brief yet"
                    description="The brief is distilled from your facts and recent activity. Add a fact or note to get started."
                  />
                )}
              </Card>
            </Section>

            <Section
              title={
                <span className="flex items-center gap-2">
                  Daily digest
                  {digests[0] && <Badge className="tabular-nums">{digests[0].date}</Badge>}
                </span>
              }
              description="A summary of what you worked on each day."
              actions={
                <Button
                  size="sm"
                  variant="plain"
                  loading={genDigestBusy}
                  icon={<RefreshCw {...ICON} />}
                  onClick={() => void handleGenerateDigest()}
                >
                  Generate
                </Button>
              }
            >
              <Card padding="md" className="flex-1">
                {digests[0]?.summaryMd ? (
                  <div className="max-h-72 overflow-y-auto pr-1">
                    <Markdown source={digests[0].summaryMd} />
                  </div>
                ) : (
                  <EmptyState
                    className="py-6"
                    icon={<FileText {...ICON} />}
                    title="No digests yet"
                    description="Digests summarize a day of captured activity. Generate one now, or let it run automatically tonight."
                  />
                )}
              </Card>
            </Section>
          </div>
        </div>
      )}

      {/* ── Timeline ── */}
      {subTab === "timeline" && (
        <div className="flex flex-col gap-5">
          <Card padding="md" className="flex flex-col gap-3">
            <form
              onSubmit={(e) => {
                e.preventDefault();
                void runSearch(searchQuery, sourceFilter);
              }}
              className="flex gap-2"
            >
              <Input
                value={searchQuery}
                onChange={(e) => setSearchQuery(e.target.value)}
                placeholder="Search memory (keyword + semantic)…"
                leadingIcon={<Search {...ICON} />}
                className="flex-1"
              />
              <Button type="submit">Search</Button>
            </form>
            <div className="flex flex-wrap items-center justify-between gap-2">
              <SegmentedControl<SourceFilter>
                aria-label="Filter by source"
                size="sm"
                value={sourceFilter}
                onChange={(v) => {
                  setSourceFilter(v);
                  void runSearch(searchQuery, v);
                }}
                options={SOURCE_OPTIONS}
              />
              {filtering && (
                <Button
                  size="sm"
                  variant="plain"
                  onClick={() => {
                    setSearchQuery("");
                    setSourceFilter("all");
                    void runSearch("", "all");
                  }}
                >
                  Clear filters
                </Button>
              )}
            </div>
            <form onSubmit={(e) => void handleAddNote(e)} className="flex gap-2 border-t border-separator pt-3">
              <Input
                value={noteDraft}
                onChange={(e) => setNoteDraft(e.target.value)}
                placeholder="Quick note — redacted before it's saved…"
                className="flex-1"
              />
              <Button type="submit" icon={<Plus {...ICON} />} disabled={!noteDraft.trim()}>
                Add note
              </Button>
            </form>
          </Card>

          {visibleTimeline.length > 0 ? (
            <GroupedList
              header={
                <span className="tabular-nums">
                  {activeQuery ? `Results for “${activeQuery}”` : "Recent activity"} · {visibleTimeline.length}
                </span>
              }
            >
              {visibleTimeline.map((item) => (
                <div key={item.id} className="flex flex-col gap-1 px-3 py-2.5">
                  <div className="flex items-center gap-2">
                    <Badge>{item.source}</Badge>
                    {item.appName && <span className="shrink-0 text-callout font-medium text-label">{item.appName}</span>}
                    {item.windowTitle && (
                      <span className="min-w-0 truncate text-callout text-label-3">{item.windowTitle}</span>
                    )}
                    <span className="ml-auto flex shrink-0 items-center gap-2">
                      {item.score !== undefined && (
                        <span className="text-caption tabular-nums text-label-3">{item.score.toFixed(2)}</span>
                      )}
                      <span className="text-caption tabular-nums text-label-3">{formatTime(item.createdAtMs)}</span>
                    </span>
                  </div>
                  <p className="line-clamp-4 whitespace-pre-wrap text-body text-label-2">{item.content}</p>
                </div>
              ))}
            </GroupedList>
          ) : (
            <Card>
              {filtering ? (
                <EmptyState
                  icon={<Search {...ICON} />}
                  title="No matching memories"
                  description="Nothing matches this search or source filter. Try a broader query or clear the filters."
                />
              ) : (
                <EmptyState
                  icon={<Clock {...ICON} />}
                  title="No memories yet"
                  description="The timeline shows everything UnifyMem has captured. Add a watched folder or a quick note to start building memory."
                />
              )}
            </Card>
          )}
        </div>
      )}

      {/* ── Facts & Loops ── */}
      {subTab === "facts" && (
        <div className="grid grid-cols-1 gap-5 lg:grid-cols-2">
          <Section title="Facts" description="Durable things AI tools should always know about you.">
            <form onSubmit={(e) => void handleAddFact(e)} className="flex gap-2">
              <Select value={newFactCategory} onChange={(e) => setNewFactCategory(e.target.value)}>
                <option value="preference">Preference</option>
                <option value="architecture">Architecture</option>
                <option value="workflow">Workflow</option>
                <option value="project">Project</option>
              </Select>
              <Input
                value={newFact}
                onChange={(e) => setNewFact(e.target.value)}
                placeholder="Add a fact…"
                className="flex-1"
              />
              <Button type="submit" icon={<Plus {...ICON} />} disabled={!newFact.trim()}>
                Add
              </Button>
            </form>
            {facts.length > 0 ? (
              <GroupedList>
                {facts.map((fact) => (
                  <div key={fact.id} className="flex items-start gap-3 px-3 py-2.5">
                    <div className="flex min-w-0 flex-1 flex-col gap-1">
                      <div className="flex items-center gap-1.5">
                        <Badge>{fact.category}</Badge>
                        {fact.pinned && (
                          <Badge tone="accent" icon={<Pin {...ICON} />}>
                            Pinned
                          </Badge>
                        )}
                      </div>
                      <p className="text-body text-label">{fact.content}</p>
                    </div>
                    <div className="flex shrink-0 items-center">
                      <IconButton
                        size="sm"
                        label={fact.pinned ? "Unpin fact" : "Pin fact"}
                        active={fact.pinned}
                        icon={<Pin {...ICON} className={cn(fact.pinned && "text-accent")} />}
                        onClick={() => void handleTogglePinFact(fact)}
                      />
                      <IconButton
                        size="sm"
                        label="Delete fact"
                        icon={<Trash2 {...ICON} />}
                        className="hover:text-danger"
                        onClick={() => void handleDeleteFact(fact.id)}
                      />
                    </div>
                  </div>
                ))}
              </GroupedList>
            ) : (
              <Card>
                <EmptyState
                  icon={<Pin {...ICON} />}
                  title="No facts yet"
                  description="Facts like “prefers TypeScript” or “uses a second Mac for builds” are injected as context. Add your first one above."
                />
              </Card>
            )}
          </Section>

          <Section title="Open loops" description="Follow-ups and unfinished threads to keep track of.">
            <form onSubmit={(e) => void handleAddLoop(e)} className="flex gap-2">
              <Input
                value={newLoopTitle}
                onChange={(e) => setNewLoopTitle(e.target.value)}
                placeholder="Track a follow-up…"
                className="flex-1"
              />
              <Button type="submit" icon={<Plus {...ICON} />} disabled={!newLoopTitle.trim()}>
                Add
              </Button>
            </form>
            {visibleLoops.length > 0 ? (
              <GroupedList>
                {visibleLoops.map((loop) => {
                  const done = loop.status === "done";
                  return (
                    <div key={loop.id} className="flex items-center gap-2 px-3 py-2">
                      <button
                        type="button"
                        aria-label={done ? "Mark as open" : "Mark as done"}
                        onClick={() => void handleLoopStatus(loop, done ? "open" : "done")}
                        className="flex min-w-0 flex-1 items-center gap-2.5 text-left"
                      >
                        {done ? (
                          <CheckCircle2 {...ICON} className="h-4 w-4 shrink-0 text-success" />
                        ) : (
                          <Circle {...ICON} className="h-4 w-4 shrink-0 text-label-3" />
                        )}
                        <span className={cn("truncate text-body", done ? "text-label-3 line-through" : "text-label")}>
                          {loop.title}
                        </span>
                      </button>
                      {loop.dueHint && <span className="shrink-0 text-caption text-label-3">{loop.dueHint}</span>}
                      <IconButton
                        size="sm"
                        label="Dismiss"
                        icon={<X {...ICON} />}
                        onClick={() => void handleLoopStatus(loop, "dismissed")}
                      />
                    </div>
                  );
                })}
              </GroupedList>
            ) : (
              <Card>
                <EmptyState
                  icon={<ListChecks {...ICON} />}
                  title="No open loops"
                  description="Loops are detected from your activity or added by hand, so nothing slips through. Add one above."
                />
              </Card>
            )}
          </Section>
        </div>
      )}
    </div>
  );
};

const MemorySkeleton: React.FC = () => (
  <div className="flex flex-col gap-5" aria-busy="true" aria-label="Loading memory">
    <Card padding="md">
      <div className="grid grid-cols-2 gap-4 sm:grid-cols-3 lg:grid-cols-6">
        {Array.from({ length: 6 }).map((_, i) => (
          <div key={i} className="flex flex-col gap-2">
            <Skeleton className="h-3 w-14" />
            <Skeleton className="h-6 w-20" />
          </div>
        ))}
      </div>
    </Card>
    <Card padding="md">
      <Skeleton className="h-8 w-full" />
    </Card>
    <div className="grid grid-cols-1 gap-5 lg:grid-cols-2">
      <Card padding="md">
        <SkeletonText lines={5} />
      </Card>
      <Card padding="md">
        <SkeletonText lines={5} />
      </Card>
    </div>
  </div>
);

/* ───────────────────────── MemoryPrivacySection (rendered in Settings) ───────────────────────── */

const PURGE_COPY: Record<PurgeScope, { title: string; message: string; confirm: string }> = {
  last_hour: {
    title: "Clear the last hour?",
    message: "Removes everything captured in the past 60 minutes. Facts are kept. This can't be undone.",
    confirm: "Clear Last Hour",
  },
  raw_events: {
    title: "Purge raw captures?",
    message: "Deletes raw OCR and chat captures. Facts, loops and digests are kept. This can't be undone.",
    confirm: "Purge Raw Captures",
  },
  all: {
    title: "Erase all memory?",
    message: "Permanently deletes every event, fact, loop and digest stored on this Mac. This can't be undone.",
    confirm: "Erase All Memory",
  },
};

export const MemoryPrivacySection: React.FC<{
  baseUrl: string;
  isPreviewMode: boolean;
  onNotify: (m: string, tone?: "success" | "warn") => void;
}> = ({ baseUrl, isPreviewMode, onNotify }) => {
  const [status, setStatus] = useState<MemoryStatusSummary | null>(
    isPreviewMode ? INITIAL_MOCK_MEMORY_STATUS : null
  );
  const [loaded, setLoaded] = useState(false);
  const [loading, setLoading] = useState(false);
  const [watchedDirInput, setWatchedDirInput] = useState("");
  const [excludedAppInput, setExcludedAppInput] = useState("");
  const [purgeScope, setPurgeScope] = useState<PurgeScope | null>(null);
  const [purging, setPurging] = useState(false);
  const [scanning, setScanning] = useState(false);
  const [mcpClient, setMcpClient] = useState<McpClient>("claude");
  const { copiedKey, copy } = useCopy(onNotify);

  const fetchStatus = useCallback(async () => {
    if (isPreviewMode) return;
    setLoading(true);
    try {
      const resp = await fetch(`${baseUrl}/v1/unify/memory/status`);
      if (resp.ok) setStatus(parseStatus(await resp.json()));
    } catch {
      // gateway may still be starting
    } finally {
      setLoading(false);
      setLoaded(true);
    }
  }, [baseUrl, isPreviewMode]);

  useEffect(() => {
    void fetchStatus();
  }, [fetchStatus]);

  const updateConfig = async (patch: Partial<MemoryConfigState>) => {
    if (!status) return;
    const prevStatus = status;
    const nextCfg: MemoryConfigState = { ...status.config, ...patch };
    setStatus({
      ...status,
      screenCaptureEnabled: nextCfg.screenCaptureEnabled,
      mcpEnabled: nextCfg.mcpEnabled,
      backgroundNode: nextCfg.preferPeerForBackground ? nextCfg.preferredBackgroundNode : "local",
      config: nextCfg,
    });
    if (isPreviewMode) {
      onNotify("Updated memory settings (preview)");
      return;
    }
    try {
      const resp = await fetch(`${baseUrl}/v1/unify/memory/config`, {
        method: "PUT",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(configToWire(nextCfg)),
      });
      if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
      onNotify("Saved memory settings", "success");
    } catch (err) {
      setStatus(prevStatus);
      onNotify(`Couldn't save: ${errMsg(err)}`, "warn");
    }
  };

  const handleScanDirs = async () => {
    if (isPreviewMode) {
      onNotify("Scanned watched folders (preview)");
      return;
    }
    setScanning(true);
    try {
      const resp = await fetch(`${baseUrl}/v1/unify/memory/scan-dirs`, { method: "POST" });
      if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
      onNotify("Watched folders scanned", "success");
      await fetchStatus();
    } catch (err) {
      onNotify(`Scan failed: ${errMsg(err)}`, "warn");
    } finally {
      setScanning(false);
    }
  };

  const handlePurge = async () => {
    if (!purgeScope) return;
    const scope = purgeScope;
    if (isPreviewMode) {
      setPurgeScope(null);
      onNotify(`Purged “${scope}” (preview)`);
      return;
    }
    setPurging(true);
    try {
      const resp = await fetch(`${baseUrl}/v1/unify/memory/purge`, {
        method: "DELETE",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ scope }),
      });
      if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
      onNotify(scope === "all" ? "All memory erased" : "Memory cleaned up", "success");
      await fetchStatus();
    } catch (err) {
      onNotify(`Cleanup failed: ${errMsg(err)}`, "warn");
    } finally {
      setPurging(false);
      setPurgeScope(null);
    }
  };

  const mcpConfigs: Record<McpClient, string> = {
    claude: JSON.stringify({ mcpServers: { "unifymem-memory": { command: "unifymem-mcp" } } }, null, 2),
    cursor: JSON.stringify({ mcpServers: { "unifymem-memory": { url: `${baseUrl}/mcp` } } }, null, 2),
    codex: `[mcp_servers.unifymem]\ncommand = "unifymem-mcp"\n# or over HTTP: url = "${baseUrl}/mcp"`,
    antigravity: JSON.stringify({ mcpServers: { unifymem: { serverUrl: `${baseUrl}/mcp` } } }, null, 2),
  };

  if (!isPreviewMode && !loaded) {
    return (
      <div className="flex flex-col gap-5" aria-busy="true" aria-label="Loading memory privacy settings">
        {[4, 2, 3].map((rows, i) => (
          <div key={i} className="flex flex-col gap-1.5">
            <Skeleton className="ml-3 h-3 w-24" />
            <Card padding="none" className="divide-y divide-separator">
              {Array.from({ length: rows }).map((_, r) => (
                <div key={r} className="flex items-center gap-3 px-3 py-2.5">
                  <Skeleton className="h-6 w-6" />
                  <Skeleton className="h-3 flex-1" />
                  <Skeleton className="h-5 w-9 rounded-full" />
                </div>
              ))}
            </Card>
          </div>
        ))}
      </div>
    );
  }

  if (!status) {
    return (
      <Card>
        <EmptyState
          icon={<WifiOff {...ICON} />}
          title="Memory settings unavailable"
          description="The local gateway isn't responding, so privacy settings can't be loaded yet. It may still be starting."
          action={
            <Button icon={<RefreshCw {...ICON} />} loading={loading} onClick={() => void fetchStatus()}>
              Retry
            </Button>
          }
        />
      </Card>
    );
  }

  const cfg = status.config;

  const addWatchedDir = (e: React.FormEvent) => {
    e.preventDefault();
    const dir = watchedDirInput.trim();
    if (!dir) return;
    if (!cfg.watchedDirs.includes(dir)) void updateConfig({ watchedDirs: [...cfg.watchedDirs, dir] });
    setWatchedDirInput("");
  };

  const addExcludedApp = (e: React.FormEvent) => {
    e.preventDefault();
    const app = excludedAppInput.trim();
    if (!app) return;
    if (!cfg.excludedApps.includes(app)) void updateConfig({ excludedApps: [...cfg.excludedApps, app] });
    setExcludedAppInput("");
  };

  return (
    <div className="flex flex-col gap-5">
      <GroupedList
        header="Capture"
        footer="Screen text is read with Apple Vision in memory only — screenshots are never saved. Secrets are redacted before anything is written."
      >
        <ListRow
          icon={<Monitor {...ICON} />}
          iconBg="bg-accent"
          title="Screen text capture"
          subtitle={
            status.screenPermissionGranted
              ? "Screen Recording permission granted"
              : "Requires Screen Recording permission in System Settings"
          }
          accessory={
            <Toggle
              label="Screen text capture"
              checked={cfg.screenCaptureEnabled}
              onChange={(v) => void updateConfig({ screenCaptureEnabled: v })}
            />
          }
        />
        <ListRow
          icon={<MessageSquare {...ICON} />}
          iconBg="bg-purple"
          title="Gateway chat capture"
          subtitle="Remember your prompts sent through the UnifyMem gateway"
          accessory={
            <Toggle
              label="Gateway chat capture"
              checked={cfg.captureGatewayChats}
              onChange={(v) => void updateConfig({ captureGatewayChats: v })}
            />
          }
        />
        <ListRow
          icon={<Server {...ICON} />}
          iconBg="bg-teal"
          title={`Prefer ${cfg.preferredBackgroundNode || "peer Mac"} for background work`}
          subtitle="Run embeddings and daily digests on the peer Mac first"
          accessory={
            <Toggle
              label="Prefer peer for background work"
              checked={cfg.preferPeerForBackground}
              onChange={(v) => void updateConfig({ preferPeerForBackground: v })}
            />
          }
        />
        <ListRow
          icon={<Sparkles {...ICON} />}
          iconBg="bg-indigo"
          title="Default context injection"
          subtitle={
            <>
              Override per request with <code className="font-mono">X-UnifyMem-Memory</code>
            </>
          }
          accessory={
            <Select
              size="sm"
              value={cfg.defaultInjectMode}
              onChange={(e) => void updateConfig({ defaultInjectMode: e.target.value as MemoryInjectMode })}
            >
              <option value="off">Off</option>
              <option value="brief">Brief</option>
              <option value="auto">Auto</option>
            </Select>
          }
        />
      </GroupedList>

      <GroupedList
        header={
          <div className="flex items-center justify-between">
            <span>Watched folders</span>
            <Button
              size="sm"
              variant="plain"
              loading={scanning}
              disabled={cfg.watchedDirs.length === 0}
              icon={<RefreshCw {...ICON} />}
              onClick={() => void handleScanDirs()}
            >
              Scan now
            </Button>
          </div>
        }
        footer="Text files in these folders are indexed into memory."
      >
        {cfg.watchedDirs.map((d) => (
          <ListRow
            key={d}
            icon={<Folder {...ICON} />}
            title={<span className="font-mono text-callout">{d}</span>}
            accessory={
              <IconButton
                size="sm"
                label={`Stop watching ${d}`}
                icon={<X {...ICON} />}
                onClick={() => void updateConfig({ watchedDirs: cfg.watchedDirs.filter((x) => x !== d) })}
              />
            }
          />
        ))}
        {cfg.watchedDirs.length === 0 && (
          <div className="px-3 py-2.5 text-callout text-label-2">
            No folders yet. Add a notes or project folder so memory can learn from your documents.
          </div>
        )}
        <form onSubmit={addWatchedDir} className="flex gap-2 px-3 py-2">
          <Input
            size="sm"
            value={watchedDirInput}
            onChange={(e) => setWatchedDirInput(e.target.value)}
            placeholder="/Users/you/Notes"
            className="flex-1 font-mono"
          />
          <Button size="sm" type="submit" icon={<FolderPlus {...ICON} />} disabled={!watchedDirInput.trim()}>
            Add
          </Button>
        </form>
      </GroupedList>

      <GroupedList header="Excluded apps" footer="Nothing is captured while these apps are in front.">
        {cfg.excludedApps.map((app) => (
          <ListRow
            key={app}
            icon={<AppWindow {...ICON} />}
            title={app}
            accessory={
              <IconButton
                size="sm"
                label={`Remove ${app}`}
                icon={<X {...ICON} />}
                onClick={() => void updateConfig({ excludedApps: cfg.excludedApps.filter((x) => x !== app) })}
              />
            }
          />
        ))}
        {cfg.excludedApps.length === 0 && (
          <div className="px-3 py-2.5 text-callout text-label-2">
            No apps excluded. Add password managers or private messengers to keep them out of memory.
          </div>
        )}
        <form onSubmit={addExcludedApp} className="flex gap-2 px-3 py-2">
          <Input
            size="sm"
            value={excludedAppInput}
            onChange={(e) => setExcludedAppInput(e.target.value)}
            placeholder="App name, e.g. Signal"
            className="flex-1"
          />
          <Button size="sm" type="submit" icon={<Plus {...ICON} />} disabled={!excludedAppInput.trim()}>
            Add
          </Button>
        </form>
      </GroupedList>

      <GroupedList header="MCP server" footer="Exposes memory tools to Claude Desktop, Cursor, Codex and Antigravity.">
        <ListRow
          icon={<Plug {...ICON} />}
          iconBg="bg-success"
          title="Enable MCP server"
          subtitle={<span className="font-mono">{baseUrl}/mcp</span>}
          accessory={
            <Toggle
              label="Enable MCP server"
              checked={cfg.mcpEnabled}
              onChange={(v) => void updateConfig({ mcpEnabled: v })}
            />
          }
        />
        <div className="flex flex-col gap-2.5 px-3 py-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <SegmentedControl<McpClient>
              aria-label="MCP client"
              size="sm"
              value={mcpClient}
              onChange={setMcpClient}
              options={[
                { value: "claude", label: "Claude" },
                { value: "cursor", label: "Cursor" },
                { value: "codex", label: "Codex" },
                { value: "antigravity", label: "Antigravity" },
              ]}
            />
            <Button
              size="sm"
              icon={copiedKey === "mcp" ? <Check {...ICON} /> : <Copy {...ICON} />}
              onClick={() => void copy("mcp", mcpConfigs[mcpClient])}
            >
              {copiedKey === "mcp" ? "Copied" : "Copy config"}
            </Button>
          </div>
          <pre className="overflow-x-auto rounded-control bg-surface-2 p-3 font-mono text-callout leading-relaxed text-label">
            <code>{mcpConfigs[mcpClient]}</code>
          </pre>
        </div>
      </GroupedList>

      <GroupedList header="Cleanup" footer="Deleted memory can't be recovered.">
        <ListRow
          icon={<Eraser {...ICON} />}
          title="Clear last hour"
          subtitle="Remove everything captured in the past 60 minutes"
          accessory={
            <Button size="sm" variant="destructive-secondary" onClick={() => setPurgeScope("last_hour")}>
              Clear…
            </Button>
          }
        />
        <ListRow
          icon={<ShieldOff {...ICON} />}
          title="Purge raw captures"
          subtitle="Delete raw OCR and chat text; keep facts and digests"
          accessory={
            <Button size="sm" variant="destructive-secondary" onClick={() => setPurgeScope("raw_events")}>
              Purge…
            </Button>
          }
        />
        <ListRow
          icon={<Trash2 {...ICON} className="text-danger" />}
          title={<span className="text-danger">Erase all memory</span>}
          subtitle={
            <span className="tabular-nums">
              {status.eventCount.toLocaleString()} events · {status.factCount.toLocaleString()} facts ·{" "}
              {formatBytes(status.dbSizeBytes)}
            </span>
          }
          accessory={
            <Button size="sm" variant="destructive" onClick={() => setPurgeScope("all")}>
              Erase…
            </Button>
          }
        />
      </GroupedList>

      <ConfirmDialog
        open={purgeScope !== null}
        destructive
        busy={purging}
        title={purgeScope ? PURGE_COPY[purgeScope].title : ""}
        message={purgeScope ? PURGE_COPY[purgeScope].message : undefined}
        confirmLabel={purgeScope ? PURGE_COPY[purgeScope].confirm : "Confirm"}
        onConfirm={() => void handlePurge()}
        onCancel={() => setPurgeScope(null)}
      />
    </div>
  );
};
