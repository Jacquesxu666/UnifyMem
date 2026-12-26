import { useEffect, useState } from "react";

export type Appearance = "system" | "light" | "dark";

const APPEARANCE_KEY = "unifymem.appearance";
const REDUCE_MOTION_KEY = "unifymem.reduceMotion";

const media = (): MediaQueryList | null =>
  typeof window !== "undefined" && window.matchMedia
    ? window.matchMedia("(prefers-color-scheme: dark)")
    : null;

/** Screenshot/demo override: `?appearance=light|dark` (not persisted). */
function urlAppearance(): Appearance | null {
  try {
    const v = new URLSearchParams(window.location.search).get("appearance");
    if (v === "light" || v === "dark" || v === "system") return v;
  } catch {
    /* ignore */
  }
  return null;
}

let urlOverride: Appearance | null = typeof window !== "undefined" ? urlAppearance() : null;

/** `?demo=1` → marketing/screenshot mode for the browser preview (hides the Preview badge). */
export function isDemoMode(): boolean {
  try {
    const q = new URLSearchParams(window.location.search);
    return q.has("demo") && q.get("demo") !== "0";
  } catch {
    return false;
  }
}

export function getAppearance(): Appearance {
  if (urlOverride) return urlOverride;
  try {
    const v = localStorage.getItem(APPEARANCE_KEY);
    if (v === "light" || v === "dark" || v === "system") return v;
  } catch {
    /* ignore */
  }
  return "system";
}

export function resolveAppearance(a: Appearance): "light" | "dark" {
  if (a === "system") return media()?.matches ? "dark" : "light";
  return a;
}

export function applyAppearance(a: Appearance = getAppearance()) {
  const dark = resolveAppearance(a) === "dark";
  document.documentElement.classList.toggle("dark", dark);
}

export function getReduceMotion(): boolean {
  try {
    return localStorage.getItem(REDUCE_MOTION_KEY) === "1";
  } catch {
    return false;
  }
}

export function applyReduceMotion(on: boolean = getReduceMotion()) {
  document.documentElement.classList.toggle("reduce-motion", on);
}

type Listener = () => void;
const listeners = new Set<Listener>();
const emit = () => listeners.forEach((l) => l());

export function setAppearance(a: Appearance) {
  urlOverride = null;
  try {
    localStorage.setItem(APPEARANCE_KEY, a);
  } catch {
    /* ignore */
  }
  applyAppearance(a);
  emit();
}

export function setReduceMotion(on: boolean) {
  try {
    localStorage.setItem(REDUCE_MOTION_KEY, on ? "1" : "0");
  } catch {
    /* ignore */
  }
  applyReduceMotion(on);
  emit();
}

/** Cycle light → dark → system (used by the command palette). */
export function cycleAppearance(): Appearance {
  const order: Appearance[] = ["light", "dark", "system"];
  const next = order[(order.indexOf(getAppearance()) + 1) % order.length];
  setAppearance(next);
  return next;
}

let initialized = false;
/** Call once at startup (main.tsx). Applies classes and follows the OS setting. */
export function initTheme() {
  if (initialized) return;
  initialized = true;
  applyAppearance();
  applyReduceMotion();
  const mq = media();
  const onChange = () => {
    if (getAppearance() === "system") {
      applyAppearance("system");
      emit();
    }
  };
  mq?.addEventListener?.("change", onChange);
}

/** React hook: current appearance preference + resolved scheme. */
export function useTheme() {
  const [, force] = useState(0);
  useEffect(() => {
    const l = () => force((n) => n + 1);
    listeners.add(l);
    return () => {
      listeners.delete(l);
    };
  }, []);
  const appearance = getAppearance();
  return {
    appearance,
    resolved: resolveAppearance(appearance),
    reduceMotion: getReduceMotion(),
    setAppearance,
    setReduceMotion,
  };
}
