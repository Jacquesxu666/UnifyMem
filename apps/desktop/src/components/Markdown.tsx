import React from "react";
import { Check } from "lucide-react";
import { cn } from "./ui";

/**
 * Tiny dependency-free Markdown renderer for memory briefs/digests/answers.
 * Supports: #–#### headings, bullet (-, *, +) and numbered lists, - [ ] / - [x] checkboxes,
 * **bold**, *italic*, `code`, paragraphs and horizontal rules. No raw HTML.
 */
export const Markdown: React.FC<{ source: string; className?: string; compact?: boolean }> = ({
  source,
  className,
  compact,
}) => {
  const blocks = parseBlocks(source ?? "");
  return (
    <div className={cn("flex flex-col text-body text-label", compact ? "gap-1.5" : "gap-2.5", className)}>
      {blocks.map((b, i) => renderBlock(b, i))}
    </div>
  );
};

type Block =
  | { kind: "heading"; level: number; text: string }
  | { kind: "para"; text: string }
  | { kind: "hr" }
  | { kind: "list"; ordered: boolean; items: { text: string; task?: boolean; done?: boolean }[] };

function parseBlocks(src: string): Block[] {
  const lines = src.replace(/\r\n?/g, "\n").split("\n");
  const blocks: Block[] = [];
  let para: string[] = [];
  let list: Extract<Block, { kind: "list" }> | null = null;

  const flushPara = () => {
    if (para.length) blocks.push({ kind: "para", text: para.join(" ") });
    para = [];
  };
  const flushList = () => {
    if (list) blocks.push(list);
    list = null;
  };

  for (const raw of lines) {
    const line = raw.trimEnd();
    const trimmed = line.trim();
    if (!trimmed) {
      flushPara();
      flushList();
      continue;
    }
    const h = /^(#{1,6})\s+(.*)$/.exec(trimmed);
    if (h) {
      flushPara();
      flushList();
      blocks.push({ kind: "heading", level: h[1].length, text: h[2] });
      continue;
    }
    if (/^(-{3,}|\*{3,}|_{3,})$/.test(trimmed)) {
      flushPara();
      flushList();
      blocks.push({ kind: "hr" });
      continue;
    }
    const ul = /^[-*+]\s+(.*)$/.exec(trimmed);
    const ol = /^\d+[.)]\s+(.*)$/.exec(trimmed);
    if (ul || ol) {
      flushPara();
      const ordered = !!ol;
      if (!list || list.ordered !== ordered) {
        flushList();
        list = { kind: "list", ordered, items: [] };
      }
      let text = (ul ?? ol)![1];
      const task = /^\[( |x|X)\]\s+(.*)$/.exec(text);
      if (task) {
        text = task[2];
        list.items.push({ text, task: true, done: task[1].toLowerCase() === "x" });
      } else {
        list.items.push({ text });
      }
      continue;
    }
    if (list && /^\s{2,}/.test(raw) && list.items.length) {
      list.items[list.items.length - 1].text += " " + trimmed;
      continue;
    }
    flushList();
    para.push(trimmed);
  }
  flushPara();
  flushList();
  return blocks;
}

function renderBlock(b: Block, key: number): React.ReactNode {
  switch (b.kind) {
    case "heading":
      if (b.level <= 1) return <h3 key={key} className="text-title3 text-label">{inline(b.text)}</h3>;
      if (b.level === 2) return <h4 key={key} className="mt-1 text-headline text-label">{inline(b.text)}</h4>;
      return <h5 key={key} className="mt-0.5 text-callout font-semibold text-label-2">{inline(b.text)}</h5>;
    case "hr":
      return <hr key={key} className="border-0 border-t border-separator" />;
    case "para":
      return <p key={key} className="text-body text-label">{inline(b.text)}</p>;
    case "list": {
      const Tag = b.ordered ? "ol" : "ul";
      return (
        <Tag key={key} className="flex flex-col gap-1">
          {b.items.map((it, i) => (
            <li key={i} className="flex items-start gap-2 text-body">
              {it.task ? (
                <span
                  className={cn(
                    "mt-[2px] flex h-3.5 w-3.5 shrink-0 items-center justify-center rounded-full",
                    it.done ? "bg-success text-white" : "shadow-[inset_0_0_0_1.5px_rgb(var(--c-label-3))]"
                  )}
                >
                  {it.done && <Check className="h-2.5 w-2.5 stroke-[3]" />}
                </span>
              ) : b.ordered ? (
                <span className="w-4 shrink-0 text-right tabular-nums text-label-2">{i + 1}.</span>
              ) : (
                <span className="mt-[7px] h-1 w-1 shrink-0 rounded-full bg-label-2" />
              )}
              <span className={cn("min-w-0", it.done ? "text-label-2 line-through" : "text-label")}>
                {inline(it.text)}
              </span>
            </li>
          ))}
        </Tag>
      );
    }
  }
}

/** Inline: `code`, **bold**, *italic* / _italic_. */
function inline(text: string): React.ReactNode[] {
  const out: React.ReactNode[] = [];
  const re = /(`[^`]+`|\*\*[^*]+\*\*|__[^_]+__|\*[^*\s][^*]*\*|_[^_\s][^_]*_)/g;
  let last = 0;
  let m: RegExpExecArray | null;
  let k = 0;
  while ((m = re.exec(text))) {
    if (m.index > last) out.push(text.slice(last, m.index));
    const tok = m[0];
    if (tok.startsWith("`")) {
      out.push(
        <code key={k++} className="rounded-[4px] bg-fill px-1 py-px font-mono text-[0.92em] text-label">
          {tok.slice(1, -1)}
        </code>
      );
    } else if (tok.startsWith("**") || tok.startsWith("__")) {
      out.push(
        <strong key={k++} className="font-semibold">
          {tok.slice(2, -2)}
        </strong>
      );
    } else {
      out.push(<em key={k++}>{tok.slice(1, -1)}</em>);
    }
    last = m.index + tok.length;
  }
  if (last < text.length) out.push(text.slice(last));
  return out;
}
