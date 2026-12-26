import { useEffect, useState } from "react";
import {
  ArrowRight,
  Brain,
  Check,
  Code2,
  Copy,
  Cpu,
  Download,
  EyeOff,
  Home,
  Laptop,
  Lock,
  ShieldCheck,
  Terminal,
} from "lucide-react";
import { CONTENT } from "./content";
import {
  SITE_CONFIG,
  type Currency,
  type Lang,
  type ThemeMode,
  type WaitlistPlan,
} from "./siteConfig";
import { Navbar } from "./components/Navbar";
import { ProductPreview } from "./components/ProductPreview";
import { PricingSection } from "./components/PricingSection";
import { FaqSection } from "./components/FaqSection";
import { WaitlistModal } from "./components/WaitlistModal";

const LANG_KEY = "unifymem-web-lang";
const THEME_KEY = "unifymem-web-theme";

function detectInitialLang(): Lang {
  try {
    const params = new URLSearchParams(window.location.search);
    const paramLang = params.get("lang");
    if (paramLang === "zh" || paramLang === "en") return paramLang;
    const saved = localStorage.getItem(LANG_KEY);
    if (saved === "zh" || saved === "en") return saved;
  } catch {
    // Ignore storage errors.
  }
  return navigator.language.toLowerCase().startsWith("zh") ? "zh" : "en";
}

function detectInitialTheme(): ThemeMode {
  return document.documentElement.classList.contains("dark") ? "dark" : "light";
}

const FEATURE_ICONS = {
  compute: Cpu,
  memory: Brain,
  family: Home,
} as const;

const PRIVACY_ICONS = {
  local: Laptop,
  redact: ShieldCheck,
  telemetry: EyeOff,
  opensource: Code2,
} as const;

