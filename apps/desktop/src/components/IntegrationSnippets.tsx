import React, { useState } from "react";
import { Check, Copy } from "lucide-react";
import { Button, Card, SegmentedControl } from "./ui";

interface IntegrationSnippetsProps {
  baseUrl: string;
}

type ClientId = "cursor" | "continue" | "openwebui" | "python" | "curl";

export const IntegrationSnippets: React.FC<IntegrationSnippetsProps> = ({ baseUrl }) => {
  const [active, setActive] = useState<ClientId>("cursor");
  const [copied, setCopied] = useState(false);

  const snippets: Record<ClientId, { label: string; note: string; code: string }> = {
    cursor: {
      label: "Cursor",
      note: "Settings → Models → Override OpenAI Base URL",
      code: `Base URL: ${baseUrl}
API Key:  $UNIFYMEM_API_KEY (any non-empty value on localhost)
Model:    coder`,
    },
    continue: {
      label: "Continue",
      note: "Add to ~/.continue/config.yaml",
      code: `models:
  - name: UnifyMem Coder
    provider: openai
    model: coder
    apiBase: ${baseUrl}
    apiKey: \${UNIFYMEM_API_KEY}
  - name: UnifyMem Embeddings
    provider: openai
    model: embed
    apiBase: ${baseUrl}
    roles: [embed]`,
    },
    openwebui: {
      label: "Open WebUI",
      note: "Admin → Connections → OpenAI API",
      code: `OPENAI_API_BASE_URL=${baseUrl}
OPENAI_API_KEY=$UNIFYMEM_API_KEY
# Recommended aliases: text-default, fast, coder, vision, stt, tts, image`,
    },
    python: {
      label: "Python",
      note: "Uses the official openai package (pip install openai)",
      code: `from openai import OpenAI

client = OpenAI(
    base_url="${baseUrl}",
    api_key="local",  # use your Bearer key for remote access
)

stream = client.chat.completions.create(
    model="text-default",
    messages=[{"role": "user", "content": "Explain unified memory in 2 sentences."}],
    stream=True,
)
for chunk in stream:
    print(chunk.choices[0].delta.content or "", end="")`,
    },
    curl: {
      label: "cURL",
      note: "Multimodal endpoints share the same base URL",
      code: `# Text (streaming)
curl -N ${baseUrl}/chat/completions \\
  -H "Content-Type: application/json" \\
  -d '{"model":"fast","stream":true,"messages":[{"role":"user","content":"Hi"}]}'

# Speech-to-Text (multipart)
curl ${baseUrl}/audio/transcriptions \\
  -F "model=stt" -F "file=@sample.wav"

# Image generation
curl ${baseUrl}/images/generations \\
  -H "Content-Type: application/json" \\
  -d '{"model":"image","prompt":"a minimalist ceramic elephant","size":"1024x1024"}'`,
    },
  };

  const current = snippets[active];

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(current.code);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch {
      // clipboard unavailable
    }
  };

  return (
    <Card padding="none" className="overflow-hidden">
      <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-2.5">
        <div>
          <h3 className="text-headline text-label">Client integration</h3>
          <p className="text-caption text-label-2">{current.note}</p>
        </div>
        <SegmentedControl<ClientId>
          size="sm"
          value={active}
          onChange={(v) => {
            setActive(v);
            setCopied(false);
          }}
          options={(Object.keys(snippets) as ClientId[]).map((id) => ({ value: id, label: snippets[id].label }))}
        />
      </div>
      <div className="relative border-t border-separator bg-surface-2">
        <Button
          size="sm"
          variant="secondary"
          className="absolute right-3 top-3"
          icon={copied ? <Check className="text-success" /> : <Copy />}
          onClick={() => void handleCopy()}
        >
          {copied ? "Copied" : "Copy"}
        </Button>
        <pre className="overflow-x-auto px-4 py-3 pr-24 font-mono text-callout leading-relaxed text-label">
          <code>{current.code}</code>
        </pre>
      </div>
    </Card>
  );
};
