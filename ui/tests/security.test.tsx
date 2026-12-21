// Untrusted text on the page (UI.md §4.4, audit A4, A8): no HTML from text, links and images by rule, hidden
// characters shown, and no HTML sink in the sources or the built bundle.
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { Markdown, safeUrl } from "../src/render/Markdown";
import { Transcript } from "../src/views/Transcript";
import { fold, mount } from "./render-helpers";

const hostile = [
  "<script>window.pwned = 1</script>",
  '<img src="https://evil.example/x.png" onerror="window.pwned=1">',
  "<iframe src=https://evil.example></iframe>",
  "[click](javascript:window.pwned=1)",
  "[data](data:text/html;base64,PHNjcmlwdD4=)",
  "[rel](/relative/path)",
  "![tracker](https://evil.example/t.gif)",
  "[ok](https://example.com/a?b=1 'title')",
  "<https://example.com/auto>",
  "mail [me](mailto:a@example.com)",
  "bidi ‮gnp.exe and zero​width",
].join("\n\n");

describe("markdown of untrusted text", () => {
  it("renders no HTML, no image, no unsafe link", async () => {
    const root = await mount(<Markdown text={hostile} />);
    for (const tag of ["script", "img", "iframe", "object", "embed", "style", "link", "video", "audio", "source"]) {
      expect(root.querySelectorAll(tag), tag).toHaveLength(0);
    }
    expect((window as { pwned?: number }).pwned).toBeUndefined();
    const links = [...root.querySelectorAll("a")];
    expect(links.map((a) => a.getAttribute("href"))).toEqual([
      "https://evil.example/t.gif",
      "https://example.com/a?b=1",
      "https://example.com/auto",
      "mailto:a@example.com",
    ]);
    for (const a of links) {
      expect(a.getAttribute("target")).toBe("_blank");
      expect(a.getAttribute("rel")).toBe("noopener noreferrer");
    }
    const text = root.textContent ?? "";
    expect(text).toContain("(link not opened: javascript:window.pwned=1)");
    expect(text).toContain("(link not opened: data:text/html;base64,PHNjcmlwdD4=)");
    expect(text).toContain("(link not opened: /relative/path)");
    expect(text).toContain('[image "tracker": ');
    expect(text).toContain("(https://example.com/a?b=1)");
    expect(text).toContain("\\u{202e}gnp.exe");
    expect(text).toContain("zero\\u{200b}width");
    expect(text).not.toMatch(/[‮​]/);
  });

  it("allows only absolute http, https and mailto", () => {
    expect(safeUrl("https://a.example/x")).toBe("https://a.example/x");
    expect(safeUrl("mailto:a@b.c")).toBe("mailto:a@b.c");
    for (const bad of ["javascript:alert(1)", "JaVaScRiPt:alert(1)", " javascript:x", "data:x", "vbscript:x", "file:///etc/passwd", "/x", "//evil.example/x", "blob:x", ""]) {
      expect(safeUrl(bad), bad).toBeNull();
    }
  });

  it("shows tool, user and title text as text with hidden characters escaped", async () => {
    const s = fold([
      { type: "tool_call_started", call: { id: "c", name: "bash\u001b[2J", arguments: '{"command":"echo <b>x</b> ‮evil"}' } },
      { type: "tool_call_finished", call_id: "c", title: "echo <img src=x onerror=alert(1)>", output: "\u001b[31mred\u001b[0m <script>x</script>", is_error: false },
      { type: "error", message: "<b>bold?</b> ⁦isolate" },
    ]);
    const root = await mount(<Transcript blocks={s.blocks} />);
    expect(root.querySelectorAll("b, img, script")).toHaveLength(0);
    const text = root.textContent ?? "";
    expect(text).toContain("bash\\u{1b}[2J");
    expect(text).toContain("\\u{1b}[31mred\\u{1b}[0m <script>x</script>");
    expect(text).toContain("<b>bold?</b> \\u{2066}isolate");
    expect(text).not.toMatch(/[\u001b‮⁦]/);
  });
});

function files(dir: string, keep: (f: string) => boolean): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? files(path, keep) : keep(path) ? [path] : [];
  });
}

const SINKS = /dangerouslySetInnerHTML|innerHTML|outerHTML|insertAdjacentHTML|document\.write|srcdoc|createContextualFragment|DOMParser/;

describe("no HTML sink", () => {
  it("anywhere in the sources (audit A4)", () => {
    const sources = files(join(process.cwd(), "src"), (f) => /\.(ts|tsx)$/.test(f)).concat(
      files(join(process.cwd(), "e2e"), (f) => f.endsWith(".ts")),
    );
    expect(sources.length).toBeGreaterThan(20);
    for (const f of sources) expect(SINKS.test(readFileSync(f, "utf8")), f).toBe(false);
  });

  it("in the built bundle, beyond react-dom's own and highlight.js's unused DOM path", () => {
    const assets = join(process.cwd(), "../crates/hae-serve/web/assets");
    const js = files(assets, (f) => f.endsWith(".js")).map((f) => readFileSync(f, "utf8")).join("\n");
    // Allowed: react-dom (a constant `<script></script>` probe, the `dangerouslySetInnerHTML` prop this code never
    // passes, the prop name in two switch lists) and highlight.js's `highlightElement` (never called: lowlight
    // highlights to a tree).
    const allowed = [
      /createElement\(`div`\),\w+\.innerHTML=`<script><\\\/script>`/g,
      /__html!==\w+&&\(\w+\.innerHTML=\w+\)/g,
      /case`innerHTML`/g,
      /unescaped HTML\.`,\w+\.innerHTML\)/g,
      /\w+\.innerHTML=\w+\.value/g,
    ];
    const total = js.match(/innerHTML/g)?.length ?? 0;
    const known = allowed.reduce((n, re) => n + (js.match(re)?.length ?? 0), 0);
    expect(total, "an innerHTML use outside the allowed list").toBe(known);
    expect(js).not.toMatch(/__html:/);
    expect(js).not.toMatch(/outerHTML|insertAdjacentHTML|document\.write\(|srcdoc|createContextualFragment/);
  });
});
