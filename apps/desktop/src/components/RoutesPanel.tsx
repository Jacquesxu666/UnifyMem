import React, { useState } from "react";
import { ArrowUp, ArrowDown, Radar, KeyRound, ShieldAlert, Check, Route, Lock, Save, X } from "lucide-react";
import type { DiscoveredService, RouteAlias } from "../types";
import {
  Badge,
  Button,
  Card,
  EmptyState,
  Field,
  IconButton,
  Input,
  Section,
  Select,
  Table,
  TBody,
  TD,
  TH,
  THead,
  TR,
  Toggle,
} from "./ui";

interface RoutesPanelProps {
  aliases: RouteAlias[];
  onSaveAliases: (aliases: RouteAlias[]) => Promise<void>;
  onDiscover: () => Promise<DiscoveredService[]>;
  onSaveCredential: (engineId: string, secret: string) => Promise<void>;
}

export const RoutesPanel: React.FC<RoutesPanelProps> = ({
  aliases,
  onSaveAliases,
  onDiscover,
  onSaveCredential,
}) => {
  const [draft, setDraft] = useState<RouteAlias[]>(aliases);
  const [dirty, setDirty] = useState(false);
  const [saving, setSaving] = useState(false);

  const [scanning, setScanning] = useState(false);
  const [discovered, setDiscovered] = useState<DiscoveredService[] | null>(null);

  const [credEngine, setCredEngine] = useState("omlx-8001");
  const [credSecret, setCredSecret] = useState("");
  const [credSaving, setCredSaving] = useState(false);
  const [credSavedHint, setCredSavedHint] = useState<string | null>(null);

  const moveCandidate = (aliasIdx: number, candIdx: number, dir: -1 | 1) => {
    setDraft((prev) =>
      prev.map((a, i) => {
        if (i !== aliasIdx) return a;
        const next = [...a.candidates];
        const target = candIdx + dir;
        if (target < 0 || target >= next.length) return a;
        [next[candIdx], next[target]] = [next[target], next[candIdx]];
        return { ...a, candidates: next };
      })
    );
    setDirty(true);
  };

  const setFallback = (aliasIdx: number, value: boolean) => {
    setDraft((prev) => prev.map((a, i) => (i === aliasIdx ? { ...a, fallbackOnError: value } : a)));
    setDirty(true);
  };

  const handleSave = async () => {
    setSaving(true);
    try {
      await onSaveAliases(draft);
      setDirty(false);
    } finally {
      setSaving(false);
    }
  };

  const handleRevert = () => {
    setDraft(aliases);
    setDirty(false);
  };

  const handleScan = async () => {
    setScanning(true);
    try {
      const results = await onDiscover();
      setDiscovered(results);
    } finally {
      setScanning(false);
    }
  };

  const updateDiscoveryState = (port: number, adopted: boolean, ignored: boolean) => {
    setDiscovered((prev) => (prev ? prev.map((s) => (s.port === port ? { ...s, adopted, ignored } : s)) : prev));
  };

  const handleSaveKey = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!credSecret.trim()) return;
    setCredSaving(true);
    try {
      await onSaveCredential(credEngine, credSecret.trim());
      setCredSecret("");
      setCredSavedHint(`Saved to Keychain for “${credEngine}”.`);
    } finally {
      setCredSaving(false);
    }
  };

  return (
    <div className="flex flex-col gap-6">
      {/* Alias routing */}
      <Section
        title="Capability Aliases"
        description={
          <>
            Clients request a stable alias such as <code className="font-mono text-label">coder</code>,{" "}
            <code className="font-mono text-label">vision</code> or <code className="font-mono text-label">stt</code>.
            The first available candidate serves the request.
          </>
        }
        actions={
          <>
            {dirty && (
              <Button size="sm" variant="plain" onClick={handleRevert} disabled={saving}>
                Revert
              </Button>
            )}
            <Button
              size="sm"
              variant={dirty ? "primary" : "secondary"}
              icon={<Save strokeWidth={1.5} />}
              disabled={!dirty}
              loading={saving}
              onClick={() => void handleSave()}
            >
              {dirty ? "Save Routes" : "Saved"}
            </Button>
          </>
        }
      >
        {draft.length === 0 ? (
          <Card padding="none">
            <EmptyState
              icon={<Route strokeWidth={1.5} />}
              title="No aliases defined"
              description="Aliases let apps ask for a capability instead of a specific model, so you can swap or fail over models without reconfiguring clients. Add them under [[routes]] in config.toml."
            />
          </Card>
        ) : (
          <div className="grid grid-cols-1 gap-3 lg:grid-cols-2">
            {draft.map((item, aliasIdx) => (
              <Card key={item.alias} padding="none" className="flex flex-col">
                <div className="flex items-center justify-between gap-2 px-3 py-2.5">
                  <div className="flex min-w-0 items-center gap-2">
                    <span className="truncate font-mono text-headline text-label">{item.alias}</span>
                    <Badge tone="accent">{item.capability}</Badge>
                  </div>
                  <label className="flex shrink-0 items-center gap-2 text-callout text-label-2">
                    Fallback on error
                    <Toggle
                      size="sm"
                      checked={item.fallbackOnError}
                      onChange={(v) => setFallback(aliasIdx, v)}
                      label={`Fallback on error for ${item.alias}`}
                    />
                  </label>
                </div>
                <div className="flex flex-col shadow-[inset_0_0.5px_0_var(--separator)] [&>*+*]:shadow-[inset_0_0.5px_0_var(--separator)]">
                  {item.candidates.map((cand, candIdx) => (
                    <div key={cand} className="flex h-9 items-center gap-2 px-3">
                      <span className="w-5 shrink-0 text-caption tabular-nums text-label-3">{candIdx + 1}</span>
                      <span className="min-w-0 flex-1 truncate font-mono text-callout text-label">{cand}</span>
                      {candIdx === 0 && <Badge tone="success">Primary</Badge>}
                      <div className="flex shrink-0 items-center">
                        <IconButton
                          size="sm"
                          label="Move up"
                          icon={<ArrowUp strokeWidth={1.5} />}
                          disabled={candIdx === 0}
                          onClick={() => moveCandidate(aliasIdx, candIdx, -1)}
                        />
                        <IconButton
                          size="sm"
                          label="Move down"
                          icon={<ArrowDown strokeWidth={1.5} />}
                          disabled={candIdx === item.candidates.length - 1}
                          onClick={() => moveCandidate(aliasIdx, candIdx, 1)}
                        />
                      </div>
                    </div>
                  ))}
                  {item.candidates.length === 0 && (
                    <div className="px-3 py-2.5 text-callout text-label-3">
                      No candidates. Requests for this alias will fail.
                    </div>
                  )}
                </div>
              </Card>
            ))}
          </div>
        )}
      </Section>

      <div className="grid grid-cols-1 gap-6 lg:grid-cols-5">
        {/* Service discovery */}
        <Section
          className="lg:col-span-3"
          title="Service Discovery"
          description="Fingerprints local ports to find oMLX, Ollama, ComfyUI and other inference servers, and flags non-model apps."
          actions={
            <Button
              size="sm"
              icon={<Radar strokeWidth={1.5} className={scanning ? "animate-spin" : undefined} />}
              disabled={scanning}
              onClick={() => void handleScan()}
            >
              {scanning ? "Scanning…" : discovered ? "Scan Again" : "Discover"}
            </Button>
          }
        >
          <Card padding="none">
            {discovered === null ? (
              <EmptyState
                icon={<Radar strokeWidth={1.5} />}
                title="Not scanned yet"
                description="Run a scan to detect inference servers on this Mac. Adopted services become route candidates."
                action={
                  <Button variant="primary" loading={scanning} onClick={() => void handleScan()}>
                    Discover Services
                  </Button>
                }
              />
            ) : discovered.length === 0 ? (
              <EmptyState
                icon={<Radar strokeWidth={1.5} />}
                title="No services found"
                description="Nothing is listening on known inference ports. Start Ollama, oMLX or another server, then scan again."
              />
            ) : (
              <div className="px-1 pb-1">
                <Table className="table-fixed">
                  <THead>
                    <tr>
                      <TH numeric className="w-16">
                        Port
                      </TH>
                      <TH>Service</TH>
                      <TH className="w-40 text-right">Action</TH>
                    </tr>
                  </THead>
                  <TBody>
                    {discovered.map((svc) => (
                      <TR key={svc.port}>
                        <TD numeric className="py-1.5 align-top font-mono text-callout">
                          {svc.port}
                        </TD>
                        <TD className="py-1.5">
                          <div className="flex flex-wrap items-center gap-1.5">
                            <span className="text-body text-label">{svc.displayName}</span>
                            <Badge tone="neutral">
                              <span className="font-mono">{svc.serviceKind}</span>
                            </Badge>
                            {svc.requiresAuth && (
                              <Badge tone="warning" icon={<Lock strokeWidth={1.5} />}>
                                Auth required
                              </Badge>
                            )}
                            {!svc.isModelService && (
                              <Badge tone="danger" icon={<ShieldAlert strokeWidth={1.5} />}>
                                Not a model service
                              </Badge>
                            )}
                          </div>
                          {svc.detail && <div className="mt-0.5 text-caption text-label-2">{svc.detail}</div>}
                        </TD>
                        <TD className="py-1.5 text-right">
                          <div className="inline-flex items-center gap-1">
                            {svc.adopted ? (
                              <Badge tone="success" icon={<Check strokeWidth={1.5} />}>
                                Adopted
                              </Badge>
                            ) : (
                              <Button
                                size="sm"
                                variant={svc.isModelService ? "primary" : "secondary"}
                                onClick={() => updateDiscoveryState(svc.port, true, false)}
                              >
                                Adopt
                              </Button>
                            )}
                            {svc.ignored ? (
                              <Badge tone="neutral" icon={<X strokeWidth={1.5} />}>
                                Ignored
                              </Badge>
                            ) : (
                              <Button
                                size="sm"
                                variant="plain"
                                onClick={() => updateDiscoveryState(svc.port, false, true)}
                              >
                                Ignore
                              </Button>
                            )}
                          </div>
                        </TD>
                      </TR>
                    ))}
                  </TBody>
                </Table>
              </div>
            )}
          </Card>
        </Section>

        {/* Upstream credentials */}
        <Section
          className="lg:col-span-2"
          title="Upstream API Keys"
          description={
            <>
              Stored in macOS Keychain (<code className="font-mono">dev.unifymem.upstream</code>), never in plain
              text.
            </>
          }
        >
          <Card padding="md">
            <form onSubmit={(e) => void handleSaveKey(e)} className="flex flex-col gap-3">
              <Field label="Engine">
                <Select
                  value={credEngine}
                  onChange={(e) => {
                    setCredEngine(e.target.value);
                    setCredSavedHint(null);
                  }}
                  className="w-full font-mono"
                >
                  <option value="omlx-8001">omlx-8001 (oMLX :8001)</option>
                  <option value="openai_compat-8080">openai_compat-8080 (strata :8080)</option>
                  <option value="comfyui-8188">comfyui-8188 (ComfyUI :8188)</option>
                </Select>
              </Field>
              <Field label="Bearer key">
                <Input
                  type="password"
                  value={credSecret}
                  onChange={(e) => {
                    setCredSecret(e.target.value);
                    setCredSavedHint(null);
                  }}
                  placeholder="Paste upstream API key"
                  autoComplete="off"
                  className="font-mono"
                  leadingIcon={<KeyRound />}
                />
              </Field>
              <div className="flex items-center justify-between gap-3">
                <span className="min-w-0 text-caption text-success">
                  {credSavedHint && (
                    <span className="inline-flex items-center gap-1">
                      <Check className="h-3 w-3" strokeWidth={1.5} />
                      {credSavedHint}
                    </span>
                  )}
                </span>
                <Button
                  type="submit"
                  variant="primary"
                  icon={<Lock strokeWidth={1.5} />}
                  disabled={!credSecret.trim()}
                  loading={credSaving}
                >
                  Save to Keychain
                </Button>
              </div>
            </form>
          </Card>
        </Section>
      </div>
    </div>
  );
};
