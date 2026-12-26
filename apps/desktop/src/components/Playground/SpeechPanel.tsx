import React, { useRef, useState } from "react";
import { Mic, Square, Upload, Volume2, Loader2, AudioLines } from "lucide-react";
import { Button, Card, EmptyState, Select, StatusDot, TextArea, cn } from "../ui";

interface SpeechPanelProps {
  baseUrl: string;
  isPreviewMode: boolean;
  targetNode?: string;
}

export const SpeechPanel: React.FC<SpeechPanelProps> = ({
  baseUrl,
  isPreviewMode,
  targetNode,
}) => {
  // STT
  const [recording, setRecording] = useState(false);
  const [sttBusy, setSttBusy] = useState(false);
  const [transcript, setTranscript] = useState("");
  const mediaRecorderRef = useRef<MediaRecorder | null>(null);
  const chunksRef = useRef<Blob[]>([]);
  const fileRef = useRef<HTMLInputElement>(null);

  // TTS
  const [ttsText, setTtsText] = useState(
    "UnifyMem keeps your local models coordinated across unified memory."
  );
  const [voice, setVoice] = useState("alloy");
  const [ttsBusy, setTtsBusy] = useState(false);
  const [audioUrl, setAudioUrl] = useState<string | null>(null);
  const [ttsStatus, setTtsStatus] = useState<string | null>(null);

  const transcribeBlob = async (blob: Blob, filename: string) => {
    setSttBusy(true);
    try {
      if (isPreviewMode) {
        await new Promise((r) => window.setTimeout(r, 450));
        setTranscript(
          `[Preview Mode] Would upload "${filename}" (${Math.round(blob.size / 1024)} KB) to ${baseUrl}/v1/audio/transcriptions (model=stt).`
        );
        return;
      }

      const form = new FormData();
      form.append("model", "stt");
      form.append("file", blob, filename);

      const headers: Record<string, string> = {};
      if (targetNode) headers["X-UnifyMem-Node"] = targetNode;
      const resp = await fetch(`${baseUrl}/v1/audio/transcriptions`, {
        method: "POST",
        headers,
        body: form,
      });
      if (!resp.ok) {
        throw new Error(`HTTP ${resp.status}: ${await resp.text()}`);
      }
      const data = await resp.json();
      setTranscript(data.text ?? JSON.stringify(data));
    } catch (err) {
      setTranscript(`STT error: ${err instanceof Error ? err.message : String(err)}`);
    } finally {
      setSttBusy(false);
    }
  };

  const toggleRecording = async () => {
    if (recording) {
      mediaRecorderRef.current?.stop();
      setRecording(false);
      return;
    }
    try {
      const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
      const rec = new MediaRecorder(stream);
      chunksRef.current = [];
      rec.ondataavailable = (ev) => {
        if (ev.data.size > 0) chunksRef.current.push(ev.data);
      };
      rec.onstop = () => {
        stream.getTracks().forEach((t) => t.stop());
        const blob = new Blob(chunksRef.current, { type: "audio/webm" });
        void transcribeBlob(blob, "recording.webm");
      };
      mediaRecorderRef.current = rec;
      rec.start();
      setRecording(true);
    } catch (err) {
      setTranscript(
        `Microphone unavailable: ${err instanceof Error ? err.message : String(err)}`
      );
    }
  };

  const handleFileUpload = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (file) {
      void transcribeBlob(file, file.name);
    }
  };

  const handleSynthesize = async () => {
    if (!ttsText.trim()) return;
    setTtsBusy(true);
    setTtsStatus(null);
    try {
      if (isPreviewMode) {
        await new Promise((r) => window.setTimeout(r, 400));
        setTtsStatus(
          `[Preview Mode] Would POST to ${baseUrl}/v1/audio/speech (model=tts, voice=${voice}).`
        );
        return;
      }

      const headers: Record<string, string> = { "Content-Type": "application/json" };
      if (targetNode) headers["X-UnifyMem-Node"] = targetNode;
      const resp = await fetch(`${baseUrl}/v1/audio/speech`, {
        method: "POST",
        headers,
        body: JSON.stringify({
          model: "tts",
          voice,
          input: ttsText,
        }),
      });
      if (!resp.ok) {
        throw new Error(`HTTP ${resp.status}: ${await resp.text()}`);
      }
      const blob = await resp.blob();
      const url = URL.createObjectURL(blob);
      setAudioUrl(url);
      setTtsStatus(`Synthesized ${(blob.size / 1024).toFixed(1)} KB audio.`);
    } catch (err) {
      setTtsStatus(`TTS error: ${err instanceof Error ? err.message : String(err)}`);
    } finally {
      setTtsBusy(false);
    }
  };

  const isError = (t: string | null) => !!t && /error|unavailable/i.test(t);

  return (
    <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
      {/* Speech-to-Text */}
      <Card padding="md" className="flex flex-col gap-3">
        <div className="flex items-start justify-between gap-2">
          <div className="min-w-0">
            <h4 className="text-headline text-label">Speech-to-Text</h4>
            <p className="text-caption text-label-3">
              POST <code className="font-mono">/v1/audio/transcriptions</code>
            </p>
          </div>
          <div className="flex items-center gap-1.5">
            <input
              ref={fileRef}
              type="file"
              accept="audio/*"
              onChange={handleFileUpload}
              className="hidden"
            />
            <Button
              size="sm"
              icon={<Upload strokeWidth={1.5} />}
              onClick={() => fileRef.current?.click()}
              disabled={sttBusy || recording}
            >
              Upload
            </Button>
            <Button
              size="sm"
              variant={recording ? "destructive" : "primary"}
              icon={
                recording ? (
                  <Square className="fill-current" strokeWidth={1.5} />
                ) : (
                  <Mic strokeWidth={1.5} />
                )
              }
              onClick={() => void toggleRecording()}
              disabled={sttBusy}
            >
              {recording ? "Stop" : "Record"}
            </Button>
          </div>
        </div>

        <div
          className={cn(
            "min-h-[150px] rounded-control bg-surface-2 p-3 text-body dark:bg-surface-3/60",
            isError(transcript) ? "text-danger" : "text-label"
          )}
        >
          {recording ? (
            <span className="inline-flex items-center gap-2 text-label-2">
              <StatusDot tone="danger" pulse />
              Recording… press Stop to transcribe.
            </span>
          ) : sttBusy ? (
            <span className="inline-flex items-center gap-2 text-label-2">
              <Loader2 className="h-3.5 w-3.5 animate-spin" strokeWidth={1.5} />
              Transcribing audio…
            </span>
          ) : transcript ? (
            <span className="whitespace-pre-wrap">{transcript}</span>
          ) : (
            <EmptyState
              className="py-6"
              icon={<AudioLines />}
              title="No transcript yet"
              description="Record from the microphone or upload a WAV/MP3/M4A file — audio is sent to the gateway's stt route."
            />
          )}
        </div>
      </Card>

      {/* Text-to-Speech */}
      <Card padding="md" className="flex flex-col gap-3">
        <div className="flex items-start justify-between gap-2">
          <div className="min-w-0">
            <h4 className="text-headline text-label">Text-to-Speech</h4>
            <p className="text-caption text-label-3">
              POST <code className="font-mono">/v1/audio/speech</code>
            </p>
          </div>
          <Select size="sm" value={voice} onChange={(e) => setVoice(e.target.value)} aria-label="Voice">
            <option value="alloy">alloy</option>
            <option value="nova">nova</option>
            <option value="echo">echo</option>
            <option value="shimmer">shimmer</option>
          </Select>
        </div>

        <TextArea
          value={ttsText}
          onChange={(e) => setTtsText(e.target.value)}
          rows={5}
          placeholder="Text to synthesize…"
          aria-label="Text to synthesize"
          className="resize-none"
        />

        <div className="flex flex-wrap items-center justify-between gap-2">
          <Button
            variant="primary"
            loading={ttsBusy}
            disabled={!ttsText.trim()}
            icon={<Volume2 strokeWidth={1.5} />}
            onClick={() => void handleSynthesize()}
          >
            Synthesize
          </Button>
          {ttsStatus && (
            <span className={cn("text-callout", isError(ttsStatus) ? "text-danger" : "text-label-2")}>
              {ttsStatus}
            </span>
          )}
        </div>

        {audioUrl && <audio controls src={audioUrl} className="w-full" />}
      </Card>
    </div>
  );
};
