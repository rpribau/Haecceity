// The colour theme (UI-VISUAL §3, §8.20; owner decision of 2026-12-15): it follows the system by default; the person
// can pick Dark or Light, remembered per browser in localStorage (`hae.theme`), and System returns to following
// the system. Sets `data-theme` on <html> before React's first render, so no colour transition runs on load.
import { useSyncExternalStore } from "react";
import { inApp, keepTheme } from "./wire/app";

export type ThemeChoice = "system" | "dark" | "light";
export type Theme = "dark" | "light";
export const THEME_KEY = "hae.theme";

type Media = Pick<MediaQueryList, "matches"> & Partial<Pick<MediaQueryList, "addEventListener">>;
export interface ThemeEnv {
  storage: Pick<Storage, "getItem" | "setItem" | "removeItem"> | null;
  /** `(prefers-color-scheme: light)`; null when the browser cannot say (System then means dark). */
  media: Media | null;
  root: Pick<Element, "setAttribute">;
}

let env: ThemeEnv | null = null;
let choice: ThemeChoice = "system";
const listeners = new Set<() => void>();

function browserEnv(): ThemeEnv {
  let storage: ThemeEnv["storage"] = null;
  try {
    storage = window.localStorage; // the getter itself throws when site data is blocked
  } catch {
    // not kept
  }
  return { storage, media: window.matchMedia?.("(prefers-color-scheme: light)") ?? null, root: document.documentElement };
}

export const resolvedTheme = (): Theme => (choice === "system" ? (env?.media?.matches ? "light" : "dark") : choice);

function apply(): void {
  env?.root.setAttribute("data-theme", resolvedTheme());
  for (const l of listeners) l();
}

/** Reads the stored choice, applies it and follows the system's changes while the choice is System. */
export function initTheme(e: ThemeEnv = browserEnv()): void {
  env = e;
  let stored: string | null = null;
  try {
    stored = e.storage?.getItem(THEME_KEY) ?? null;
  } catch {
    // unreadable: System
  }
  choice = stored === "dark" || stored === "light" ? stored : "system";
  e.media?.addEventListener?.("change", () => choice === "system" && env === e && apply());
  apply();
}

export function setTheme(next: ThemeChoice): void {
  choice = next;
  if (inApp) keepTheme(next);
  try {
    if (next === "system") env?.storage?.removeItem(THEME_KEY);
    else env?.storage?.setItem(THEME_KEY, next);
  } catch {
    // applied for this page only
  }
  apply();
}

const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => void listeners.delete(l);
};
const snapshot = () => `${choice} ${resolvedTheme()}`;

/** The choice and the theme it resolves to, re-rendering on a change. */
export function useTheme(): { choice: ThemeChoice; theme: Theme } {
  useSyncExternalStore(subscribe, snapshot, snapshot);
  return { choice, theme: resolvedTheme() };
}
