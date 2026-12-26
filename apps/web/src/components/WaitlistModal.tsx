import { type FormEvent, useEffect, useState } from "react";
import { ArrowUpRight, Check, CheckCircle2, Copy, Mail, X } from "lucide-react";
import type { SiteContent } from "../content";
import { SITE_CONFIG, type Lang, type WaitlistPlan } from "../siteConfig";

interface WaitlistModalProps {
  open: boolean;
  plan: WaitlistPlan;
  lang: Lang;
  content: SiteContent;
  onClose: () => void;
}

const STORAGE_KEY = "unifymem-web-waitlist";

export function WaitlistModal({ open, plan, lang, content, onClose }: WaitlistModalProps) {
  const [email, setEmail] = useState("");
  const [hardware, setHardware] = useState(content.modal.hardwareOptions[0]);
  const [focus, setFocus] = useState(content.modal.focusOptions[0]);
  const [note, setNote] = useState("");
  const [error, setError] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const [submittedMode, setSubmittedMode] = useState<"endpoint" | "local" | null>(null);
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    setHardware(content.modal.hardwareOptions[0]);
    setFocus(content.modal.focusOptions[0]);
  }, [lang, content.modal.hardwareOptions, content.modal.focusOptions]);

  useEffect(() => {
    if (!open) return;
    setError("");
    setSubmittedMode(null);
    setCopied(false);

    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, onClose]);

  if (!open) return null;

  const isFounding = plan === "founding";
  const showDirectCheckout = isFounding && Boolean(SITE_CONFIG.foundingCheckoutUrl);

  const summaryText = [
    `UnifyMem ${isFounding ? "Founding Family" : "Studio / Team"} reservation`,
    `Email: ${email.trim()}`,
    `Hardware: ${hardware}`,
    `Top feature: ${focus}`,
    note.trim() ? `Note: ${note.trim()}` : null,
  ]
    .filter(Boolean)
    .join("\n");

  const handleSubmit = async (event: FormEvent) => {
    event.preventDefault();
    const trimmedEmail = email.trim();
    if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(trimmedEmail)) {
      setError(content.modal.emailError);
      return;
    }

    setError("");
    setSubmitting(true);

    const payload = {
      plan,
      email: trimmedEmail,
      hardware,
      focus,
      note: note.trim(),
      lang,
      timestamp: new Date().toISOString(),
    };

    try {
      if (SITE_CONFIG.waitlistEndpoint) {
        const res = await fetch(SITE_CONFIG.waitlistEndpoint, {
          method: "POST",
          headers: { "Content-Type": "application/json", Accept: "application/json" },
          body: JSON.stringify(payload),
        });
        if (!res.ok) {
          throw new Error(`HTTP ${res.status}`);
        }
        setSubmittedMode("endpoint");
      } else {
        try {
          const existing = JSON.parse(localStorage.getItem(STORAGE_KEY) || "[]");
          const next = Array.isArray(existing) ? [...existing, payload] : [payload];
          localStorage.setItem(STORAGE_KEY, JSON.stringify(next));
        } catch {
          // Ignore storage quota errors.
        }
        setSubmittedMode("local");
      }
    } catch {
      setError(content.modal.submitError);
    } finally {
      setSubmitting(false);
    }
  };

  const handleCopySummary = async () => {
    try {
      await navigator.clipboard.writeText(summaryText);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1800);
    } catch {
      // Ignore clipboard errors.
    }
  };

  const mailtoHref = SITE_CONFIG.contactEmail
    ? `mailto:${SITE_CONFIG.contactEmail}?subject=${encodeURIComponent(
        `UnifyMem ${isFounding ? "Founding Family" : "Team"} Reservation`
      )}&body=${encodeURIComponent(summaryText)}`
    : "";

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 p-4 backdrop-blur-sm animate-fade-in"
      role="dialog"
      aria-modal="true"
      aria-labelledby="waitlist-modal-title"
      onClick={onClose}
    >
      <div
        className="relative w-full max-w-md overflow-hidden rounded-[20px] bg-surface p-6 shadow-sheet animate-sheet-in sm:p-7"
        onClick={(e) => e.stopPropagation()}
      >
        <button
          type="button"
          onClick={onClose}
          className="absolute right-4 top-4 inline-flex h-8 w-8 items-center justify-center rounded-full text-label-2 transition-colors hover:bg-fill hover:text-label"
          aria-label="Close"
        >
          <X className="h-4 w-4" />
        </button>

        {submittedMode ? (
          <div className="py-2 text-center">
            <div className="mx-auto flex h-12 w-12 items-center justify-center rounded-full bg-success/15 text-success">
              <CheckCircle2 className="h-6 w-6" />
            </div>
            <h3
              id="waitlist-modal-title"
              className="mt-4 text-[20px] font-semibold tracking-tight text-label"
            >
              {content.modal.successTitle}
            </h3>
            <p className="mt-2 text-[13.5px] leading-relaxed text-label-2">
              {submittedMode === "endpoint"
                ? content.modal.successEndpoint
                : content.modal.successLocal}
            </p>

            {submittedMode === "local" && (
              <div className="mt-5 space-y-2.5">
                <a
                  href={SITE_CONFIG.discussionsUrl}
                  target="_blank"
                  rel="noreferrer"
                  className="inline-flex h-10 w-full items-center justify-center gap-1.5 rounded-control bg-accent text-[13.5px] font-semibold text-white shadow-control transition-opacity hover:opacity-90"
                >
                  {content.modal.openDiscussionsCta}
                  <ArrowUpRight className="h-4 w-4" />
                </a>
                {mailtoHref && (
                  <a
                    href={mailtoHref}
                    className="inline-flex h-10 w-full items-center justify-center gap-1.5 rounded-control bg-fill text-[13.5px] font-medium text-label transition-colors hover:bg-fill-2"
                  >
                    <Mail className="h-4 w-4" />
                    {content.modal.emailFallbackCta}
                  </a>
                )}
                <button
                  type="button"
                  onClick={handleCopySummary}
                  className="inline-flex h-10 w-full items-center justify-center gap-1.5 rounded-control bg-fill text-[13.5px] font-medium text-label transition-colors hover:bg-fill-2"
                >
                  {copied ? (
                    <>
                      <Check className="h-4 w-4 text-success" />
                      {content.modal.summaryCopied}
                    </>
                  ) : (
                    <>
                      <Copy className="h-4 w-4" />
                      {content.modal.copySummaryCta}
                    </>
                  )}
                </button>
              </div>
            )}

            <button
              type="button"
              onClick={onClose}
              className="mt-4 inline-flex h-9 w-full items-center justify-center rounded-control text-[13px] font-medium text-label-2 transition-colors hover:bg-fill hover:text-label"
            >
              {content.modal.doneCta}
            </button>
          </div>
        ) : (
          <>
            <h3
              id="waitlist-modal-title"
              className="pr-8 text-[20px] font-semibold tracking-tight text-label"
            >
              {isFounding ? content.modal.foundingTitle : content.modal.teamTitle}
            </h3>
            <p className="mt-1.5 text-[13.5px] leading-relaxed text-label-2">
              {isFounding ? content.modal.foundingSubtitle : content.modal.teamSubtitle}
            </p>

            {showDirectCheckout && (
              <div className="mt-5 rounded-[12px] bg-accent/10 p-4">
                <p className="text-[12.5px] text-label-2">{content.modal.checkoutBanner}</p>
                <a
                  href={SITE_CONFIG.foundingCheckoutUrl}
                  target="_blank"
                  rel="noreferrer"
                  className="mt-2.5 inline-flex h-10 w-full items-center justify-center gap-1.5 rounded-control bg-accent text-[13.5px] font-semibold text-white shadow-control transition-opacity hover:opacity-90"
                >
                  {content.modal.checkoutCta}
                  <ArrowUpRight className="h-4 w-4" />
                </a>
                <p className="mt-3 text-[12px] text-label-2">{content.modal.orJoinWaitlist}</p>
              </div>
            )}

            <form onSubmit={handleSubmit} className="mt-5 space-y-4">
              <div>
                <label
                  htmlFor="waitlist-email"
                  className="block text-[12px] font-medium text-label-2"
                >
                  {content.modal.emailLabel}
                </label>
                <input
                  id="waitlist-email"
                  type="email"
                  required
                  value={email}
                  onChange={(e) => {
                    setEmail(e.target.value);
                    if (error) setError("");
                  }}
                  placeholder={content.modal.emailPlaceholder}
                  className="mt-1.5 h-10 w-full rounded-control border border-separator-strong bg-surface-2 px-3 text-[13.5px] text-label placeholder:text-label-3 focus:border-accent focus:outline-none focus:ring-2 focus:ring-accent/20"
                />
              </div>

              <div>
                <label
                  htmlFor="waitlist-hardware"
                  className="block text-[12px] font-medium text-label-2"
                >
                  {content.modal.hardwareLabel}
                </label>
                <select
                  id="waitlist-hardware"
                  value={hardware}
                  onChange={(e) => setHardware(e.target.value)}
                  className="mt-1.5 h-10 w-full rounded-control border border-separator-strong bg-surface-2 px-3 text-[13.5px] text-label focus:border-accent focus:outline-none focus:ring-2 focus:ring-accent/20"
                >
                  {content.modal.hardwareOptions.map((option) => (
                    <option key={option} value={option}>
                      {option}
                    </option>
                  ))}
                </select>
              </div>

              <div>
                <label
                  htmlFor="waitlist-focus"
                  className="block text-[12px] font-medium text-label-2"
                >
                  {content.modal.focusLabel}
                </label>
                <select
                  id="waitlist-focus"
                  value={focus}
                  onChange={(e) => setFocus(e.target.value)}
                  className="mt-1.5 h-10 w-full rounded-control border border-separator-strong bg-surface-2 px-3 text-[13.5px] text-label focus:border-accent focus:outline-none focus:ring-2 focus:ring-accent/20"
                >
                  {content.modal.focusOptions.map((option) => (
                    <option key={option} value={option}>
                      {option}
                    </option>
                  ))}
                </select>
              </div>

              <div>
                <label
                  htmlFor="waitlist-note"
                  className="block text-[12px] font-medium text-label-2"
                >
                  {content.modal.noteLabel}
                </label>
                <textarea
                  id="waitlist-note"
                  rows={2}
                  value={note}
                  onChange={(e) => setNote(e.target.value)}
                  placeholder={content.modal.notePlaceholder}
                  className="mt-1.5 w-full resize-none rounded-control border border-separator-strong bg-surface-2 px-3 py-2 text-[13.5px] text-label placeholder:text-label-3 focus:border-accent focus:outline-none focus:ring-2 focus:ring-accent/20"
                />
              </div>

              {error && <p className="text-[12.5px] font-medium text-danger">{error}</p>}

              <button
                type="submit"
                disabled={submitting}
                className="inline-flex h-10 w-full items-center justify-center rounded-control bg-accent text-[13.5px] font-semibold text-white shadow-control transition-opacity hover:opacity-90 disabled:opacity-60"
              >
                {submitting
                  ? content.modal.submitting
                  : isFounding
                    ? content.modal.submitFounding
                    : content.modal.submitTeam}
              </button>

              <p className="text-center text-[11.5px] leading-relaxed text-label-2">
                {content.modal.refundNote}
              </p>
            </form>
          </>
        )}
      </div>
    </div>
  );
}
