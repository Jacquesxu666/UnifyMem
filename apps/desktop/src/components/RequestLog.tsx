import React, { useState } from "react";
import { Activity, RefreshCw } from "lucide-react";
import type { RequestLogEntry } from "../types";
import { Badge, Card, EmptyState, IconButton, Table, TBody, TD, TH, THead, TR, type Tone } from "./ui";

interface RequestLogProps {
  logs: RequestLogEntry[];
  onRefresh: () => void;
}

function statusTone(status: number): Tone {
  if (status >= 200 && status < 300) return "success";
  if (status === 507) return "warning";
  return "danger";
}

export const RequestLog: React.FC<RequestLogProps> = ({ logs, onRefresh }) => {
  const [spinning, setSpinning] = useState(false);
  return (
    <Card padding="none" className="overflow-hidden">
      <div className="flex items-center justify-between gap-3 px-4 py-2.5">
        <div>
          <h3 className="text-headline text-label">Recent requests</h3>
          <p className="text-caption text-label-2">In-memory ring buffer · prompt text is never logged</p>
        </div>
        <IconButton
          label="Refresh requests"
          icon={<RefreshCw className={spinning ? "animate-spin" : undefined} />}
          onClick={() => {
            setSpinning(true);
            onRefresh();
            window.setTimeout(() => setSpinning(false), 500);
          }}
        />
      </div>
      <div className="border-t border-separator">
        {logs.length === 0 ? (
          <EmptyState
            icon={<Activity />}
            title="No requests yet"
            description="Requests routed through the local gateway appear here with latency and speed. Send a prompt from the Playground to try it."
          />
        ) : (
          <Table>
            <THead>
              <tr>
                <TH className="pl-4">Time</TH>
                <TH>Alias → Model</TH>
                <TH>Capability</TH>
                <TH>Status</TH>
                <TH numeric>Cold start</TH>
                <TH numeric>TTFT</TH>
                <TH numeric className="pr-4">
                  Speed
                </TH>
              </tr>
            </THead>
            <TBody>
              {logs.map((row) => (
                <TR key={row.id} interactive>
                  <TD muted className="whitespace-nowrap pl-4 tabular-nums">
                    {row.timestamp}
                  </TD>
                  <TD className="max-w-[320px] truncate">
                    <span className="font-mono text-callout text-accent">{row.alias}</span>
                    <span className="mx-1.5 text-label-3">→</span>
                    <span className="font-mono text-callout">{row.resolvedModel}</span>
                  </TD>
                  <TD>
                    <Badge>{row.capability}</Badge>
                  </TD>
                  <TD>
                    <Badge tone={statusTone(row.status)} dot>
                      <span className="tabular-nums">{row.status}</span>
                    </Badge>
                  </TD>
                  <TD numeric muted className="whitespace-nowrap">
                    {row.coldStartMs > 0 ? `${row.coldStartMs} ms` : "warm"}
                  </TD>
                  <TD numeric className="whitespace-nowrap">
                    {row.ttftMs > 0 ? `${row.ttftMs} ms` : "—"}
                  </TD>
                  <TD numeric className="whitespace-nowrap pr-4">
                    {row.tokPerSec > 0 ? `${row.tokPerSec.toFixed(1)} tok/s` : "—"}
                  </TD>
                </TR>
              ))}
            </TBody>
          </Table>
        )}
      </div>
    </Card>
  );
};
