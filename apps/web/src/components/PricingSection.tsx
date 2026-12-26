import { useState } from "react";
import { Check, ChevronDown, Download, ShieldCheck } from "lucide-react";
import type { SiteContent } from "../content";
import { SITE_CONFIG, type Currency, type WaitlistPlan } from "../siteConfig";

interface PricingSectionProps {
  content: SiteContent;
  currency: Currency;
  onCurrencyChange: (currency: Currency) => void;
  onOpenWaitlist: (plan: WaitlistPlan) => void;
}

export function PricingSection({
  content,
  currency,
  onCurrencyChange,
  onOpenWaitlist,
}: PricingSectionProps) {
  const [showMatrix, setShowMatrix] = useState(false);
  const { community, founding, team } = content.pricing.tiers;

  return (
    <section id="pricing" className="mx-auto max-w-6xl px-4 py-20 sm:px-6 sm:py-24">
      <div className="mx-auto max-w-2xl text-center">
        <p className="text-[12px] font-semibold uppercase tracking-[0.08em] text-accent">
          {content.pricing.eyebrow}
        </p>
        <h2 className="mt-3 text-[30px] font-semibold tracking-[-0.025em] text-label sm:text-[40px] sm:leading-[1.12]">
          {content.pricing.title}
        </h2>
        <p className="mt-4 text-[16px] leading-relaxed text-label-2">
          {content.pricing.subtitle}
        </p>

        {/* Currency switcher */}
        <div className="mt-7 inline-flex rounded-[10px] bg-fill p-0.5" role="group" aria-label="Currency">
          {(["USD", "CNY"] as Currency[]).map((code) => (
            <button
              key={code}
              type="button"
              onClick={() => onCurrencyChange(code)}
              className={`rounded-[8px] px-3.5 py-1 text-[12px] font-semibold transition-all ${
                currency === code
                  ? "bg-surface text-label shadow-control"
                  : "text-label-2 hover:text-label"
              }`}
            >
              {code === "USD" ? "USD ($)" : "CNY (¥)"}
            </button>
          ))}
        </div>
      </div>

      {/* Pricing cards */}
      <div className="mt-12 grid gap-6 lg:grid-cols-3 lg:items-stretch">
        {/* Community */}
        <div className="flex flex-col rounded-card bg-surface p-7 shadow-card">
          <div>
            <h3 className="text-[18px] font-semibold tracking-tight text-label">
              {community.name}
            </h3>
            <p className="mt-1.5 min-h-[40px] text-[13.5px] leading-relaxed text-label-2">
              {community.tagline}
            </p>
          </div>
          <div className="mt-6 flex items-baseline gap-2">
            <span className="text-[40px] font-semibold tracking-[-0.03em] text-label">
              {community.price[currency]}
            </span>
          </div>
          <p className="mt-1 text-[12.5px] text-label-2">{community.period}</p>

          <a
            href={SITE_CONFIG.dmgUrl}
            className="mt-6 inline-flex h-10 w-full items-center justify-center gap-2 rounded-control bg-fill text-[13.5px] font-semibold text-label transition-colors hover:bg-fill-2"
          >
            <Download className="h-4 w-4" />
            {community.cta}
          </a>

          <ul className="mt-7 flex-1 space-y-3 border-t border-separator pt-6 text-[13px] text-label-2">
            {community.features.map((feat) => (
              <li key={feat} className="flex items-start gap-2.5">
                <Check className="mt-0.5 h-4 w-4 shrink-0 text-success" />
                <span>{feat}</span>
              </li>
            ))}
          </ul>
        </div>

        {/* Founding Family — highlighted */}
        <div className="relative flex flex-col rounded-card bg-surface p-7 shadow-popover ring-2 ring-accent">
          <span className="absolute -top-3 left-6 rounded-full bg-accent px-3 py-0.5 text-[11px] font-semibold text-white shadow-control">
            {founding.badge}
          </span>
          <div>
            <h3 className="text-[18px] font-semibold tracking-tight text-label">
              {founding.name}
            </h3>
            <p className="mt-1.5 min-h-[40px] text-[13.5px] leading-relaxed text-label-2">
              {founding.tagline}
            </p>
          </div>
          <div className="mt-6 flex items-baseline gap-2.5">
            <span className="text-[40px] font-semibold tracking-[-0.03em] text-label">
              {founding.price[currency]}
            </span>
            <span className="text-[15px] text-label-3 line-through">
              {founding.originalPrice[currency]}
            </span>
          </div>
          <p className="mt-1 text-[12.5px] font-medium text-accent">{founding.period}</p>

          <button
            type="button"
            onClick={() => onOpenWaitlist("founding")}
            className="mt-6 inline-flex h-10 w-full items-center justify-center rounded-control bg-accent text-[13.5px] font-semibold text-white shadow-control transition-opacity hover:opacity-90"
          >
            {founding.cta}
          </button>
          <p className="mt-2 text-center text-[11.5px] text-label-2">{founding.scarcity}</p>

          <ul className="mt-5 flex-1 space-y-3 border-t border-separator pt-6 text-[13px] text-label">
            {founding.features.map((feat) => (
              <li key={feat} className="flex items-start gap-2.5">
                <Check className="mt-0.5 h-4 w-4 shrink-0 text-accent" />
                <span>{feat}</span>
              </li>
            ))}
          </ul>
        </div>

        {/* Studio / Team */}
        <div className="flex flex-col rounded-card bg-surface p-7 shadow-card">
          <div>
            <h3 className="text-[18px] font-semibold tracking-tight text-label">
              {team.name}
            </h3>
            <p className="mt-1.5 min-h-[40px] text-[13.5px] leading-relaxed text-label-2">
              {team.tagline}
            </p>
          </div>
          <div className="mt-6 flex items-baseline gap-2">
            <span className="text-[40px] font-semibold tracking-[-0.03em] text-label">
              {team.price[currency]}
            </span>
          </div>
          <p className="mt-1 text-[12.5px] text-label-2">{team.period}</p>

          <button
            type="button"
            onClick={() => onOpenWaitlist("team")}
            className="mt-6 inline-flex h-10 w-full items-center justify-center rounded-control bg-label text-[13.5px] font-semibold text-canvas transition-opacity hover:opacity-90"
          >
            {team.cta}
          </button>

          <ul className="mt-7 flex-1 space-y-3 border-t border-separator pt-6 text-[13px] text-label-2">
            {team.features.map((feat) => (
              <li key={feat} className="flex items-start gap-2.5">
                <Check className="mt-0.5 h-4 w-4 shrink-0 text-success" />
                <span>{feat}</span>
              </li>
            ))}
          </ul>
        </div>
      </div>

      {/* Guarantee pill */}
      <div className="mt-8 flex justify-center">
        <div className="inline-flex items-center gap-2 rounded-full bg-surface px-4 py-2 text-[12.5px] font-medium text-label-2 shadow-control">
          <ShieldCheck className="h-4 w-4 shrink-0 text-success" />
          <span>{content.pricing.guaranteeBadge}</span>
        </div>
      </div>

      {/* Collapsible Open-Core feature matrix */}
      <div className="mt-10 text-center">
        <button
          type="button"
          onClick={() => setShowMatrix((prev) => !prev)}
          className="inline-flex items-center gap-1.5 rounded-control px-4 py-2 text-[13px] font-medium text-accent transition-colors hover:bg-accent/10"
          aria-expanded={showMatrix}
        >
          {showMatrix ? content.pricing.compareToggleHide : content.pricing.compareToggleShow}
          <ChevronDown
            className={`h-4 w-4 transition-transform duration-200 ${showMatrix ? "rotate-180" : ""}`}
          />
        </button>
      </div>

      {showMatrix && (
        <div className="mt-6 overflow-x-auto rounded-card bg-surface shadow-card animate-fade-in">
          <table className="w-full min-w-[640px] text-left text-[13px]">
            <thead>
              <tr className="border-b border-separator bg-surface-2/70">
                {content.pricing.matrixHeaders.map((header, idx) => (
                  <th
                    key={header}
                    className={`px-5 py-3.5 text-[12px] font-semibold uppercase tracking-[0.04em] ${
                      idx === 2 ? "text-accent" : "text-label-2"
                    }`}
                  >
                    {header}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody className="divide-y divide-separator">
              {content.pricing.matrixRows.map((row) => (
                <tr key={row.category}>
                  <td className="px-5 py-3.5 font-medium text-label">{row.category}</td>
                  <td className="px-5 py-3.5 text-label-2">{row.community}</td>
                  <td className="px-5 py-3.5 font-medium text-label">{row.family}</td>
                  <td className="px-5 py-3.5 text-label-2">{row.team}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </section>
  );
}
