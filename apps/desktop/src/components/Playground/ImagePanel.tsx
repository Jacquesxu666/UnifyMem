import React, { useState } from "react";
import { Image as ImageIcon, Sparkles } from "lucide-react";
import { Button, Card, EmptyState, Field, Input, Select, TextArea, cn } from "../ui";

interface ImagePanelProps {
  baseUrl: string;
  isPreviewMode: boolean;
  targetNode?: string;
}

interface GalleryItem {
  id: string;
  prompt: string;
  size: string;
  url?: string;
  note?: string;
}

export const ImagePanel: React.FC<ImagePanelProps> = ({
  baseUrl,
  isPreviewMode,
  targetNode,
}) => {
  const [prompt, setPrompt] = useState(
    "Minimalist obsidian geometric elephant sculpture, rim lighting, studio render"
  );
  const [negative, setNegative] = useState("blurry, text, watermark");
  const [size, setSize] = useState("1024x1024");
  const [steps, setSteps] = useState(20);
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState<string | null>(null);
  const [gallery, setGallery] = useState<GalleryItem[]>([]);

  const handleGenerate = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!prompt.trim() || busy) return;
    setBusy(true);
    setStatus("Submitting image generation request…");

    try {
      if (isPreviewMode) {
        await new Promise((r) => window.setTimeout(r, 600));
        setGallery((prev) => [
          {
            id: String(Date.now()),
            prompt,
            size,
            note: `Preview job queued for ${baseUrl}/v1/images/generations (${steps} steps)`,
          },
          ...prev,
        ]);
        setStatus("Preview complete (run desktop app with ComfyUI for real renders).");
        return;
      }

      const headers: Record<string, string> = { "Content-Type": "application/json" };
      if (targetNode) headers["X-UnifyMem-Node"] = targetNode;
      const resp = await fetch(`${baseUrl}/v1/images/generations`, {
        method: "POST",
        headers,
        body: JSON.stringify({
          model: "image",
          prompt,
          negative_prompt: negative,
          size,
          steps,
        }),
      });
      if (!resp.ok) {
        throw new Error(`HTTP ${resp.status}: ${await resp.text()}`);
      }
      const data = await resp.json();
      const first = data?.data?.[0];
      const url = first?.url
        ? first.url.startsWith("http")
          ? first.url
          : `${baseUrl}${first.url}`
        : first?.b64_json
          ? `data:image/png;base64,${first.b64_json}`
          : undefined;

      setGallery((prev) => [
        { id: String(Date.now()), prompt, size, url },
        ...prev,
      ]);
      setStatus("Image generated.");
    } catch (err) {
      setStatus(`Error: ${err instanceof Error ? err.message : String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const isError = !!status && status.startsWith("Error");

  return (
    <div className="grid grid-cols-1 gap-4 lg:grid-cols-5">
      <Card padding="md" className="lg:col-span-2">
        <form onSubmit={(e) => void handleGenerate(e)} className="flex flex-col gap-3">
          <Field label="Prompt">
            <TextArea
              value={prompt}
              onChange={(e) => setPrompt(e.target.value)}
              rows={4}
              className="resize-none"
            />
          </Field>

          <Field label="Negative prompt">
            <Input type="text" value={negative} onChange={(e) => setNegative(e.target.value)} />
          </Field>

          <div className="grid grid-cols-2 gap-3">
            <Field label="Size">
              <Select value={size} onChange={(e) => setSize(e.target.value)} className="w-full">
                <option value="512x512">512×512</option>
                <option value="768x768">768×768</option>
                <option value="1024x1024">1024×1024</option>
                <option value="1024x768">1024×768</option>
              </Select>
            </Field>
            <Field label="Steps">
              <Input
                type="number"
                min={1}
                max={60}
                value={steps}
                onChange={(e) => setSteps(Number(e.target.value))}
                className="tabular-nums"
              />
            </Field>
          </div>

          <Button
            type="submit"
            variant="primary"
            loading={busy}
            disabled={!prompt.trim()}
            icon={<Sparkles strokeWidth={1.5} />}
            className="w-full"
          >
            Generate Image
          </Button>

          {status && (
            <p className={cn("text-callout", isError ? "text-danger" : "text-label-2")}>{status}</p>
          )}
        </form>
      </Card>

      <Card padding="md" className="lg:col-span-3">
        <div className="mb-3 flex items-center justify-between">
          <h4 className="text-headline text-label">Gallery</h4>
          {gallery.length > 0 && (
            <span className="text-caption tabular-nums text-label-3">
              {gallery.length} {gallery.length === 1 ? "image" : "images"}
            </span>
          )}
        </div>

        {gallery.length === 0 ? (
          <EmptyState
            className="min-h-[256px]"
            icon={<ImageIcon />}
            title="No images yet"
            description="Describe an image and press Generate — the gateway routes it to the local image backend (e.g. ComfyUI). Results collect here."
          />
        ) : (
          <div className="grid grid-cols-2 gap-3 xl:grid-cols-3">
            {gallery.map((item) => (
              <figure key={item.id} className="flex flex-col gap-1.5">
                {item.url ? (
                  <img
                    src={item.url}
                    alt={item.prompt}
                    className="aspect-square w-full rounded-card bg-surface-2 object-cover"
                  />
                ) : (
                  <div className="flex aspect-square items-center justify-center rounded-card bg-surface-2 p-3 text-center text-caption text-label-2 dark:bg-surface-3">
                    {item.note}
                  </div>
                )}
                <figcaption className="min-w-0 px-0.5">
                  <div className="truncate text-callout text-label" title={item.prompt}>
                    {item.prompt}
                  </div>
                  <div className="text-caption tabular-nums text-label-3">{item.size}</div>
                </figcaption>
              </figure>
            ))}
          </div>
        )}
      </Card>
    </div>
  );
};
