// @vitest-environment node
// The order of the page's styles is written in one place, src/styles.ts (T147-001): of two rules with the same weight
// the later file wins, so a stylesheet imported by some other module would take whatever place that module's first
// import gave it.
import { readdirSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";
import { build, type Plugin } from "vite";
import { describe, expect, it } from "vitest";

const src = join(process.cwd(), "src");
const files = readdirSync(src, { recursive: true, encoding: "utf8" }).map((f) => f.replaceAll("\\", "/"));

/** The agreed order. A new stylesheet is added here and in styles.ts, after the files whose rules it overrides. */
const ORDER = [
  "theme.css",
  "base.css",
  "views/layout.css",
  "render/render.css",
  "views/controls.css",
  "views/composer.css",
  "views/chat-place.css",
  "dialogs/cards.css",
  "pages/chats.css",
  "views/chooser.css",
  "views/snippets.css",
  "views/update.css",
  "pages/settings/knowledge/ask.css",
  "pages/settings/models/models.css",
  "pages/pages.css",
  "pages/setup/setup.css",
  "pages/settings/team/team.css",
  "pages/settings/terminal/keys.css",
  "pages/settings/safety/safety.css",
  "pages/settings/signin/signin.css",
  "pages/settings/web/sources.css",
  "views/sidebar.css",
  "pages/settings/settings.css",
  "pages/settings/providers/providers.css",
  "pages/settings/tools/tools.css",
  "pages/settings/catalog/catalog.css",
  "pages/knowledge.css",
  "pages/team/team.css",
  "terminal/terminal.css",
];

describe("the order of the page's styles", () => {
  it("only src/styles.ts and the terminal frame's own document import a stylesheet", () => {
    const importers = files.filter((f) => /\.tsx?$/.test(f) && /(import|from)\s*\(?\s*["'][^"'\n]*\.css["'?]/.test(readFileSync(join(src, f), "utf8")));
    expect(importers.sort()).toEqual(["styles.ts", "terminal/frame/main.ts"]);
    const css = files.filter((f) => f.endsWith(".css") && f !== "terminal/frame/frame.css" && readFileSync(join(src, f), "utf8"));
    expect([...ORDER].sort(), "every stylesheet of the page is in the list").toEqual(css.sort());
  });

  it("the built page takes the files in that order", { timeout: 120_000 }, async () => {
    let built: string[] = [];
    const see: Plugin = {
      name: "see-css-order",
      generateBundle(_options, bundle) {
        for (const c of Object.values(bundle))
          if (c.type === "chunk" && c.name === "index") built = c.moduleIds.filter((id) => id.endsWith(".css")).map((id) => relative(src, id));
      },
    };
    await build({ configFile: join(process.cwd(), "vite.config.ts"), logLevel: "error", plugins: [see], build: { write: false } });
    expect(built).toEqual(ORDER);
  });
});
