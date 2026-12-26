import React, { useState } from "react";
import {
  Cpu,
  Plus,
  Power,
  Trash2,
  Zap,
  Server,
  Globe,
  Wifi,
  AlertCircle,
  Network,
} from "lucide-react";
import type {
  ClusterSnapshot,
  PeerNodeConfig,
  PeerNodeStatus,
  PeerTransport,
} from "../types";
import { formatBytes } from "../api";
import {
  Badge,
  Button,
  Card,
  ConfirmDialog,
  EmptyState,
  Field,
  IconButton,
  Input,
  ProgressBar,
  Section,
  Select,
  Sheet,
  Skeleton,
  StackedBar,
  Stat,
  StatusDot,
  Table,
  TBody,
  TD,
  TR,
  cn,
  type Tone,
} from "./ui";

interface ClusterPanelProps {
  cluster: ClusterSnapshot | null;
  onRefresh: () => void;
  onAddPeer: (peer: PeerNodeConfig, apiKey?: string) => Promise<void>;
  onRemovePeer: (peerId: string) => Promise<void>;
  onUnloadPeerModel: (peerId: string, modelId: string) => Promise<void>;
}

const ICON = { strokeWidth: 1.5 } as const;

function transportBadge(transport: PeerTransport): { label: string; icon: React.ReactNode; tone: Tone } {
  switch (transport) {
    case "thunderbolt5":
      return { label: "Thunderbolt 5", icon: <Zap {...ICON} />, tone: "accent" };
    case "tailscale":
      return { label: "Tailscale", icon: <Globe {...ICON} />, tone: "neutral" };
    case "lan":
      return { label: "LAN", icon: <Wifi {...ICON} />, tone: "neutral" };
    default:
      return { label: "Local", icon: <Server {...ICON} />, tone: "neutral" };
  }
}

/** Segment colors: local node is accent, peers cycle through secondary system colors. */
const PEER_COLORS = ["bg-purple", "bg-teal", "bg-indigo", "bg-warning"];
const nodeColor = (idx: number) => (idx === 0 ? "bg-accent" : PEER_COLORS[(idx - 1) % PEER_COLORS.length]);

const DEFAULT_URL = "http://studio-2.local:11435";

type PendingAction =
  | { kind: "remove"; node: PeerNodeStatus }
  | { kind: "unload"; node: PeerNodeStatus; modelId: string; modelName: string };

