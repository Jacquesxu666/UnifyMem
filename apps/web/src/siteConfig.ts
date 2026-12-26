export const SITE_CONFIG = {
  version: "v0.6.0",
  githubUrl: "https://github.com/Jacquesxu666/UnifyMem",
  releasesUrl: "https://github.com/Jacquesxu666/UnifyMem/releases",
  dmgUrl:
    "https://github.com/Jacquesxu666/UnifyMem/releases/download/v0.6.0/UnifyMem_0.6.0_aarch64.dmg",
  discussionsUrl: "https://github.com/Jacquesxu666/UnifyMem/discussions",
  roadmapUrl: "https://github.com/Jacquesxu666/UnifyMem/blob/main/docs/ROADMAP.md",
  privacyUrl: "https://github.com/Jacquesxu666/UnifyMem/blob/main/docs/PRIVACY.md",
  changelogUrl: "https://github.com/Jacquesxu666/UnifyMem/blob/main/CHANGELOG.md",
  docsUrl: "https://github.com/Jacquesxu666/UnifyMem/tree/main/docs",
  foundingCheckoutUrl: (import.meta.env.VITE_FOUNDING_CHECKOUT_URL as string | undefined)?.trim() || "",
  waitlistEndpoint: (import.meta.env.VITE_WAITLIST_ENDPOINT as string | undefined)?.trim() || "",
  contactEmail: (import.meta.env.VITE_CONTACT_EMAIL as string | undefined)?.trim() || "",
} as const;

export type Lang = "en" | "zh";
export type Currency = "USD" | "CNY";
export type ThemeMode = "light" | "dark";
export type WaitlistPlan = "founding" | "team";