export default function App() {
  const [lang, setLang] = useState<Lang>(detectInitialLang);
  const [currency, setCurrency] = useState<Currency>(() =>
    detectInitialLang() === "zh" ? "CNY" : "USD"
  );
  const [theme, setTheme] = useState<ThemeMode>(detectInitialTheme);
  const [modalOpen, setModalOpen] = useState(false);
  const [modalPlan, setModalPlan] = useState<WaitlistPlan>("founding");
  const [copiedCmd, setCopiedCmd] = useState(false);

  const content = CONTENT[lang];

  useEffect(() => {
    document.documentElement.lang = lang === "zh" ? "zh-CN" : "en";
    document.title =
      lang === "zh"
        ? "UnifyMem — 运行在家里那台 Mac 上的私有 AI 大脑"
        : "UnifyMem — The Private AI Brain for Your Home";
    try {
      localStorage.setItem(LANG_KEY, lang);
    } catch {
      // Ignore storage errors.
    }
  }, [lang]);

  useEffect(() => {
    if (theme === "dark") {
      document.documentElement.classList.add("dark");
    } else {
      document.documentElement.classList.remove("dark");
    }
    try {
      localStorage.setItem(THEME_KEY, theme);
    } catch {
      // Ignore storage errors.
    }
  }, [theme]);

  const handleToggleLang = () => {
    const next: Lang = lang === "en" ? "zh" : "en";
    setLang(next);
    setCurrency(next === "zh" ? "CNY" : "USD");
  };

  const handleToggleTheme = () => {
    setTheme((prev) => (prev === "dark" ? "light" : "dark"));
  };

  const handleOpenWaitlist = (plan: WaitlistPlan) => {
    setModalPlan(plan);
    setModalOpen(true);
  };

  const handleCopyGatekeeper = async () => {
    try {
      await navigator.clipboard.writeText(content.hero.gatekeeperCmd);
      setCopiedCmd(true);
      window.setTimeout(() => setCopiedCmd(false), 1800);
    } catch {
      // Ignore clipboard errors.
    }
  };

  const heroImageSrc =
    theme === "dark" ? "/screenshots/overview-dark.png" : "/screenshots/overview-light.png";

  return (
    <div id="top" className="min-h-screen bg-canvas text-label">
      <Navbar
        content={content}
        lang={lang}
        onToggleLang={handleToggleLang}
        theme={theme}
        onToggleTheme={handleToggleTheme}
      />

      <main>
        {/* 1. Hero */}
        <section className="mx-auto max-w-6xl px-4 pb-16 pt-16 sm:px-6 sm:pb-24 sm:pt-24">
          <div className="mx-auto max-w-3xl text-center">
            <a
              href={SITE_CONFIG.releasesUrl}
              target="_blank"
              rel="noreferrer"
              className="inline-flex items-center gap-2 rounded-full bg-surface px-3.5 py-1 text-[12px] font-medium text-label-2 shadow-control transition-colors hover:text-label"
            >
              <span className="h-1.5 w-1.5 rounded-full bg-success" />
              {content.hero.badge}
            </a>

            <h1 className="mt-6 text-[38px] font-semibold leading-[1.08] tracking-[-0.03em] text-label sm:text-[56px]">
              {content.hero.title}
            </h1>

            <p className="mx-auto mt-5 max-w-2xl text-[17px] leading-[1.55] text-label-2 sm:text-[19px]">
              {content.hero.subtitle}
            </p>

            <div className="mt-8 flex flex-col items-center justify-center gap-3 sm:flex-row">
              <a
                href={SITE_CONFIG.dmgUrl}
                className="inline-flex h-12 w-full items-center justify-center gap-2 rounded-[12px] bg-accent px-6 text-[15px] font-semibold text-white shadow-control transition-opacity hover:opacity-90 sm:w-auto"
              >
                <Download className="h-4 w-4" />
                {content.hero.primaryCta}
              </a>
              <button
                type="button"
                onClick={() => handleOpenWaitlist("founding")}
                className="inline-flex h-12 w-full items-center justify-center gap-2 rounded-[12px] bg-surface px-6 text-[15px] font-semibold text-label shadow-control transition-colors hover:bg-surface-2 sm:w-auto"
              >
                {content.hero.secondaryCta}
                <ArrowRight className="h-4 w-4 text-label-2" />
              </button>
            </div>

            <p className="mt-4 text-[12.5px] text-label-2">{content.hero.requirements}</p>

            {/* Gatekeeper one-liner helper */}
            <div className="mx-auto mt-6 inline-flex max-w-full flex-col items-center gap-2 rounded-[12px] bg-surface px-4 py-3 text-left shadow-card sm:flex-row sm:gap-3">
              <div className="flex items-center gap-2 text-[11.5px] text-label-2">
                <Terminal className="h-3.5 w-3.5 shrink-0" />
                <span>{content.hero.gatekeeperNote}</span>
              </div>
              <div className="flex max-w-full items-center gap-2">
                <code className="truncate rounded-[6px] bg-surface-2 px-2 py-1 font-mono text-[11px] text-label">
                  {content.hero.gatekeeperCmd}
                </code>
                <button
                  type="button"
                  onClick={handleCopyGatekeeper}
                  className="inline-flex shrink-0 items-center gap-1 rounded-[6px] bg-fill px-2 py-1 text-[11px] font-medium text-label transition-colors hover:bg-fill-2"
                  aria-label={content.hero.copy}
                >
                  {copiedCmd ? (
                    <Check className="h-3 w-3 text-success" />
                  ) : (
                    <Copy className="h-3 w-3" />
                  )}
                  <span className="hidden sm:inline">
                    {copiedCmd ? content.hero.copied : content.hero.copy}
                  </span>
                </button>
              </div>
            </div>
          </div>

          {/* Hero App Window */}
          <div className="mt-14 overflow-hidden rounded-[20px] bg-surface shadow-window sm:mt-16">
            <div className="flex h-9 items-center justify-between border-b border-separator bg-surface-2/80 px-4">
              <div className="flex items-center gap-1.5">
                <span className="h-2.5 w-2.5 rounded-full bg-[#FF5F57]" />
                <span className="h-2.5 w-2.5 rounded-full bg-[#FEBC2E]" />
                <span className="h-2.5 w-2.5 rounded-full bg-[#28C840]" />
              </div>
              <span className="text-[12px] font-medium text-label-2">UnifyMem</span>
              <div className="w-10" />
            </div>
            <img
              src={heroImageSrc}
              alt="UnifyMem macOS app overview showing unified memory, cluster nodes, active models and daily brief"
              className="block w-full"
            />
          </div>
        </section>

        {/* 2. Value Props + Comparison Table */}
        <section id="features" className="mx-auto max-w-6xl px-4 py-20 sm:px-6 sm:py-24">
          <div className="mx-auto max-w-2xl text-center">
            <p className="text-[12px] font-semibold uppercase tracking-[0.08em] text-accent">
              {content.features.eyebrow}
            </p>
            <h2 className="mt-3 text-[30px] font-semibold tracking-[-0.025em] text-label sm:text-[40px] sm:leading-[1.12]">
              {content.features.title}
            </h2>
            <p className="mt-4 text-[16px] leading-relaxed text-label-2">
              {content.features.subtitle}
            </p>
          </div>

          <div className="mt-12 grid gap-6 md:grid-cols-3">
            {content.features.cards.map((card) => {
              const Icon = FEATURE_ICONS[card.id];
              return (
                <article
                  key={card.id}
                  className="rounded-card bg-surface p-7 shadow-card transition-shadow hover:shadow-popover"
                >
                  <div className="inline-flex h-10 w-10 items-center justify-center rounded-[12px] bg-accent/10 text-accent">
                    <Icon className="h-5 w-5" />
                  </div>
                  <p className="mt-5 text-[11.5px] font-semibold uppercase tracking-[0.06em] text-label-2">
                    {card.eyebrow}
                  </p>
                  <h3 className="mt-1.5 text-[19px] font-semibold tracking-tight text-label">
                    {card.title}
                  </h3>
                  <p className="mt-2.5 text-[14px] leading-relaxed text-label-2">
                    {card.description}
                  </p>
                </article>
              );
            })}
          </div>

          {/* Comparison table */}
          <div className="mt-16 overflow-hidden rounded-card bg-surface shadow-card">
            <div className="border-b border-separator px-6 py-4">
              <h3 className="text-[16px] font-semibold tracking-tight text-label">
                {content.features.comparisonTitle}
              </h3>
            </div>
            <div className="overflow-x-auto">
              <table className="w-full min-w-[640px] text-left text-[13.5px]">
                <thead>
                  <tr className="border-b border-separator bg-surface-2/60">
                    {content.features.comparisonHeaders.map((header, idx) => (
                      <th
                        key={header}
                        className={`px-6 py-3 text-[12px] font-semibold uppercase tracking-[0.04em] ${
                          idx === 1 ? "text-accent" : "text-label-2"
                        }`}
                      >
                        {header}
                      </th>
                    ))}
                  </tr>
                </thead>
                <tbody className="divide-y divide-separator">
                  {content.features.comparisonRows.map(([cap, unify, standalone, cloud]) => (
                    <tr key={cap}>
                      <td className="px-6 py-3.5 font-medium text-label">{cap}</td>
                      <td className="px-6 py-3.5 font-semibold text-accent">{unify}</td>
                      <td className="px-6 py-3.5 text-label-2">{standalone}</td>
                      <td className="px-6 py-3.5 text-label-2">{cloud}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </div>
        </section>

        {/* 3. Interactive Product Preview + Quickstart */}
        <ProductPreview content={content} theme={theme} />

        {/* 4. Privacy Promise */}
        <section id="privacy" className="mx-auto max-w-6xl px-4 py-20 sm:px-6 sm:py-24">
          <div className="rounded-[24px] bg-surface p-8 shadow-card sm:p-12">
            <div className="mx-auto max-w-2xl text-center">
              <div className="mx-auto inline-flex h-11 w-11 items-center justify-center rounded-full bg-success/15 text-success">
                <Lock className="h-5 w-5" />
              </div>
              <p className="mt-4 text-[12px] font-semibold uppercase tracking-[0.08em] text-accent">
                {content.privacy.eyebrow}
              </p>
              <h2 className="mt-2.5 text-[28px] font-semibold tracking-[-0.025em] text-label sm:text-[38px]">
                {content.privacy.title}
              </h2>
              <p className="mt-3.5 text-[15.5px] leading-relaxed text-label-2">
                {content.privacy.subtitle}
              </p>
            </div>

            <div className="mt-12 grid gap-6 sm:grid-cols-2">
              {content.privacy.items.map((item) => {
                const Icon = PRIVACY_ICONS[item.id];
                return (
                  <div
                    key={item.id}
                    className="flex gap-4 rounded-[14px] bg-surface-2/80 p-5"
                  >
                    <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-[10px] bg-surface text-label shadow-control">
                      <Icon className="h-4 w-4" />
                    </div>
                    <div>
                      <h3 className="text-[15px] font-semibold text-label">{item.title}</h3>
                      <p className="mt-1.5 text-[13.5px] leading-relaxed text-label-2">
                        {item.description}
                      </p>
                    </div>
                  </div>
                );
              })}
            </div>

            <div className="mt-8 text-center">
              <a
                href={SITE_CONFIG.privacyUrl}
                target="_blank"
                rel="noreferrer"
                className="inline-flex items-center gap-1.5 text-[13.5px] font-medium text-accent transition-opacity hover:opacity-80"
              >
                {content.privacy.linkLabel}
                <ArrowRight className="h-3.5 w-3.5" />
              </a>
            </div>
          </div>
        </section>

        {/* 5. Open-Core Pricing & Founding Pre-Sale */}
        <PricingSection
          content={content}
          currency={currency}
          onCurrencyChange={setCurrency}
          onOpenWaitlist={handleOpenWaitlist}
        />

        {/* 6. FAQ */}
        <FaqSection content={content} />
      </main>

      {/* 7. Footer */}
      <footer className="border-t border-separator bg-surface/60">
        <div className="mx-auto flex max-w-6xl flex-col gap-6 px-4 py-10 sm:flex-row sm:items-center sm:justify-between sm:px-6">
          <div className="flex items-center gap-3">
            <img
              src="/icon.png"
              alt="UnifyMem"
              className="h-8 w-8 rounded-[8px] shadow-control"
            />
            <div>
              <p className="text-[14px] font-semibold text-label">UnifyMem</p>
              <p className="text-[12px] text-label-2">{content.footer.tagline}</p>
            </div>
          </div>

          <div className="flex flex-wrap gap-x-5 gap-y-2 text-[13px] font-medium text-label-2">
            <a href={SITE_CONFIG.githubUrl} target="_blank" rel="noreferrer" className="hover:text-label">
              {content.footer.links.github}
            </a>
            <a href={SITE_CONFIG.discussionsUrl} target="_blank" rel="noreferrer" className="hover:text-label">
              {content.footer.links.discussions}
            </a>
            <a href={SITE_CONFIG.docsUrl} target="_blank" rel="noreferrer" className="hover:text-label">
              {content.footer.links.docs}
            </a>
            <a href={SITE_CONFIG.privacyUrl} target="_blank" rel="noreferrer" className="hover:text-label">
              {content.footer.links.privacy}
            </a>
            <a href={SITE_CONFIG.roadmapUrl} target="_blank" rel="noreferrer" className="hover:text-label">
              {content.footer.links.roadmap}
            </a>
            <a href={SITE_CONFIG.changelogUrl} target="_blank" rel="noreferrer" className="hover:text-label">
              {content.footer.links.changelog}
            </a>
          </div>
        </div>
        <div className="border-t border-separator">
          <div className="mx-auto max-w-6xl px-4 py-4 text-center text-[12px] text-label-3 sm:px-6 sm:text-left">
            {content.footer.license}
          </div>
        </div>
      </footer>

      <WaitlistModal
        open={modalOpen}
        plan={modalPlan}
        lang={lang}
        content={content}
        onClose={() => setModalOpen(false)}
      />
    </div>
  );
}
