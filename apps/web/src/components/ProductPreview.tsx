import { useState } from "react";
import { Check, Copy } from "lucide-react";
import type { PreviewTabId, QuickstartTabId, SiteContent } from "../content";
import type { ThemeMode } from "../siteConfig";

interface ProductPreviewProps {
  content: SiteContent;
  theme: ThemeMode;
}

export function ProductPreview({ content, theme }: ProductPreviewProps) {
  const [activeTab, setActiveTab] = useState<PreviewTabId>("overview");
  const [activeCodeTab, setActiveCodeTab] = useState<QuickstartTabId>("curl");
  const [copied, setCopied] = useState(false);

  const currentTab =
    content.preview.tabs.find((tab) => tab.id === activeTab) ?? content.preview.tabs[0];
  const currentCodeTab =
    content.preview.quickstartTabs.find((tab) => tab.id === activeCodeTab) ??
    content.preview.quickstartTabs[0];

  const imgSrc = theme === "dark" ? currentTab.darkSrc : currentTab.lightSrc;

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(currentCodeTab.code);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1800);
    } catch {
      // Ignore clipboard permission errors.
    }
  };

  return (
    <section id="preview" className="mx-auto max-w-6xl px-4 py-20 sm:px-6 sm:py-24">
      <div className="mx-auto max-w-2xl text-center">
        <p className="text-[12px] font-semibold uppercase tracking-[0.08em] text-accent">
          {content.preview.eyebrow}
        </p>
        <h2 className="mt-3 text-[30px] font-semibold tracking-[-0.025em] text-label sm:text-[40px] sm:leading-[1.12]">
          {content.preview.title}
        </h2>
        <p className="mt-4 text-[16px] leading-relaxed text-label-2">
          {content.preview.subtitle}
        </p>
      </div>

      {/* Segmented control */}
      <div className="mt-10 flex justify-center">
        <div
          className="inline-flex max-w-full flex-wrap justify-center gap-1 rounded-[12px] bg-fill p-1"
          role="tablist"
          aria-label="Product screenshots"
        >
          {content.preview.tabs.map((tab) => {
            const isActive = tab.id === activeTab;
            return (
              <button
                key={tab.id}
                type="button"
                role="tab"
                aria-selected={isActive}
                onClick={() => setActiveTab(tab.id)}
                className={`rounded-[9px] px-3.5 py-1.5 text-[13px] font-medium transition-all duration-150 ${
                  isActive
                    ? "bg-surface text-label shadow-control"
                    : "text-label-2 hover:text-label"
                }`}
              >
                {tab.label}
              </button>
            );
          })}
        </div>
      </div>

      {/* macOS Window Frame */}
      <div className="mt-8 overflow-hidden rounded-[18px] bg-surface shadow-window">
        <div className="flex h-9 items-center justify-between border-b border-separator bg-surface-2/80 px-4">
          <div className="flex items-center gap-1.5">
            <span className="h-2.5 w-2.5 rounded-full bg-[#FF5F57]" />
            <span className="h-2.5 w-2.5 rounded-full bg-[#FEBC2E]" />
            <span className="h-2.5 w-2.5 rounded-full bg-[#28C840]" />
          </div>
          <span className="text-[12px] font-medium text-label-2">
            UnifyMem — {currentTab.label}
          </span>
          <div className="w-10" />
        </div>
        <div className="bg-canvas">
          <img
            key={imgSrc}
            src={imgSrc}
            alt={`UnifyMem ${currentTab.label}: ${currentTab.caption}`}
            className="block w-full animate-fade-in object-cover"
          />
        </div>
      </div>

      {/* Caption & capability pills */}
      <div className="mx-auto mt-6 flex max-w-3xl flex-col items-center gap-3 text-center">
        <p className="text-[14px] leading-relaxed text-label-2">{currentTab.caption}</p>
        <div className="flex flex-wrap justify-center gap-2">
          {currentTab.pills.map((pill) => (
            <span
              key={pill}
              className="rounded-full bg-surface px-3 py-1 text-[12px] font-medium text-label-2 shadow-control"
            >
              {pill}
            </span>
          ))}
        </div>
      </div>

      {/* 60-second developer quickstart */}
      <div className="mx-auto mt-16 max-w-3xl overflow-hidden rounded-card bg-surface shadow-card">
        <div className="flex flex-col gap-4 border-b border-separator px-5 py-4 sm:flex-row sm:items-center sm:justify-between">
          <div>
            <h3 className="text-[16px] font-semibold tracking-tight text-label">
              {content.preview.quickstartTitle}
            </h3>
            <p className="mt-0.5 text-[13px] text-label-2">
              {content.preview.quickstartSubtitle}
            </p>
          </div>
          <div
            className="inline-flex self-start rounded-[10px] bg-fill p-0.5 sm:self-auto"
            role="tablist"
            aria-label="Quickstart language"
          >
            {content.preview.quickstartTabs.map((tab) => {
              const isActive = tab.id === activeCodeTab;
              return (
                <button
                  key={tab.id}
                  type="button"
                  role="tab"
                  aria-selected={isActive}
                  onClick={() => {
                    setActiveCodeTab(tab.id);
                    setCopied(false);
                  }}
                  className={`rounded-[8px] px-3 py-1 text-[12px] font-medium transition-all ${
                    isActive
                      ? "bg-surface text-label shadow-control"
                      : "text-label-2 hover:text-label"
                  }`}
                >
                  {tab.label}
                </button>
              );
            })}
          </div>
        </div>
        <div className="relative bg-[#161618] p-5 text-[#F5F5F7]">
          <button
            type="button"
            onClick={handleCopy}
            className="absolute right-3.5 top-3.5 inline-flex items-center gap-1.5 rounded-[8px] bg-white/10 px-2.5 py-1 text-[11px] font-medium text-white/90 transition-colors hover:bg-white/20"
            aria-label={content.hero.copy}
          >
            {copied ? (
              <>
                <Check className="h-3.5 w-3.5 text-[#30D158]" />
                {content.hero.copied}
              </>
            ) : (
              <>
                <Copy className="h-3.5 w-3.5" />
                {content.hero.copy}
              </>
            )}
          </button>
          <pre className="overflow-x-auto pr-20 font-mono text-[12.5px] leading-relaxed text-[#E5E5EA]">
            <code>{currentCodeTab.code}</code>
          </pre>
        </div>
      </div>
    </section>
  );
}