export const ClusterPanel: React.FC<ClusterPanelProps> = ({
  cluster,
  onAddPeer,
  onRemovePeer,
  onUnloadPeerModel,
}) => {
  const [showAdd, setShowAdd] = useState(false);
  const [peerId, setPeerId] = useState("");
  const [peerName, setPeerName] = useState("");
  const [peerUrl, setPeerUrl] = useState(DEFAULT_URL);
  const [transport, setTransport] = useState<PeerTransport>("thunderbolt5");
  const [apiKey, setApiKey] = useState("");
  const [submitting, setSubmitting] = useState(false);

  const [pending, setPending] = useState<PendingAction | null>(null);
  const [busy, setBusy] = useState(false);

  if (!cluster) {
    return (
      <div className="flex flex-col gap-4">
        <Card padding="lg" className="flex flex-col gap-3">
          <Skeleton className="h-4 w-40" />
          <Skeleton className="h-7 w-56" />
          <Skeleton className="h-2.5 w-full" />
        </Card>
        <div className="grid grid-cols-1 gap-4 xl:grid-cols-2">
          <Skeleton className="h-40 rounded-card" />
          <Skeleton className="h-40 rounded-card" />
        </div>
      </div>
    );
  }

  const { summary } = cluster;
  const usedPct = summary.totalBytes > 0 ? Math.round((summary.usedBytes / summary.totalBytes) * 100) : 0;
  const nodes: PeerNodeStatus[] = [cluster.localNode, ...cluster.peers];

  const handleAddSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!peerId.trim() || !peerUrl.trim()) return;
    setSubmitting(true);
    try {
      await onAddPeer(
        {
          id: peerId.trim(),
          name: peerName.trim() || peerId.trim(),
          baseUrl: peerUrl.trim().replace(/\/+$/, ""),
          apiKeyRef: apiKey.trim() ? `peer-${peerId.trim()}` : null,
          role: "worker",
          transport,
          enabled: true,
        },
        apiKey.trim() || undefined
      );
      setPeerId("");
      setPeerName("");
      setPeerUrl(DEFAULT_URL);
      setApiKey("");
      setShowAdd(false);
    } finally {
      setSubmitting(false);
    }
  };

  const confirmPending = async () => {
    if (!pending) return;
    setBusy(true);
    try {
      if (pending.kind === "remove") await onRemovePeer(pending.node.id);
      else await onUnloadPeerModel(pending.node.id, pending.modelId);
      setPending(null);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex flex-col gap-6">
      {/* Pool summary */}
      <Card padding="lg" className="flex flex-col gap-4">
        <div className="flex flex-wrap items-start justify-between gap-4">
          <div className="flex flex-wrap gap-8">
            <Stat label="Pooled memory" value={formatBytes(summary.totalBytes, 0)} />
            <Stat label="In use" value={formatBytes(summary.usedBytes)} hint={`${usedPct}% of pool`} />
            <Stat label="Free" value={formatBytes(summary.freeBytes)} />
            <Stat
              label="Nodes online"
              value={`${summary.onlineCount}/${summary.nodeCount}`}
              tone={summary.onlineCount < summary.nodeCount ? "warning" : undefined}
            />
          </div>
          <div className="flex items-center gap-2">
            <Button variant="primary" icon={<Plus {...ICON} />} onClick={() => setShowAdd(true)}>
              Add Peer
            </Button>
          </div>
        </div>
        <StackedBar
          total={summary.totalBytes}
          height={8}
          legend
          format={(v) => formatBytes(v)}
          segments={nodes.map((n, i) => ({
            value: n.online ? n.usedBytes : 0,
            className: nodeColor(i),
            label: n.online ? n.name : `${n.name} (offline)`,
          }))}
        />
      </Card>

      {/* Nodes */}
      <Section
        title="Nodes"
        description="Each Mac contributes its unified memory to the pool."
      >
        <div className="grid grid-cols-1 gap-4 xl:grid-cols-2">
          {nodes.map((node, idx) => (
            <NodeCard
              key={node.id}
              node={node}
              color={nodeColor(idx)}
              onRemove={() => setPending({ kind: "remove", node })}
              onUnload={(modelId, modelName) => setPending({ kind: "unload", node, modelId, modelName })}
            />
          ))}
        </div>
        {cluster.peers.length === 0 && (
          <Card padding="none" className="mt-2">
            <EmptyState
              icon={<Network {...ICON} />}
              title="No peer nodes yet"
              description="Add another Mac on Thunderbolt, LAN or Tailscale to pool its memory. Models can then be loaded on whichever node has room."
              action={
                <Button variant="primary" icon={<Plus {...ICON} />} onClick={() => setShowAdd(true)}>
                  Add Peer
                </Button>
              }
            />
          </Card>
        )}
      </Section>

      {/* Add peer sheet */}
      <Sheet open={showAdd} onClose={() => !submitting && setShowAdd(false)} width={440} labelledBy="add-peer-title">
        <form onSubmit={(e) => void handleAddSubmit(e)} className="flex flex-col gap-4 p-5">
          <div>
            <h3 id="add-peer-title" className="text-headline text-label">
              Add Peer Node
            </h3>
            <p className="mt-0.5 text-callout text-label-2">
              The peer must be running UnifyMem. It will be probed before it joins the pool.
            </p>
          </div>
          <div className="grid grid-cols-2 gap-3">
            <Field label="ID">
              <Input
                required
                value={peerId}
                onChange={(e) => setPeerId(e.target.value)}
                placeholder="studio-2"
                className="font-mono"
              />
            </Field>
            <Field label="Display name">
              <Input value={peerName} onChange={(e) => setPeerName(e.target.value)} placeholder="Mac Studio 2" />
            </Field>
          </div>
          <Field label="Base URL">
            <Input
              required
              value={peerUrl}
              onChange={(e) => setPeerUrl(e.target.value)}
              placeholder={DEFAULT_URL}
              className="font-mono"
            />
          </Field>
          <div className="grid grid-cols-2 gap-3">
            <Field label="Transport">
              <Select
                value={transport}
                onChange={(e) => setTransport(e.target.value as PeerTransport)}
                className="w-full"
              >
                <option value="thunderbolt5">Thunderbolt 5</option>
                <option value="lan">LAN</option>
                <option value="tailscale">Tailscale</option>
                <option value="custom">Custom</option>
              </Select>
            </Field>
            <Field label="Bearer key" hint="Optional · stored in Keychain">
              <Input
                type="password"
                value={apiKey}
                onChange={(e) => setApiKey(e.target.value)}
                placeholder="Optional"
                autoComplete="off"
                className="font-mono"
              />
            </Field>
          </div>
          <div className="flex justify-end gap-2 pt-1">
            <Button onClick={() => setShowAdd(false)} disabled={submitting}>
              Cancel
            </Button>
            <Button type="submit" variant="primary" loading={submitting} disabled={!peerId.trim() || !peerUrl.trim()}>
              Save &amp; Probe
            </Button>
          </div>
        </form>
      </Sheet>

      <ConfirmDialog
        open={pending !== null}
        destructive
        busy={busy}
        icon={pending?.kind === "unload" ? <Power /> : <Trash2 />}
        title={
          pending?.kind === "remove"
            ? `Remove “${pending.node.name}”?`
            : pending?.kind === "unload"
              ? `Unload ${pending.modelName}?`
              : ""
        }
        message={
          pending?.kind === "remove"
            ? "Its memory leaves the pool and routes pointing at it fall back to other nodes. You can add it again later."
            : pending?.kind === "unload"
              ? `Frees its memory on ${pending.node.name}. In-flight requests to this model will fail.`
              : undefined
        }
        confirmLabel={pending?.kind === "unload" ? "Unload" : "Remove"}
        onConfirm={() => void confirmPending()}
        onCancel={() => setPending(null)}
      />
    </div>
  );
};

