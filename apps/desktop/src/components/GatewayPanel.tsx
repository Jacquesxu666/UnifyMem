import React, { useState } from "react";
import { Copy, Check, Globe, KeyRound, Radio, Shield, RefreshCw, AlertTriangle, Boxes } from "lucide-react";
import type { GatewayStatus, RequestLogEntry } from "../types";
import { formatBytes } from "../api";
import { RequestLog } from "./RequestLog";
import { IntegrationSnippets } from "./IntegrationSnippets";
import {
  Badge,
  Button,
  Card,
  ConfirmDialog,
  EmptyState,
  GroupedList,
  IconButton,
  ListRow,
  Table,
  TBody,
  TD,
  TH,
  THead,
  TR,
  Toggle,
} from "./ui";

interface GatewayPanelProps {
  gateway: GatewayStatus;
  logs: RequestLogEntry[];
  onRefreshLogs: () => void;
  onToggleRemote: (enabled: boolean) => void;
  onCopyApiKey: () => Promise<void>;
  onRegenerateApiKey: () => Promise<void>;
}

export const GatewayPanel: React.FC<GatewayPanelProps> = ({
  gateway,
  logs,
  onRefreshLogs,
  onToggleRemote,
  onCopyApiKey,
  onRegenerateApiKey,
}) => {
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const [regenBusy, setRegenBusy] = useState(false);
  const [confirmRegen, setConfirmRegen] = useState(false);

  const localBaseUrl = `http://${gateway.host}:${gateway.port}/v1`;
  const remoteBaseUrl = gateway.tailscaleIp
    ? `http://${gateway.tailscaleIp}:${gateway.port}/v1`
    : `http://<tailscale-ip>:${gateway.port}/v1`;
  const activeUrl = gateway.remoteEnabled ? remoteBaseUrl : localBaseUrl;
  const sampleModel = gateway.models.find((m) => m.capabilities?.includes("chat"))?.id ?? "text-default";

  const curlSnippet = `curl ${activeUrl}/chat/completions \\
  -H "Content-Type: application/json" \\
  -H "Authorization: Bearer $UNIFYMEM_API_KEY" \\
  -d '{
    "model": "${sampleModel}",
    "messages": [{"role": "user", "content": "Hello from UnifyMem"}]
  }'`;

  const handleCopy = async (key: string, text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedKey(key);
      window.setTimeout(() => setCopiedKey(null), 1600);
    } catch {
      // clipboard unavailable
    }
  };

  const copyIcon = (key: string) => (copiedKey === key ? <Check className="text-success" /> : <Copy />);

  return (
    <div className="flex flex-col gap-5">
      {!gateway.running && (
        <div className="flex items-start gap-3 rounded-card bg-danger/10 px-4 py-3">
          <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-danger" strokeWidth={1.75} />
          <div>
            <div className="text-headline text-label">
              Gateway isn't running on {gateway.host}:{gateway.port}
            </div>
            <div className="mt-0.5 text-callout text-label-2">
              {gateway.lastError ||
                "The port may be in use by another process, or the gateway is still starting. Free the port and relaunch UnifyMem."}
            </div>
          </div>
        </div>
      )}

      <div className="grid grid-cols-1 gap-5 lg:grid-cols-2">
        <GroupedList
          header="Connection"
          footer="Never expose the gateway directly to the public internet — use Tailscale or an SSH tunnel."
        >
          <ListRow
            icon={<Radio />}
            iconBg={gateway.running ? "bg-success" : "bg-danger"}
            title="OpenAI-compatible gateway"
            subtitle={`${gateway.activeClients} active client${gateway.activeClients === 1 ? "" : "s"}`}
            accessory={
              <Badge tone={gateway.running ? "success" : "danger"} dot>
                {gateway.running ? "Online" : "Offline"}
              </Badge>
            }
          />
          <ListRow
            title="Base URL"
            subtitle={<span className="font-mono">{localBaseUrl}</span>}
            accessory={
              <Button size="sm" variant="secondary" icon={copyIcon("url")} onClick={() => void handleCopy("url", localBaseUrl)}>
                {copiedKey === "url" ? "Copied" : "Copy"}
              </Button>
            }
          />
          <ListRow
            icon={<Globe />}
            iconBg="bg-accent"
            title="Remote access (Tailscale / LAN)"
            subtitle={
              gateway.remoteEnabled
                ? `Listening on ${gateway.tailscaleIp ?? "LAN"} · Bearer key required`
                : "Loopback only (127.0.0.1)"
            }
            accessory={
              <Toggle
                checked={gateway.remoteEnabled}
                onChange={onToggleRemote}
                label="Remote Tailscale/LAN access"
              />
            }
          />
          <ListRow
            icon={<KeyRound />}
            iconBg="bg-warning"
            title="API key"
            subtitle={<span className="font-mono">{gateway.apiKeyHint}</span>}
            accessory={
              <>
                {gateway.hasApiKey && (
                  <Button size="sm" variant="secondary" icon={<Copy />} onClick={() => void onCopyApiKey()}>
                    Copy
                  </Button>
                )}
                {(gateway.remoteEnabled || gateway.hasApiKey) ? (
                  <Button
                    size="sm"
                    variant="secondary"
                    icon={<RefreshCw />}
                    loading={regenBusy}
                    onClick={() => (gateway.hasApiKey ? setConfirmRegen(true) : void regenerate())}
                  >
                    {gateway.hasApiKey ? "Regenerate" : "Generate"}
                  </Button>
                ) : (
                  <span className="inline-flex items-center gap-1 text-caption text-label-3">
                    <Shield className="h-3 w-3" strokeWidth={1.75} />
                    Created when remote is on
                  </span>
                )}
              </>
            }
          />
        </GroupedList>

        <div className="flex flex-col gap-1.5">
          <div className="px-3 text-callout font-medium text-label-2">Quick start</div>
          <Card padding="none" className="relative flex flex-1 flex-col overflow-hidden">
            <Button
              size="sm"
              variant="secondary"
              className="absolute right-3 top-3"
              icon={copyIcon("curl")}
              onClick={() => void handleCopy("curl", curlSnippet)}
            >
              {copiedKey === "curl" ? "Copied" : "Copy"}
            </Button>
            <pre className="flex-1 overflow-x-auto bg-surface-2 px-4 py-3 pr-24 font-mono text-callout leading-relaxed text-label">
              <code>{curlSnippet}</code>
            </pre>
            <div className="border-t border-separator px-4 py-2 text-caption text-label-2">
              Supports <code className="font-mono text-label">/v1/models</code>,{" "}
              <code className="font-mono text-label">/v1/chat/completions</code>,{" "}
              <code className="font-mono text-label">/v1/embeddings</code>, audio and images.
            </div>
          </Card>
        </div>
      </div>

      <Card padding="none" className="overflow-hidden">
        <div className="flex items-center justify-between gap-3 px-4 py-2.5">
          <div>
            <h3 className="text-headline text-label">
              Models served at <code className="font-mono">/v1/models</code>
            </h3>
            <p className="text-caption text-label-2">Aggregated across every detected engine and worker</p>
          </div>
          <span className="text-callout tabular-nums text-label-2">{gateway.models.length} models</span>
        </div>
        <div className="border-t border-separator">
          {gateway.models.length === 0 ? (
            <EmptyState
              icon={<Boxes />}
              title="No models advertised"
              description="Start a local engine (Ollama, MLX, LM Studio…) — its models are published here automatically."
            />
          ) : (
            <Table>
              <THead>
                <tr>
                  <TH className="pl-4">Model ID</TH>
                  <TH>Engine</TH>
                  <TH numeric>Port</TH>
                  <TH numeric>Footprint</TH>
                  <TH>State</TH>
                  <TH className="w-12 pr-4" />
                </tr>
              </THead>
              <TBody>
                {gateway.models.map((m) => (
                  <TR key={m.id} interactive>
                    <TD className="max-w-[340px] truncate pl-4 font-mono text-callout">{m.id}</TD>
                    <TD muted>{m.ownedBy}</TD>
                    <TD numeric muted className="font-mono text-callout">
                      {m.port}
                    </TD>
                    <TD numeric muted>
                      {m.footprintBytes ? formatBytes(m.footprintBytes) : "—"}
                    </TD>
                    <TD>
                      <Badge tone={m.resident ? "success" : "neutral"} dot>
                        {m.resident ? "Loaded" : "On disk"}
                      </Badge>
                    </TD>
                    <TD className="pr-4 text-right">
                      <IconButton
                        size="sm"
                        label={`Copy ${m.id}`}
                        icon={copyIcon(`m:${m.id}`)}
                        onClick={() => void handleCopy(`m:${m.id}`, m.id)}
                      />
                    </TD>
                  </TR>
                ))}
              </TBody>
            </Table>
          )}
        </div>
      </Card>

      <RequestLog logs={logs} onRefresh={onRefreshLogs} />
      <IntegrationSnippets baseUrl={activeUrl} />

      <ConfirmDialog
        open={confirmRegen}
        title="Regenerate API key?"
        message="The current key stops working immediately. Every remote client must be updated with the new key."
        confirmLabel="Regenerate"
        destructive
        icon={<KeyRound />}
        busy={regenBusy}
        onCancel={() => setConfirmRegen(false)}
        onConfirm={() => void regenerate().then(() => setConfirmRegen(false))}
      />
    </div>
  );

  async function regenerate() {
    setRegenBusy(true);
    try {
      await onRegenerateApiKey();
    } finally {
      setRegenBusy(false);
    }
  }
};
