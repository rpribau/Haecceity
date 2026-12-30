// SETTINGS-UI.md §12, `[A18]` (package ST8a): a person who is not technical never has to open a file, read a setting's
// name in it or use a terminal to change a setting. This test reads every string the product may show (the page and
// every crate that ships) and fails on one that sends a person to a file, names a key of the settings file or, on the
// page and in the engine, names a terminal command. What may stay is in no-file-instructions.allow.ts, each entry with
// its reason; an entry nothing matches any more fails too, so the list only shrinks.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { ALLOWED } from "./no-file-instructions.allow";
import { crateStrings, REPO, rustStrings, tsStrings, uiStrings, type ProductString } from "./product-strings";

/** The dotted keys of the settings file, from the host's table; `*` is any one id (`{host}` in a format string). */
const table = readFileSync(join(REPO, "crates/hae-config/src/settings.rs"), "utf8");
const keys = [...table.slice(table.indexOf("pub const ROWS")).matchAll(/row\(\s*"([^"]+)"/g)].map((m) => m[1]!).filter((k) => k.includes("."));
const KEY = new RegExp(`(?<![\\w./-])(?:${keys.map((k) => k.split(".").map((s) => (s === "*" ? '(?:"[^"]+"|[^\\s.]+)' : s)).join("\\.")).join("|")})(?![\\w-])`);
/** A line of the file: one of its top names, then its value (`"web": {`). */
const LINE = new RegExp(`"(?:${[...new Set(keys.map((k) => k.split(".")[0]!))].join("|")})": ?(?:[{["]|true\\b|false\\b)`);

/** On every surface: a file to open, or a setting by its name in it. */
const FILE: [what: string, RegExp][] = [
  ["names a settings file", /\bhae\.jsonc?\b|\bmcp\.json\b/],
  ["sends to the config", /\b(?:your|own) config\b|\bconfig file\b/i],
  ["edit by hand", /\bby hand\b|\bedit (?:the file|the key|that file|it (?:in|there|yourself))\b|\bedit\b.*\byourself\b/i],
  ["change it in the file", /\b(?:add|change|changed|edit|named|put|remove|set|write)\b[^.;]*\b(?:in|to|from) (?:your|the) settings file\b/i],
  ["names a config key", KEY],
  ["shows a line of the file", LINE],
];
/** On the page and in the engine, whose words the page shows; a terminal's own surfaces may name its commands. */
const TERMINAL: [what: string, RegExp][] = [
  ["sends to a terminal", /\b(?:in|from) (?:a|the|your) terminal\b|\bterminal running\b/i],
  ["sets a variable", /\bexport [A-Z…{<]|\bwhere hae serve runs\b/],
  // `hae serve` as a thing ("Reconnecting to hae serve") is not an instruction ([A18]).
  ["names a command", /\bhae (?:commands|doctor|extensions|forge|key|knowledge|learn|mcp|models|run|setup|skills|team|trace|trust|web)\b|\b(?:re)?start hae serve\b|\brun hae serve\b/i],
];
const TERMINAL_SURFACE = /^crates\/(?:hae|hae-tui|hae-acp)\//;

/** What is wrong with a string: nothing for an identifier (no blank in it), which is no sentence. */
function problems({ file, text }: ProductString): string[] {
  if (!/\s/.test(text)) return [];
  return [...FILE, ...(TERMINAL_SURFACE.test(file) ? [] : TERMINAL)].filter(([, r]) => r.test(text)).map(([what]) => what);
}

const found = [...uiStrings(), ...crateStrings()].flatMap((s) => {
  const what = problems(s);
  return what.length ? [{ ...s, what: what.join(", ") }] : [];
});
/** A piece of the sentence, or the whole text when the entry is too short to tell one sentence from another. */
const matches = (piece: string, text: string) => (piece.length < 20 ? text === piece : text.includes(piece));
const allowed = ALLOWED.flatMap((a) => Object.entries(a.in).flatMap(([file, pieces]) => pieces.map((piece) => ({ file, piece }))));
const allows = (file: string, text: string) => allowed.some((a) => a.file === file && matches(a.piece, text));

describe("no sentence of the product sends a person to a file (SETTINGS-UI.md §12)", () => {
  it("reads the page, every crate and the table of keys", () => {
    const files = new Set([...uiStrings(), ...crateStrings()].map((s) => s.file));
    for (const f of ["ui/src/pages/team/words.ts", "ui/src/dialogs/FirstRun.tsx", "crates/hae/src/forge_cmd.rs", "crates/hae-core/src/run.rs", "crates/hae-web/src/registry.rs"]) expect(files, f).toContain(f);
    expect(keys.length).toBeGreaterThan(170);
  });

  it("no_new_file_instruction: name the place in the page instead, or add an entry with its reason", () => {
    expect(found.filter((f) => !allows(f.file, f.text)).map((f) => `${f.file}:${f.line} ${f.what}: ${f.text}`)).toEqual([]);
  });

  it("every allowed text is still in the product and still needs its entry, and every entry has a reason", () => {
    expect(allowed.filter((a) => !found.some((f) => f.file === a.file && matches(a.piece, f.text)))).toEqual([]);
    for (const a of ALLOWED) expect(a.why.length, a.why).toBeGreaterThan(40);
  });
});

describe("the scan sees what a person sees", () => {
  const page = (source: string) => tsStrings("ui/src/x.tsx", source).filter((s) => problems(s).length).map((s) => s.text);
  const crate = (source: string, file = "crates/hae-core/src/x.rs") => rustStrings(file, source).filter((s) => problems(s).length).map((s) => s.text);

  it("markup split by inline tags, attributes, templates and nested expressions", () => {
    expect(page("const a = <p>Set it <b>where</b> <code>hae serve</code> runs.</p>;")).toEqual(["Set it where hae serve runs."]);
    expect(page('const a = <button title="Fix it in your config">x</button>;')).toEqual(["Fix it in your config"]);
    expect(page("const a = `no key: export ${v} first`;")).toEqual(["no key: export … first"]);
    expect(page('const a = <p>{on ? "raise knowledge.max_nodes now" : null}</p>;')).toEqual(["raise knowledge.max_nodes now"]);
    expect(page('// edit it in your config\nconst a = { key: "web.log" }; const b = <p>Reconnecting to <code>hae serve</code></p>;')).toEqual([]);
  });

  it("Rust literals over several lines, raw ones, a host in a key; never comments or test code", () => {
    expect(crate('fn a() { bail!("set it in your \\\n      own config") }')).toEqual(["set it in your own config"]);
    expect(crate('fn a() { f(r#"say "x" in hae.jsonc"#) }')).toEqual(['say "x" in hae.jsonc']);
    expect(crate('fn a() { f("set forge.\\"{host}\\".ca_file to it") }')).toEqual(['set forge."{host}".ca_file to it']);
    expect(crate('// "in your config"\n/* "in your config" */ #[cfg(test)]\nmod tests { fn a() { f("in your config") } }\nfn b() { f(\'"\', "by hand, please") }')).toEqual(["by hand, please"]);
    expect(crate('#[cfg(all(test, unix))]\nmod t { const A: &str = "in your config"; }')).toEqual([]);
  });

  it("a line of the file, whatever its key", () => {
    expect(crate('fn a() { f("off: set \\"web\\": {\\"enabled\\": true}") }')).toEqual(['off: set "web": {"enabled": true}']);
  });

  it("a terminal's own surface may name a command, not a file", () => {
    expect(crate('fn a() { f("sign in: hae forge login x"); f("edit it in your config") }', "crates/hae/src/x.rs")).toEqual(["edit it in your config"]);
    expect(crate('fn a() { f("sign in: hae forge login x") }')).toEqual(["sign in: hae forge login x"]);
  });
});
