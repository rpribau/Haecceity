// What a streamed answer costs (DESKTOP-APP.md §5.2): 30,000 characters arrive 32 at a time, one piece a frame, into the
// real `Markdown` component (production build) in headless Chrome. Four answers: mixed markdown, one long code block,
// one long list, and mixed markdown with a footnote defined at its start. Prints for each, as JSON, the time React and
// the markdown reader take per piece and when the turn ends, the characters read, the page nodes changed, and from
// Chrome itself the share of a core the page's main thread used (layout and paint too, this bare page only).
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

async function page(kind) {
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
  if (kind === "code") text = "```rust\n";
  if (kind === "definition") text = "One[^1].\n\n[^1]: a note\n\n";
  for (let i = 1; text.length < 30000; i++) {
    if (kind === "code") text += `fn part_${i}(input: &str) -> usize {\n    input.lines().count() + ${i} // how many\n}\n\n`;
    else if (kind === "list") text += `- the *first* item of ${i}, with \`code\`\n  - and a nested one\n`;
    else text += part(i);
  }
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
  const draw = (props) => {
    const t0 = performance.now();
    flushSync(() => root.render(createElement(Markdown, props)));
    return performance.now() - t0;
  };
  const ms = [];
  window.charactersRead = 0;
  for (let end = 32; end < text.length + 32; end += 32) {
    await new Promise(requestAnimationFrame);
    ms.push(draw({ text: text.slice(0, end), streaming: true }));
    count();
  }
  const read = window.charactersRead;
  const end_ms = +draw({ text, streaming: false }).toFixed(3);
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
    end_ms,
    characters_read_per_piece: Math.round(read / ms.length),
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
  const results = {};
  for (const kind of ["mixed", "code", "list", "definition"]) {
    const tab = await browser.newPage();
    await tab.addScriptTag({ type: "module", content: readFileSync(join(out, "dist/page.js"), "utf8") });
    await tab.waitForFunction(() => "measure" in window);
    const chrome = await tab.context().newCDPSession(tab);
    await chrome.send("Performance.enable");
    const used = async () => {
      const { metrics } = await chrome.send("Performance.getMetrics");
      const of = (name) => metrics.find((m) => m.name === name).value;
      return [of("TaskDuration"), of("Timestamp")];
    };
    const [task, at] = await used();
    const result = await tab.evaluate((k) => window.measure(k), kind);
    const [task2, at2] = await used();
    results[kind] = { load: +loadavg()[0].toFixed(1), share_of_a_core: `${((100 * (task2 - task)) / (at2 - at)).toFixed(1)} %`, seconds: +(at2 - at).toFixed(1), ...result };
    await tab.close();
  }
  console.log(JSON.stringify(results, null, 2));
} finally {
  await browser?.close();
  rmSync(out, { recursive: true, force: true });
}
