import React, { useRef, useState } from "react";
import { Film, Loader2, Square, Upload, X } from "lucide-react";
import { Badge, Button, Card, EmptyState, Field, IconButton, Input, ProgressBar, TextArea, cn } from "../ui";

interface VideoPanelProps {
  baseUrl: string;
  isPreviewMode: boolean;
  targetNode?: string;
}

export const VideoPanel: React.FC<VideoPanelProps> = ({
  baseUrl,
  isPreviewMode,
  targetNode,
}) => {
  const [prompt, setPrompt] = useState(
    "Slow camera orbit around a sleek obsidian sculpture under soft cyan studio light"
  );
  const [frames, setFrames] = useState(25);
  const [fps, setFps] = useState(16);
  const [initImage, setInitImage] = useState<string | null>(null);
  const [jobId, setJobId] = useState<string | null>(null);
  const [progress, setProgress] = useState(0);
  const [status, setStatus] = useState<string | null>(null);
  const [videoUrl, setVideoUrl] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const fileRef = useRef<HTMLInputElement>(null);

  const handleInitImage = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    const reader = new FileReader();
    reader.onload = () => {
      if (typeof reader.result === "string") setInitImage(reader.result);
    };
    reader.readAsDataURL(file);
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!prompt.trim() || busy) return;
    setBusy(true);
    setProgress(5);
    setVideoUrl(null);
    setStatus("Submitting async video job…");

    try {
      if (isPreviewMode) {
        setJobId("preview-vid-001");
        for (const p of [25, 60, 100]) {
          await new Promise((r) => window.setTimeout(r, 350));
          setProgress(p);
          setStatus(`[Preview Mode] Wan2.2 TI2V job progress: ${p}%`);
        }
        setStatus(
          `[Preview Mode] Completed simulation for ${baseUrl}/v1/videos (${frames} frames @ ${fps} fps).`
        );
        return;
      }

      const headers: Record<string, string> = { "Content-Type": "application/json" };
      if (targetNode) headers["X-UnifyMem-Node"] = targetNode;
      const resp = await fetch(`${baseUrl}/v1/videos`, {
        method: "POST",
        headers,
        body: JSON.stringify({
          model: "video",
          prompt,
          frames,
          fps,
          image: initImage ?? undefined,
        }),
      });
      if (!resp.ok) {
        throw new Error(`HTTP ${resp.status}: ${await resp.text()}`);
      }
      const job = await resp.json();
      const id = job.id ?? job.job_id;
      setJobId(id);
      setStatus(`Job ${id} queued…`);

      // Poll job progress safely
      const evt = new EventSource(`${baseUrl}/v1/unify/jobs/${id}/events`);
      evt.onmessage = (ev) => {
        try {
          const data = JSON.parse(ev.data);
          if (typeof data.progress === "number") setProgress(data.progress);
          if (data.status === "succeeded") {
            const art = data.artifacts?.[0];
            if (art?.url) {
              setVideoUrl(art.url.startsWith("http") ? art.url : `${baseUrl}${art.url}`);
            }
            setStatus("Video generation succeeded.");
            setBusy(false);
            evt.close();
          } else if (data.status === "failed" || data.status === "cancelled") {
            setStatus(`Job ${data.status}: ${data.message ?? ""}`);
            setBusy(false);
            evt.close();
          }
        } catch {
          // ignore
        }
      };
      evt.onerror = () => {
        setStatus("Progress stream disconnected — check Gateway Jobs.");
        setBusy(false);
        evt.close();
      };
      return;
    } catch (err) {
      setStatus(`Error: ${err instanceof Error ? err.message : String(err)}`);
    } finally {
      if (isPreviewMode) setBusy(false);
    }
  };

  const handleCancel = async () => {
    if (!jobId) return;
    if (isPreviewMode) {
      setBusy(false);
      setStatus("Preview job cancelled.");
      return;
    }
    try {
      await fetch(`${baseUrl}/v1/unify/jobs/${jobId}`, { method: "DELETE" });
      setStatus("Cancellation requested.");
    } catch {
      // ignore
    } finally {
      setBusy(false);
    }
  };

  const isError = !!status && /error|failed|cancelled|disconnected/i.test(status);
  const done = !busy && progress >= 100;

  return (
    <div className="grid grid-cols-1 gap-4 lg:grid-cols-5">
      <Card padding="md" className="lg:col-span-2">
        <form onSubmit={(e) => void handleSubmit(e)} className="flex flex-col gap-3">
          <Field label="Prompt">
            <TextArea
              value={prompt}
              onChange={(e) => setPrompt(e.target.value)}
              rows={4}
              className="resize-none"
            />
          </Field>

          <div className="grid grid-cols-2 gap-3">
            <Field label="Frames">
              <Input
                type="number"
                min={8}
                max={121}
                value={frames}
                onChange={(e) => setFrames(Number(e.target.value))}
                className="tabular-nums"
              />
            </Field>
            <Field label="FPS">
              <Input
                type="number"
                min={8}
                max={30}
                value={fps}
                onChange={(e) => setFps(Number(e.target.value))}
                className="tabular-nums"
              />
            </Field>
          </div>

          <Field label="Init frame" hint="Optional — switches to image-to-video.">
            <input
              ref={fileRef}
              type="file"
              accept="image/*"
              onChange={handleInitImage}
              className="hidden"
            />
            <div className="flex items-center gap-2">
              {initImage && (
                <img src={initImage} alt="Init frame" className="h-8 w-8 rounded-[6px] object-cover" />
              )}
              <Button
                icon={<Upload strokeWidth={1.5} />}
                onClick={() => fileRef.current?.click()}
                className="flex-1"
              >
                {initImage ? "Replace image" : "Choose image"}
              </Button>
              {initImage && (
                <IconButton
                  label="Remove init frame"
                  icon={<X strokeWidth={1.5} />}
                  onClick={() => setInitImage(null)}
                />
              )}
            </div>
          </Field>

          <div className="flex items-center gap-2">
            <Button
              type="submit"
              variant="primary"
              loading={busy}
              disabled={!prompt.trim()}
              icon={<Film strokeWidth={1.5} />}
              className="flex-1"
            >
              Generate Video
            </Button>
            {busy && (
              <Button
                variant="destructive-secondary"
                icon={<Square className="fill-current" strokeWidth={1.5} />}
                onClick={() => void handleCancel()}
              >
                Cancel
              </Button>
            )}
          </div>

          <p className="text-caption text-label-3">
            Video jobs run one at a time and wait for unified-memory admission before starting.
          </p>
        </form>
      </Card>

      <Card padding="md" className="flex flex-col gap-3 lg:col-span-3">
        <div className="flex items-center justify-between">
          <h4 className="text-headline text-label">Output</h4>
          {jobId && (
            <Badge tone={busy ? "accent" : isError ? "danger" : done ? "success" : "neutral"}>
              <span className="font-mono">{jobId}</span>
            </Badge>
          )}
        </div>

        <div className="flex min-h-[240px] flex-1 items-center justify-center overflow-hidden rounded-card bg-surface-2 dark:bg-surface-3/60">
          {videoUrl ? (
            <video controls autoPlay loop src={videoUrl} className="max-h-80 w-full" />
          ) : busy ? (
            <div className="flex flex-col items-center gap-2 text-callout text-label-2">
              <Loader2 className="h-5 w-5 animate-spin text-label-3" strokeWidth={1.5} />
              <span className="tabular-nums">Rendering… {progress}%</span>
            </div>
          ) : (
            <EmptyState
              icon={<Film />}
              title="No video yet"
              description="Write a prompt (optionally add an init frame) and press Generate. The job is queued on the gateway and streams progress here."
            />
          )}
        </div>

        {(busy || progress > 0) && (
          <ProgressBar value={progress} tone={isError ? "danger" : done ? "success" : "accent"} />
        )}
        {status && (
          <p className={cn("text-callout", isError ? "text-danger" : "text-label-2")}>{status}</p>
        )}
      </Card>
    </div>
  );
};