const NodeCard: React.FC<{
  node: PeerNodeStatus;
  color: string;
  onRemove: () => void;
  onUnload: (modelId: string, modelName: string) => void;
}> = ({ node, color, onRemove, onUnload }) => {
  const tb = transportBadge(node.transport);
  const isLocal = node.role === "primary";
  const pct = node.totalBytes > 0 ? Math.round((node.usedBytes / node.totalBytes) * 100) : 0;
  const resident = node.models.filter((m) => m.resident);
  const onDisk = node.models.length - resident.length;
  const barTone: Tone = pct >= 90 ? "danger" : pct >= 75 ? "warning" : "accent";

  return (
    <Card padding="none" className="flex flex-col">
      <div className="flex items-start justify-between gap-3 p-4">
        <div className="flex min-w-0 items-start gap-3">
          <span className={cn("flex h-8 w-8 shrink-0 items-center justify-center rounded-[8px] text-white", color)}>
            <Cpu className="h-4 w-4" strokeWidth={1.5} />
          </span>
          <div className="min-w-0">
            <div className="flex flex-wrap items-center gap-1.5">
              <span className="truncate text-headline text-label">{node.name}</span>
              {isLocal && <Badge tone="neutral">This Mac</Badge>}
              <Badge tone={tb.tone} icon={tb.icon}>
                {tb.label}
              </Badge>
              <Badge tone={node.online ? "success" : "danger"} dot>
                {node.online ? "Online" : "Offline"}
              </Badge>
            </div>
            <div className="mt-0.5 truncate font-mono text-caption text-label-2">
              {node.baseUrl}
              {node.latencyMs != null && node.online && <span className="tabular-nums"> · {node.latencyMs} ms</span>}
            </div>
          </div>
        </div>
        {!isLocal && (
          <IconButton size="sm" label="Remove peer" icon={<Trash2 strokeWidth={1.5} />} onClick={onRemove} />
        )}
      </div>

      <div className="px-4 pb-4">
        {node.online ? (
          <div className="flex flex-col gap-1.5">
            <div className="flex items-center justify-between text-caption text-label-2">
              <span>{node.chip ?? "Unified memory"}</span>
              <span className="tabular-nums text-label">
                {formatBytes(node.usedBytes)} / {formatBytes(node.totalBytes, 0)}{" "}
                <span className="text-label-2">({pct}%)</span>
              </span>
            </div>
            <ProgressBar value={pct} tone={barTone} />
          </div>
        ) : (
          <div className="flex items-start gap-2 rounded-control bg-danger/10 px-3 py-2 text-callout text-danger">
            <AlertCircle className="mt-px h-3.5 w-3.5 shrink-0" strokeWidth={1.5} />
            <span>{node.error || "Peer unreachable. Check that it is powered on and UnifyMem is running."}</span>
          </div>
        )}
      </div>

      <div className="hairline-b" />
      <div className="flex items-center gap-1.5 px-4 pb-1 pt-3 text-caption font-medium text-label-2">
        Loaded models
        <span className="tabular-nums">({resident.length})</span>
        {onDisk > 0 && <span className="font-normal text-label-3">· {onDisk} on disk</span>}
      </div>
      {resident.length > 0 ? (
        <div className="px-1 pb-2">
          <Table className="table-fixed">
            <TBody>
              {resident.map((m) => (
                <TR key={m.id}>
                  <TD>
                    <div className="truncate font-mono text-callout">{m.name}</div>
                    <div className="truncate text-caption text-label-2">
                      {m.engine} · {m.pinPolicy}
                    </div>
                  </TD>
                  <TD numeric muted className="w-24 whitespace-nowrap text-callout">
                    {formatBytes(m.sizeBytes)}
                  </TD>
                  <TD className="w-20 text-right">
                    {!isLocal && node.online && (
                      <Button
                        size="sm"
                        variant="plain"
                        icon={<Power strokeWidth={1.5} />}
                        onClick={() => onUnload(m.id, m.name)}
                      >
                        Unload
                      </Button>
                    )}
                  </TD>
                </TR>
              ))}
            </TBody>
          </Table>
        </div>
      ) : (
        <div className="flex items-center gap-2 px-4 pb-4 pt-1 text-callout text-label-3">
          <StatusDot tone="neutral" />
          {node.online ? "No models loaded. Load one from Models or route traffic here." : "Unavailable while offline."}
        </div>
      )}
    </Card>
  );
};
