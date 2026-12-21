// The tokens of UI-DESIGN-2 §4.3 exist in both themes with the mock's values, and the contrast of §4.3 holds (WCAG 2.x
// relative luminance, an alpha colour composited on the surface it sits on): body text >= 7:1, meta and every status
// word >= 4.5:1, focus and map outlines >= 3:1. The 0.2 colour aliases are gone and no stylesheet uses one (W7). A missing or
// weakened token fails here.
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

const css = readFileSync(join(process.cwd(), "src/theme.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");

function block(selector: string): Record<string, string> {
  const at = css.indexOf(`${selector} {`);
  if (at < 0) throw new Error(`${selector} not found`);
  const body = css.slice(at, css.indexOf("}", at));
  return Object.fromEntries([...body.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)].map((m) => [m[1]!, m[2]!.trim()]));
}

const light = block(":root");
const ownDark = block(':root[data-theme="dark"]');
const dark = { ...light, ...ownDark };

type Rgba = [number, number, number, number];

function parse(theme: Record<string, string>, value: string): Rgba {
  const v = value.trim();
  const ref = /^var\((--[\w-]+)\)$/.exec(v);
  if (ref) return parse(theme, theme[ref[1]!] ?? "");
  const hex = /^#([0-9a-f]{6})$/i.exec(v);
  if (hex) return [0, 2, 4].map((i) => parseInt(hex[1]!.slice(i, i + 2), 16)).concat(1) as Rgba;
  const rgb = /^rgb\((\d+) (\d+) (\d+)(?: \/ ([\d.]+))?\)$/.exec(v);
  if (rgb) return [+rgb[1]!, +rgb[2]!, +rgb[3]!, rgb[4] === undefined ? 1 : +rgb[4]];
  throw new Error(`cannot read colour "${value}"`);
}

const over = (top: Rgba, under: Rgba): Rgba => [0, 1, 2].map((i) => top[i]! * top[3] + under[i]! * (1 - top[3])).concat(1) as Rgba;

