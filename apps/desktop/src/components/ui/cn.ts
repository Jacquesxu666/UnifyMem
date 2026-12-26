export type ClassValue = string | false | null | undefined | 0;

/** Tiny className joiner (no tailwind-merge; put overrides last). */
export function cn(...parts: ClassValue[]): string {
  return parts.filter(Boolean).join(" ");
}

export type Tone = "neutral" | "accent" | "success" | "warning" | "danger";

export const toneText: Record<Tone, string> = {
  neutral: "text-label-2",
  accent: "text-accent",
  success: "text-success",
  warning: "text-warning",
  danger: "text-danger",
};

export const toneBg: Record<Tone, string> = {
  neutral: "bg-label-3",
  accent: "bg-accent",
  success: "bg-success",
  warning: "bg-warning",
  danger: "bg-danger",
};

export const toneSoft: Record<Tone, string> = {
  neutral: "bg-fill text-label-2",
  accent: "bg-accent/10 text-accent",
  success: "bg-success/15 text-[rgb(36_138_61)] dark:text-success",
  warning: "bg-warning/15 text-[rgb(178_80_0)] dark:text-warning",
  danger: "bg-danger/10 text-danger",
};
