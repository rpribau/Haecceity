// Colour literals live in theme.css only (UI-VISUAL §9, §10.2): no hex, rgb(), hsl() or named colour in any other
// stylesheet, none in the components, and no `style` attribute in markup (the CSP's `style-src 'self'`).
import { readdirSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";
import { describe, expect, it } from "vitest";

const src = join(process.cwd(), "src");
const files = (dir: string): string[] =>
  readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? files(join(dir, e.name)) : [join(dir, e.name)]));
const all = files(src).filter((f) => !f.includes(`${join(src, "gen")}`));

const NAMED =
  /\b(white|black|red|green|blue|gray|grey|silver|yellow|orange|purple|pink|brown|navy|teal|olive|maroon|lime|aqua|cyan|magenta|fuchsia|indigo|violet|gold|beige|coral|crimson|khaki|salmon|tomato)\b/i;

describe("no colour literals outside theme.css", () => {
  it("stylesheets use the tokens", () => {
    const found: string[] = [];
    for (const f of all.filter((f) => f.endsWith(".css") && !f.endsWith("theme.css"))) {
      const text = readFileSync(f, "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
      for (const [, prop, value] of text.matchAll(/([\w-]+)\s*:\s*([^;{}]+);/g)) {
        if (/#[0-9a-f]{3,8}\b/i.test(value!) || /\b(rgba?|hsla?|hwb|lab|lch|oklab|oklch)\(/i.test(value!) || NAMED.test(value!)) {
          found.push(`${relative(src, f)}: ${prop}: ${value!.trim()}`);
        }
      }
    }
    expect(found).toEqual([]);
  });

  it("components carry no colour and no style attribute", () => {
    const found: string[] = [];
    for (const f of all.filter((f) => f.endsWith(".tsx"))) {
      const text = readFileSync(f, "utf8");
      if (/#[0-9a-f]{6}\b|#[0-9a-f]{3}\b/i.test(text)) found.push(`${relative(src, f)}: hex colour`);
      if (/\b(rgba?|hsla?)\(/.test(text)) found.push(`${relative(src, f)}: rgb()/hsl()`);
      if (/\bstyle\s*=/.test(text)) found.push(`${relative(src, f)}: style attribute`);
    }
    expect(found).toEqual([]);
  });
});
