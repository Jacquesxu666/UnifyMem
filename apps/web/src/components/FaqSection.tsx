import { useState } from "react";
import { ChevronDown } from "lucide-react";
import type { SiteContent } from "../content";

interface FaqSectionProps {
  content: SiteContent;
}

export function FaqSection({ content }: FaqSectionProps) {
  const [openIndex, setOpenIndex] = useState<number | null>(0);

  return (
    <section id="faq" className="mx-auto max-w-3xl px-4 py-20 sm:px-6 sm:py-24">
      <div className="text-center">
        <p className="text-[12px] font-semibold uppercase tracking-[0.08em] text-accent">
          {content.faq.eyebrow}
        </p>
        <h2 className="mt-3 text-[30px] font-semibold tracking-[-0.025em] text-label sm:text-[36px]">
          {content.faq.title}
        </h2>
      </div>

      <div className="mt-10 divide-y divide-separator overflow-hidden rounded-card bg-surface shadow-card">
        {content.faq.items.map((item, idx) => {
          const isOpen = openIndex === idx;
          return (
            <div key={item.q}>
              <button
                type="button"
                onClick={() => setOpenIndex(isOpen ? null : idx)}
                className="flex w-full items-center justify-between gap-4 px-6 py-4 text-left transition-colors hover:bg-surface-2/60"
                aria-expanded={isOpen}
              >
                <span className="text-[15px] font-medium text-label">{item.q}</span>
                <ChevronDown
                  className={`h-4 w-4 shrink-0 text-label-2 transition-transform duration-200 ${
                    isOpen ? "rotate-180" : ""
                  }`}
                />
              </button>
              {isOpen && (
                <div className="px-6 pb-5 pt-0.5 text-[14px] leading-relaxed text-label-2 animate-fade-in">
                  {item.a}
                </div>
              )}
            </div>
          );
        })}
      </div>
    </section>
  );
}