function luminance([r, g, b]: Rgba): number {
  const lin = (c: number) => ((c /= 255) <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
  return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
}

/** Contrast of `ink` on `layers` (bottom first), every layer composited on the one under it. */
function contrast(theme: Record<string, string>, ink: string, ...layers: string[]): number {
  const bg = layers.map((l) => parse(theme, `var(${l})`)).reduce((under, top) => over(top, under), [0, 0, 0, 1] as Rgba);
  const fg = over(parse(theme, `var(${ink})`), bg);
  const [a, b] = [luminance(fg), luminance(bg)].sort((x, y) => y - x);
  return (a! + 0.05) / (b! + 0.05);
}

const SURFACES = ["--paper", "--raised", "--sunk"];
/** Every colour token of design 2; each is defined by both themes. */
const COLOURS = [
  ...SURFACES, "--ink", "--ink-2", "--ink-3", "--line", "--line-2", "--hover", "--press", "--primary", "--on-primary",
  "--focus", "--attn", "--attn-bg", "--attn-line", "--ok", "--ok-bg", "--fail", "--fail-bg", "--conv", "--conv-bg",
  "--model", "--model-bg", "--add-bg", "--add-ink", "--del-bg", "--del-ink", "--scrim", "--edge", "--edge-strong",
  "--node", "--node-ring", "--syn-keyword", "--syn-string", "--syn-number", "--syn-comment", "--syn-function", "--syn-type",
];
/** The 0.2 colour names B0 kept as aliases for one wave; W7 removed them. */
const ALIASES = [
  "--bg-sidebar", "--bg-canvas", "--bg-raised", "--bg-overlay", "--bg-bubble", "--bg-code", "--bg-code-head", "--bg-scrim",
  "--fill-hover", "--fill-active", "--fill-selected", "--fill-skeleton", "--line-strong", "--line-control", "--text",
  "--text-secondary", "--text-muted", "--accent", "--on-accent", "--accent-ink", "--focus-ring", "--primary-bg",
  "--primary-bg-hover", "--primary-ink", "--ok-tint", "--warn", "--warn-tint", "--danger", "--danger-tint", "--danger-solid",
  "--on-danger", "--diff-add-bg", "--diff-add-ink", "--diff-del-bg", "--diff-del-ink", "--diff-hunk-bg",
];

/** The values of docs/design/ui-mock-2/app.css (except --ink-3) (light, dark), spelled as theme.css spells them. */
const MOCK: Record<string, [string, string]> = {
  "--paper": ["#fafaf8", "#161615"],
  "--raised": ["#ffffff", "#20201e"],
  "--sunk": ["#f2f2ef", "#111110"],
  "--ink": ["#1b1b19", "#ebebe6"],
  "--ink-2": ["#4f4f4b", "#b3b3ac"],
  // Not the mock's #6b6b66 / #8c8c85: those fall under 4.5:1 on a hovered row (docs/design/notes/UID-B0.md).
  "--ink-3": ["#686863", "#91918a"],
  "--focus": ["#2563d6", "#7aa7ff"],
  "--attn": ["#8f5200", "#f1b35a"],
  "--attn-bg": ["#fff3df", "rgb(241 179 90 / 0.12)"],
  "--ok": ["#17703f", "#5cc28a"],
  "--ok-bg": ["#e8f4ec", "rgb(92 194 138 / 0.12)"],
  "--fail": ["#b3261e", "#ff7d72"],
  "--fail-bg": ["#fdecea", "rgb(255 125 114 / 0.12)"],
  "--conv": ["#1d5aa6", "#84b3f2"],
  "--model": ["#6a45b8", "#b9a3f7"],
};

describe("theme tokens", () => {
  it("both themes define every colour token, with the mock's values", () => {
    for (const token of COLOURS) {
      expect(light[token], `light ${token}`).toBeDefined();
      expect(ownDark[token], `dark ${token}`).toBeDefined();
    }
    for (const [token, [l, d]] of Object.entries(MOCK)) {
      expect(light[token], token).toBe(l);
      expect(ownDark[token], token).toBe(d);
    }
  });

  for (const [name, theme] of [["light", light], ["dark", dark]] as const) {
    it(`${name}: every colour token is readable`, () => {
      for (const token of COLOURS) expect(() => parse(theme, `var(${token})`), token).not.toThrow();
    });

    it(`${name}: the contrast of UI-DESIGN-2 §4.3 holds`, () => {
      const low: string[] = [];
      const need = (min: number, ink: string, ...layers: string[]) => {
        const c = contrast(theme, ink, ...layers);
        if (c < min) low.push(`${ink} on ${layers.join(" + ")}: ${c.toFixed(2)} < ${min}`);
      };
      for (const s of SURFACES) {
        need(7, "--ink", s);
        need(7, "--ink-2", s);
        need(4.5, "--ink-3", s);
        need(4.5, "--ink-3", s, "--hover");
        need(4.5, "--ink", s, "--press");
        for (const word of ["--attn", "--ok", "--fail", "--conv", "--model"]) need(4.5, word, s);
        need(4.5, "--attn", s, "--attn-bg");
        need(4.5, "--ok", s, "--ok-bg");
        need(4.5, "--fail", s, "--fail-bg");
        need(4.5, "--conv", s, "--conv-bg");
        need(4.5, "--model", s, "--model-bg");
        need(4.5, "--ink", s, "--fail-bg");
        need(3, "--focus", s);
        need(3, "--node-ring", s);
      }
      need(7, "--on-primary", "--primary");
      need(4.5, "--on-primary", "--ink-2"); // a primary button's hover
      need(4.5, "--add-ink", "--sunk", "--add-bg");
      need(4.5, "--del-ink", "--sunk", "--del-bg");
      need(4.5, "--ink", "--sunk", "--add-bg");
      need(4.5, "--ink", "--sunk", "--del-bg");
      for (const syn of ["--syn-keyword", "--syn-string", "--syn-number", "--syn-comment", "--syn-function", "--syn-type"]) need(4.5, syn, "--sunk");
      expect(low).toEqual([]);
    });
  }

  it("no 0.2 alias is left (so no brand accent either): theme.css defines none and no stylesheet uses one", () => {
    for (const token of ALIASES) expect([token, light[token], ownDark[token]]).toEqual([token, undefined, undefined]);
    const sheets = (dir: string): string[] =>
      readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? sheets(join(dir, e.name)) : e.name.endsWith(".css") ? [join(dir, e.name)] : []));
    const used = sheets(join(process.cwd(), "src")).flatMap((f) =>
      ALIASES.filter((a) => new RegExp(`var\\(${a}[,)]`).test(readFileSync(f, "utf8"))).map((a) => `${a} in ${f}`),
    );
    expect(used).toEqual([]);
  });

  it("type, radii and motion are those of UI-DESIGN-2 §4.2, §4.4, §4.5; reduced motion zeroes every duration", () => {
    expect([light["--t-hero"], light["--t-page"], light["--t-title"], light["--t-body"], light["--t-ui"], light["--t-meta"], light["--t-mono"]])
      .toEqual(["26px", "22px", "17px", "15px", "13.5px", "12px", "12.5px"]);
    expect([light["--lh-hero"], light["--lh-page"], light["--lh-title"], light["--lh-body"], light["--lh-ui"], light["--lh-meta"], light["--lh-mono"]])
      .toEqual(["1.2", "1.25", "1.3", "1.6", "1.45", "1.4", "1.6"]);
    expect([light["--r-s"], light["--r-m"], light["--r-l"], light["--r-xl"]]).toEqual(["6px", "8px", "12px", "14px"]);
    expect([light["--fast"], light["--move"], light["--unfold"], light["--camera"]]).toEqual(["110ms", "220ms", "260ms", "300ms"]);
    const reduced = /@media \(prefers-reduced-motion: reduce\) \{\s*:root \{([^}]*)\}/.exec(css)?.[1] ?? "";
    const durations = Object.keys(light).filter((k) => /^\d+ms$/.test(light[k]!));
    expect(durations.length).toBeGreaterThan(0);
    for (const d of durations) expect(reduced, d).toMatch(new RegExp(`${d}\\s*:\\s*0ms;`));
  });

  it("the fonts are the bundled files, nothing remote", () => {
    const urls = [...css.matchAll(/url\(([^)]*)\)/g)].map((m) => m[1]);
    expect(urls).toEqual(['"./fonts/Inter-latin.woff2"', '"./fonts/Inter-latin-ext.woff2"']);
  });
});
