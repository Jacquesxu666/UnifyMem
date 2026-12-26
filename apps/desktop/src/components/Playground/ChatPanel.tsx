import React, { useRef, useState } from "react";
import { Send, ImagePlus, X, Loader2, MessageSquare } from "lucide-react";
import type { RouteAlias } from "../../types";
import { Badge, Button, Card, EmptyState, IconButton, Input, Select, cn } from "../ui";

interface ChatMessage {
  role: "user" | "assistant";
  content: string;
  imageDataUrl?: string;
}

interface ChatPanelProps {
  baseUrl: string;
  aliases: RouteAlias[];
  modelIds: string[];
  isPreviewMode: boolean;
  targetNode?: string;
}

export const ChatPanel: React.FC<ChatPanelProps> = ({
  baseUrl,
  aliases,
  modelIds,
  isPreviewMode,
  targetNode,
}) => {
  const [selectedModel, setSelectedModel] = useState(
    aliases.find((a) => a.alias === "text-default")?.alias ?? modelIds[0] ?? "text-default"
  );
  const [messages, setMessages] = useState<ChatMessage[]>([]);
  const [input, setInput] = useState("");
  const [imageDataUrl, setImageDataUrl] = useState<string | null>(null);
  const [streaming, setStreaming] = useState(false);
  const [loadingHint, setLoadingHint] = useState<string | null>(null);
  const [ttftMs, setTtftMs] = useState<number | null>(null);
  const [tokPerSec, setTokPerSec] = useState<number | null>(null);
  const fileRef = useRef<HTMLInputElement>(null);

  const handleImagePick = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    const reader = new FileReader();
    reader.onload = () => {
      if (typeof reader.result === "string") {
        setImageDataUrl(reader.result);
      }
    };
    reader.readAsDataURL(file);
  };

  const simulatePreviewStream = async (prompt: string) => {
    const reply = `[Preview Mode] Routed "${selectedModel}" → unified memory gateway (${baseUrl}/v1/chat/completions).\n\nReceived: "${prompt.slice(0, 120)}"${imageDataUrl ? " + attached image (vision)" : ""}. Start the desktop app with a running local engine to stream real tokens.`;
    const t0 = performance.now();
    await new Promise((r) => window.setTimeout(r, 140));
    setTtftMs(Math.round(performance.now() - t0));
    const words = reply.split(" ");
    let acc = "";
    for (let i = 0; i < words.length; i++) {
      acc += (i === 0 ? "" : " ") + words[i];
      setMessages((prev) => {
        const next = [...prev];
        next[next.length - 1] = { role: "assistant", content: acc };
        return next;
      });
      await new Promise((r) => window.setTimeout(r, 24));
    }
    const elapsedSec = Math.max(0.05, (performance.now() - t0) / 1000);
    setTokPerSec(Number((words.length / elapsedSec).toFixed(1)));
  };

  const handleSend = async (e?: React.FormEvent) => {
    e?.preventDefault();
    const prompt = input.trim();
    if (!prompt && !imageDataUrl) return;
    if (streaming) return;

    const userMsg: ChatMessage = {
      role: "user",
      content: prompt || "Describe this image.",
      imageDataUrl: imageDataUrl ?? undefined,
    };
    const nextHistory = [...messages, userMsg];
    setMessages([...nextHistory, { role: "assistant", content: "" }]);
    setInput("");
    setImageDataUrl(null);
    setStreaming(true);
    setLoadingHint(null);
    setTtftMs(null);
    setTokPerSec(null);

    try {
      if (isPreviewMode) {
        await simulatePreviewStream(userMsg.content);
        return;
      }

      const t0 = performance.now();
      let firstTokenAt: number | null = null;
      let tokenCount = 0;

      const payloadMessages = nextHistory.map((m) =>
        m.imageDataUrl
          ? {
              role: m.role,
              content: [
                { type: "text", text: m.content },
                { type: "image_url", image_url: { url: m.imageDataUrl } },
              ],
            }
          : { role: m.role, content: m.content }
      );

      const headers: Record<string, string> = { "Content-Type": "application/json" };
      if (targetNode) headers["X-UnifyMem-Node"] = targetNode;
      const resp = await fetch(`${baseUrl}/v1/chat/completions`, {
        method: "POST",
        headers,
        body: JSON.stringify({
          model: selectedModel,
          stream: true,
          messages: payloadMessages,
        }),
      });

      if (!resp.ok || !resp.body) {
        const text = await resp.text();
        throw new Error(`HTTP ${resp.status}: ${text.slice(0, 240)}`);
      }

      const reader = resp.body.getReader();
      const decoder = new TextDecoder();
      let buffer = "";
      let assistantText = "";

      while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        buffer += decoder.decode(value, { stream: true });
        const lines = buffer.split("\n");
        buffer = lines.pop() ?? "";

        for (const raw of lines) {
          const line = raw.trim();
          if (!line) continue;
          if (line.startsWith(":")) {
            setLoadingHint(line.slice(1).trim());
            continue;
          }
          if (!line.startsWith("data:")) continue;
          const data = line.slice(5).trim();
          if (data === "[DONE]") continue;
          try {
            const json = JSON.parse(data);
            const delta = json?.choices?.[0]?.delta?.content;
            if (typeof delta === "string" && delta.length > 0) {
              setLoadingHint(null);
              if (firstTokenAt === null) {
                firstTokenAt = performance.now();
                setTtftMs(Math.round(firstTokenAt - t0));
              }
              tokenCount += 1;
              assistantText += delta;
              setMessages((prev) => {
                const next = [...prev];
                next[next.length - 1] = { role: "assistant", content: assistantText };
                return next;
              });
              const elapsedSec = Math.max(0.05, (performance.now() - firstTokenAt) / 1000);
              setTokPerSec(Number((tokenCount / elapsedSec).toFixed(1)));
            }
          } catch {
            // ignore non-JSON SSE lines
          }
        }
      }
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setMessages((prev) => {
        const next = [...prev];
        next[next.length - 1] = {
          role: "assistant",
          content: `Request error: ${msg}`,
        };
        return next;
      });
    } finally {
      setStreaming(false);
      setLoadingHint(null);
    }
  };

  const chatAliases = aliases.filter((a) =>
    ["chat", "completion", "vision", "tools", "thinking"].includes(a.capability)
  );

  const lastIdx = messages.length - 1;

  return (
    <Card padding="none" className="flex flex-col overflow-hidden">
      {/* Toolbar */}
      <div className="hairline-b flex flex-wrap items-center justify-between gap-2 px-4 py-2.5">
        <div className="flex min-w-0 items-center gap-2">
          <Select
            value={selectedModel}
            onChange={(e) => setSelectedModel(e.target.value)}
            aria-label="Model"
            className="max-w-[280px]"
          >
            <optgroup label="Aliases">
              {chatAliases.map((a) => (
                <option key={a.alias} value={a.alias}>
                  {a.alias} ({a.capability})
                </option>
              ))}
            </optgroup>
            <optgroup label="Models">
              {modelIds.map((id) => (
                <option key={id} value={id}>
                  {id}
                </option>
              ))}
            </optgroup>
          </Select>

          {loadingHint && (
            <Badge tone="warning" icon={<Loader2 className="h-3 w-3 animate-spin" strokeWidth={1.5} />}>
              {loadingHint}
            </Badge>
          )}
        </div>

        {messages.length > 0 && (
          <Button
            size="sm"
            variant="plain"
            disabled={streaming}
            onClick={() => {
              setMessages([]);
              setTtftMs(null);
              setTokPerSec(null);
            }}
          >
            Clear
          </Button>
        )}
      </div>

      {/* Transcript */}
      <div className="h-[380px] overflow-y-auto bg-canvas/40 px-4 py-4">
        {messages.length === 0 ? (
          <EmptyState
            className="h-full"
            icon={<MessageSquare />}
            title="Start a conversation"
            description={
              <>
                Pick a model and send a message — requests stream through the local gateway at{" "}
                <code className="font-mono text-callout">{baseUrl}/v1/chat/completions</code>. Attach
                an image to test vision routing.
              </>
            }
          />
        ) : (
          <div className="flex flex-col gap-2.5">
            {messages.map((m, idx) => {
              const isUser = m.role === "user";
              const showMetrics =
                !isUser && idx === lastIdx && (ttftMs !== null || tokPerSec !== null);
              return (
                <div key={idx} className={cn("flex flex-col", isUser ? "items-end" : "items-start")}>
                  <div
                    className={cn(
                      "max-w-[78%] rounded-2xl px-3 py-2 text-body",
                      isUser
                        ? "rounded-br-md bg-accent text-white"
                        : "rounded-bl-md bg-surface-2 text-label dark:bg-surface-3"
                    )}
                  >
                    {m.imageDataUrl && (
                      <img
                        src={m.imageDataUrl}
                        alt="Attachment"
                        className="mb-1.5 max-h-40 rounded-xl object-cover"
                      />
                    )}
                    <div className="whitespace-pre-wrap break-words">
                      {m.content ||
                        (streaming && idx === lastIdx ? (
                          <span className="text-label-3">…</span>
                        ) : (
                          ""
                        ))}
                    </div>
                  </div>
                  {showMetrics && (
                    <div className="mt-1 px-1 text-caption tabular-nums text-label-3">
                      TTFT {ttftMs !== null ? `${ttftMs} ms` : "—"} ·{" "}
                      {tokPerSec !== null ? `${tokPerSec} tok/s` : "— tok/s"}
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        )}
      </div>

      {/* Composer */}
      <div className="flex flex-col gap-2 border-t border-separator px-4 py-3">
        {imageDataUrl && (
          <div className="flex items-center gap-2 rounded-control bg-fill px-2 py-1.5">
            <img src={imageDataUrl} alt="Preview" className="h-8 w-8 rounded-[6px] object-cover" />
            <span className="flex-1 text-callout text-label-2">Image attached · vision</span>
            <IconButton
              size="sm"
              label="Remove image"
              icon={<X strokeWidth={1.5} />}
              onClick={() => setImageDataUrl(null)}
            />
          </div>
        )}

        <form onSubmit={(e) => void handleSend(e)} className="flex items-center gap-2">
          <input
            ref={fileRef}
            type="file"
            accept="image/*"
            onChange={handleImagePick}
            className="hidden"
          />
          <IconButton
            label="Attach image for vision"
            icon={<ImagePlus strokeWidth={1.5} />}
            onClick={() => fileRef.current?.click()}
          />
          <Input
            type="text"
            value={input}
            onChange={(e) => setInput(e.target.value)}
            placeholder="Message UnifyMem gateway…"
            aria-label="Message"
            className="flex-1"
          />
          <Button
            type="submit"
            variant="primary"
            loading={streaming}
            disabled={!input.trim() && !imageDataUrl}
            icon={<Send strokeWidth={1.5} />}
          >
            Send
          </Button>
        </form>
      </div>
    </Card>
  );
};
