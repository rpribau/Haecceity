// What a streamed answer costs (DESKTOP-APP.md §5.2): a 30,000-character markdown answer arrives 16 characters at a
// time into the real `Markdown` component (production build) in headless Chrome; prints, as JSON, the time React and
// the markdown reader take per piece, the characters read and the page nodes changed. Layout and paint are not in it.
//   HAE_UI_HOST_NODE=1 tools/node.sh node tools/measure-stream.mjs [another Markdown.tsx in src/render/]
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { loadavg, tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "@playwright/test";
import { build } from "vite";

const ui = join(dirname(fileURLToPath(import.meta.url)), "..");
const component = join(ui, process.argv[2] ?? "src/render/Markdown.tsx");
const out = mkdtempSync(join(tmpdir(), "hae-measure-"));

function page() {
  const part = (i) => `## Part ${i}

The parser keeps **one** state for each file, and \`reset()\` clears it between runs (see https://example.com/${i}). The
second test reads what the first one left, which is why it only fails when both run in the same process.

- the *first* item of ${i}
- a second one with \`code\`
  - and a nested one

\`\`\`rust
fn part_${i}(input: &str) -> Result<usize, Error> {
    let mut count = 0; // how many
    for line in input.lines() { count += line.len(); }
    Ok(count)
}
\`\`\`

| file | tests | result |
|---|---:|---|
| src/lib.rs | ${i} | passed |
| src/main.rs | 2 | failed |

`;
  let text = "";
  for (let i = 1; text.length < 30000; i++) text += part(i);
  text = text.slice(0, 30000);
  const box = document.createElement("div");
  document.body.append(box);
  const root = createRoot(box);
  let nodes = 0;
  const seen = new MutationObserver(() => {});
  seen.observe(box, { childList: true, subtree: true, characterData: true });
  const count = () => {
    for (const m of seen.takeRecords()) nodes += m.type === "characterData" ? 1 : m.addedNodes.length + m.removedNodes.length;
  };
  const ms = [];
  window.charactersRead = 0;
  for (let end = 16; end <= text.length; end += 16) {
    const t0 = performance.now();
    flushSync(() => root.render(createElement(Markdown, { text: text.slice(0, end) })));
    ms.push(performance.now() - t0);
    count();
  }
  const mean = (list) => +(list.reduce((a, b) => a + b, 0) / list.length).toFixed(3);
  const sorted = [...ms].sort((a, b) => a - b);
  return {
    characters: text.length,
    pieces: ms.length,
    total_ms: Math.round(ms.reduce((a, b) => a + b, 0)),
    mean_ms: mean(ms),
    first_tenth_mean_ms: mean(ms.slice(0, ms.length / 10)),
    last_tenth_mean_ms: mean(ms.slice(-ms.length / 10)),
    p95_ms: +sorted[Math.floor(ms.length * 0.95)].toFixed(3),
    max_ms: +sorted.at(-1).toFixed(3),
    characters_read_per_piece: Math.round(window.charactersRead / ms.length),
    page_nodes_changed_per_piece: +(nodes / ms.length).toFixed(2),
  };
}

/** Everything the parser reads goes through `revealHidden` first: count its characters. */
function count(code, id) {
  if (!id.endsWith("/src/text/visible.ts")) return null;
  const head = "export function revealHidden(text: string): string {";
  if (!code.includes(head)) throw new Error("revealHidden changed: count what the parser reads another way");
  return code.replace(head, `${head} (window as any).charactersRead += text.length;`);
}

let browser;
try {
  const entry = join(out, "entry.js");
  writeFileSync(
    entry,
    `import { createElement } from ${JSON.stringify(join(ui, "node_modules/react/index.js"))};
import { createRoot } from ${JSON.stringify(join(ui, "node_modules/react-dom/client.js"))};
import { flushSync } from ${JSON.stringify(join(ui, "node_modules/react-dom/index.js"))};
import { Markdown } from ${JSON.stringify(component)};
window.measure = ${page};`,
  );
  await build({
    root: ui,
    configFile: false,
    logLevel: "error",
    plugins: [{ name: "count", enforce: "pre", transform: count }],
    build: { outDir: join(out, "dist"), rollupOptions: { input: entry, output: { entryFileNames: "page.js" } } },
  });
  // Playwright gives Chrome a profile of its own and keeps it off the macOS Keychain; the flags say so again.
  browser = await chromium.launch({ channel: "chrome", args: ["--use-mock-keychain", "--password-store=basic"] });
  const tab = await browser.newPage();
  await tab.addScriptTag({ type: "module", content: readFileSync(join(out, "dist/page.js"), "utf8") });
  await tab.waitForFunction(() => "measure" in window);
  console.log(JSON.stringify({ load: +loadavg()[0].toFixed(1), ...(await tab.evaluate(() => window.measure())) }, null, 2));
} finally {
  await browser?.close();
  rmSync(out, { recursive: true, force: true });
}
