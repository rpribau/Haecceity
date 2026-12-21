// The theme (owner decision 2026-12-15): it follows the system by default; Dark or Light is remembered; System
// returns to following the system, including its later changes.
import { describe, expect, it } from "vitest";
import { initTheme, resolvedTheme, setTheme, THEME_KEY, type ThemeEnv } from "../src/theme";

function env(stored: string | null, prefersLight: boolean) {
  const data = new Map<string, string>(stored === null ? [] : [[THEME_KEY, stored]]);
  let change: (() => void) | undefined;
  const media = { matches: prefersLight, addEventListener: (_: string, f: () => void) => void (change = f) };
  const attrs: Record<string, string> = {};
  const e: ThemeEnv = {
    storage: { getItem: (k) => data.get(k) ?? null, setItem: (k, v) => void data.set(k, v), removeItem: (k) => void data.delete(k) },
    media: media as unknown as ThemeEnv["media"],
    root: { setAttribute: (k: string, v: string) => void (attrs[k] = v) },
  };
  return { e, data, attrs, media, flip: (light: boolean) => ((media.matches = light), change?.()) };
}

describe("theme", () => {
  it("follows the system when nothing is stored, and its changes", () => {
    const t = env(null, true);
    initTheme(t.e);
    expect(t.attrs["data-theme"]).toBe("light");
    t.flip(false);
    expect(t.attrs["data-theme"]).toBe("dark");
  });

  it("a stored choice wins over the system and is remembered; System forgets it", () => {
    const t = env("dark", true);
    initTheme(t.e);
    expect(resolvedTheme()).toBe("dark");
    t.flip(true);
    expect(t.attrs["data-theme"]).toBe("dark");
    setTheme("light");
    expect(t.data.get(THEME_KEY)).toBe("light");
    expect(t.attrs["data-theme"]).toBe("light");
    setTheme("system");
    expect(t.data.has(THEME_KEY)).toBe(false);
    expect(t.attrs["data-theme"]).toBe("light");
    t.flip(false);
    expect(t.attrs["data-theme"]).toBe("dark");
  });

  it("an unreadable store or no media query still gives a theme", () => {
    const t = env(null, false);
    t.e.storage = {
      getItem: () => {
        throw new Error("blocked");
      },
      setItem: () => {
        throw new Error("blocked");
      },
      removeItem: () => {},
    };
    t.e.media = null;
    initTheme(t.e);
    expect(t.attrs["data-theme"]).toBe("dark");
    setTheme("light");
    expect(t.attrs["data-theme"]).toBe("light");
    initTheme(env("bogus", true).e);
    expect(resolvedTheme()).toBe("light");
  });
});
