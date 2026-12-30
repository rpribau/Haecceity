// Build of the web UI (UI.md §6). Writes crates/hae-serve/web/ with BUILD.json (the sources' hash, §6.2) and
// THIRD-PARTY.json / THIRD-PARTY-NOTICES.txt (the bundled npm packages and their licences, §8).
import { createHash } from "node:crypto";
import { readFileSync, readdirSync, existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import react from "@vitejs/plugin-react";
import { version as viteVersion, type Plugin } from "vite";
import { defineConfig } from "vitest/config";

const root = dirname(fileURLToPath(import.meta.url));
const outDir = join(root, "../crates/hae-serve/web");

/** The files BUILD.json hashes, relative to `ui/`, `/` separators, sorted bytewise. A symlink is refused. */
export function sourceFiles(dir = root): string[] {
  const walk = (rel: string): string[] =>
    readdirSync(join(dir, rel), { withFileTypes: true }).flatMap((e) => {
      const path = `${rel}/${e.name}`;
      if (e.isSymbolicLink()) throw new Error(`${path}: a symlink in ui/src is not allowed`);
      return e.isDirectory() ? walk(path) : e.isFile() ? [path] : [];
    });
  const fixed = ["index.html", "terminal.html", "package.json", "package-lock.json", "vite.config.ts", "tsconfig.json"];
  return [...fixed, ...walk("src")].sort((a, b) => Buffer.compare(Buffer.from(a), Buffer.from(b)));
}

/** SHA-256 over each file: path, a 0 byte, the length as 8 bytes little-endian, the bytes (UI.md §6.2). */
export function sourcesSha256(dir = root): string {
  const hash = createHash("sha256");
  for (const path of sourceFiles(dir)) {
    const bytes = readFileSync(join(dir, path));
    const length = Buffer.alloc(8);
    length.writeBigUInt64LE(BigInt(bytes.length));
    hash.update(path).update(Buffer.from([0])).update(length).update(bytes);
  }
  return hash.digest("hex");
}

function buildInfo(): Plugin {
  return {
    name: "hae-build-info",
    apply: "build",
    generateBundle() {
      const info = { sources_sha256: sourcesSha256(), vite: viteVersion };
      this.emitFile({ type: "asset", fileName: "BUILD.json", source: `${JSON.stringify(info, null, 2)}\n` });
    },
  };
}

/** Licences the bundle may carry (the project is MIT; permissive licences only, UI.md §8). */
const ALLOWED = new Set(["MIT", "ISC", "BSD-2-Clause", "BSD-3-Clause", "0BSD", "Unlicense", "CC0-1.0", "Apache-2.0"]);

/** Assets bundled from outside npm (UI-VISUAL §4.1, §7.1; notes/UI-VISUAL.md has their sources and checksums). OFL-1.1
 * is allowed for these font files only (owner decision), never for an npm package. */
const ASSETS = [
  { name: "Inter (font, src/fonts/)", version: "Google Fonts v21", license: "OFL-1.1", file: "src/fonts/OFL.txt" },
  { name: "Lucide (icons, src/icons/Icon.tsx)", version: "bc3f401", license: "ISC AND MIT", file: "src/icons/LICENSE" },
];

/** The npm packages bundled into the output, with their licence text; the build fails on any other licence. */
function licences(): Plugin {
  return {
    name: "hae-licences",
    apply: "build",
    generateBundle(_options, bundle) {
      const found = new Map<string, { name: string; version: string; license: string; text: string }>();
      for (const chunk of Object.values(bundle)) {
        if (chunk.type !== "chunk") continue;
        for (const id of chunk.moduleIds) {
          const at = id.lastIndexOf("/node_modules/");
          if (at < 0 || id.startsWith("\0")) continue;
          const [scope = "", sub = ""] = id.slice(at + "/node_modules/".length).split("/");
          const name = scope.startsWith("@") ? `${scope}/${sub}` : scope;
          if (found.has(name)) continue;
          const dir = `${id.slice(0, at)}/node_modules/${name}`;
          const pkg = JSON.parse(readFileSync(join(dir, "package.json"), "utf8"));
          if (!ALLOWED.has(pkg.license)) this.error(`${name}: licence ${String(pkg.license)} is not allowed in the bundle`);
          const file = readdirSync(dir).find((f) => /^(licen[cs]e|copying)(\.|$)/i.test(f));
          if (!file || !existsSync(join(dir, file))) return this.error(`${name}: no licence file`);
          found.set(name, { name, version: pkg.version, license: pkg.license, text: readFileSync(join(dir, file), "utf8") });
        }
      }
      const assets = ASSETS.map(({ file, ...row }) => ({ ...row, text: readFileSync(join(root, file), "utf8") }));
      const rows = [...found.values(), ...assets].sort((a, b) => (a.name < b.name ? -1 : 1));
      const json = rows.map(({ name, version, license }) => ({ name, version, license }));
      this.emitFile({ type: "asset", fileName: "THIRD-PARTY.json", source: `${JSON.stringify(json, null, 2)}\n` });
      // One block for each package, in THIRD-PARTY.json's order; a text already printed to the letter is pointed to.
      const first = new Map<string, string>();
      const notices = rows
        .map((r) => {
          const text = r.text.trim();
          const same = first.get(text);
          if (!same) first.set(text, `${r.name} ${r.version}`);
          return `${r.name} ${r.version} (${r.license})\n\n${same ? `The licence text is the same, to the letter, as the one of ${same} above.` : text}\n`;
        })
        .join("\n----\n\n");
      this.emitFile({ type: "asset", fileName: "THIRD-PARTY-NOTICES.txt", source: notices });
    },
  };
}

/** The page's policy and the terminal document's, as `hae serve` sends them (crates/hae-protocol/src/page.rs). */
const POLICY =
  "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; font-src 'self'; " +
  "connect-src 'self' ws://127.0.0.1:4173; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; " +
  "require-trusted-types-for 'script'; frame-src 'self'";
const FRAME_POLICY =
  "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; font-src 'self'; connect-src 'none'; " +
  "base-uri 'none'; form-action 'none'; frame-ancestors 'self'; require-trusted-types-for 'script'";

/** `/terminal-frame` in `vite preview` (the e2e server), as `hae serve` answers it. */
function terminalFrame(): Plugin {
  return {
    name: "hae-terminal-frame",
    configurePreviewServer(server) {
      server.middlewares.use("/terminal-frame", (_request, response) => {
        response.setHeader("Content-Type", "text/html; charset=utf-8");
        response.setHeader("Content-Security-Policy", FRAME_POLICY);
        response.end(readFileSync(join(outDir, "terminal.html")));
      });
    },
  };
}

export default defineConfig({
  root,
  base: "/",
  // The page names its own build in Settings › About, as `hae --version` does.
  define: { __WEB_UI__: JSON.stringify(sourcesSha256().slice(0, 12)) },
  plugins: [react(), buildInfo(), licences(), terminalFrame()],
  resolve: {
    // micromark's browser entity decoder writes `innerHTML` on a detached element; the table-based one does not
    // (UI7b: no HTML sink outside react-dom in the bundle).
    alias: { "decode-named-character-reference": join(root, "node_modules/decode-named-character-reference/index.js") },
  },
  build: {
    chunkSizeWarningLimit: 1024,
    outDir,
    rollupOptions: { input: { index: join(root, "index.html"), terminal: join(root, "terminal.html") } },
    emptyOutDir: true,
    sourcemap: false,
    reportCompressedSize: false,
    modulePreload: { polyfill: false },
  },
  // `vite preview` (the e2e server) sends the CSP of UI.md §3.3 for its port, with `'self'` added to `connect-src`:
  // without it the browser blocks the page's own `POST /pair` (UI7b notes: UI4a's header needs the same).
  preview: {
    headers: { "Content-Security-Policy": POLICY },
  },
  test: {
    environment: "jsdom",
    include: ["tests/**/*.test.{ts,tsx}"],
  },
});
