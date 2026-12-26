import React, { useEffect, useState } from "react";
import { MessageSquare, Mic, Image as ImageIcon, Film } from "lucide-react";
import type { PeerNodeStatus, RouteAlias } from "../../types";
import { fetchClusterStatus } from "../../api";
import { SegmentedControl, Select } from "../ui";
import { ChatPanel } from "./ChatPanel";
import { SpeechPanel } from "./SpeechPanel";
import { ImagePanel } from "./ImagePanel";
import { VideoPanel } from "./VideoPanel";

interface PlaygroundProps {
  baseUrl: string;
  aliases: RouteAlias[];
  modelIds: string[];
  isPreviewMode: boolean;
}

type Modality = "chat" | "speech" | "image" | "video";
type TargetNode = string;

export const Playground: React.FC<PlaygroundProps> = ({
  baseUrl,
  aliases,
  modelIds,
  isPreviewMode,
}) => {
  const [modality, setModality] = useState<Modality>("chat");
  const [targetNode, setTargetNode] = useState<TargetNode>("auto");
  const [peers, setPeers] = useState<PeerNodeStatus[]>([]);

  useEffect(() => {
    let alive = true;
    fetchClusterStatus()
      .then((snap) => {
        if (alive) setPeers(snap.peers ?? []);
      })
      .catch(() => undefined);
    return () => {
      alive = false;
    };
  }, []);

  const tabs: { value: Modality; label: string; icon: React.ReactNode }[] = [
    { value: "chat", label: "Chat & Vision", icon: <MessageSquare className="h-3.5 w-3.5" strokeWidth={1.5} /> },
    { value: "speech", label: "Speech", icon: <Mic className="h-3.5 w-3.5" strokeWidth={1.5} /> },
    { value: "image", label: "Image", icon: <ImageIcon className="h-3.5 w-3.5" strokeWidth={1.5} /> },
    { value: "video", label: "Video", icon: <Film className="h-3.5 w-3.5" strokeWidth={1.5} /> },
  ];

  const nodeHeader = targetNode === "auto" ? undefined : targetNode;

  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <SegmentedControl<Modality>
          aria-label="Modality"
          value={modality}
          onChange={setModality}
          options={tabs}
        />

        <div className="flex flex-wrap items-center gap-3">
          <span className="text-callout text-label-3">
            Gateway <code className="font-mono text-label-2">{baseUrl}/v1</code>
          </span>
          {peers.length > 0 && (
          <Select
            value={targetNode}
            onChange={(e) => setTargetNode(e.target.value as TargetNode)}
            aria-label="Target cluster node"
          >
            <option value="auto">Node: Auto</option>
            <option value="local">This Mac</option>
            {peers.map((p) => (
              <option key={p.id} value={p.id} disabled={!p.online}>
                {p.name}
                {p.online ? "" : " (offline)"}
              </option>
            ))}
          </Select>
          )}
        </div>
      </div>

      {modality === "chat" && (
        <ChatPanel
          baseUrl={baseUrl}
          aliases={aliases}
          modelIds={modelIds}
          isPreviewMode={isPreviewMode}
          targetNode={nodeHeader}
        />
      )}
      {modality === "speech" && (
        <SpeechPanel baseUrl={baseUrl} isPreviewMode={isPreviewMode} targetNode={nodeHeader} />
      )}
      {modality === "image" && (
        <ImagePanel baseUrl={baseUrl} isPreviewMode={isPreviewMode} targetNode={nodeHeader} />
      )}
      {modality === "video" && (
        <VideoPanel baseUrl={baseUrl} isPreviewMode={isPreviewMode} targetNode={nodeHeader} />
      )}
    </div>
  );
};
