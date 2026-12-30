// What a line typed in the composer does (UI.md §6.6): a plain prompt, a command of the web front end itself, or a
// command of the catalog sent as the engine expects (`Command` for engine ones, `RunCommand` for turn, custom and
// skill ones). Mirrors the TUI's `submit` (crates/hae-tui/src/app.rs).
import remarkGfm from "remark-gfm";
import remarkParse from "remark-parse";
import { unified } from "unified";
import type { CommandInfo, McpPrompt, McpStatus, Op, SubagentInfo } from "./gen";
import { GOES_BACK } from "./state/rewind";
import type { Block } from "./state/slot";

/** The TUI's front-end commands that the web front end carries out itself; `exit`/`quit` only say to close the tab. */
export const WEB_COMMANDS = ["agent", "compact", "copy", "exit", "quit", "model", "queue", "resume", "skills", "stop", "thinking", "trust", "mcp", "memory", "knowledge", "config", "team", "kanban", "attach", "snippet", "terminal"] as const;
/** The commands that, bare, open their place (Review, a Settings section, Knowledge, Settings, Team and its board, the
 * list of snippets). */
const PAGES: string[] = ["trust", "mcp", "skills", "memory", "knowledge", "config", "team", "kanban", "snippet"];
export type WebCommand = (typeof WEB_COMMANDS)[number] | "rewind" | "undo" | "redo" | "retry";

export type Action =
  | { kind: "prompt"; text: string; steer?: boolean }
  | { kind: "op"; op: Op; echo: boolean }
  | { kind: "web"; name: WebCommand; args: string }
  | { kind: "empty" };

/** `/name args` → [name, args]; `null` when the line is not a slash command. */
export function parseSlash(line: string): [string, string] | null {
  const text = line.trim();
  if (!text.startsWith("/") || text.startsWith("//")) return null;
  const body = text.slice(1);
  const at = body.search(/\s/);
  const name = at < 0 ? body : body.slice(0, at);
  if (!name) return null;
  return [name, at < 0 ? "" : body.slice(at).trim()];
}

export function findCommand(catalog: CommandInfo[], name: string): CommandInfo | undefined {
  return catalog.find((c) => c.name === name) ?? catalog.find((c) => c.aliases.includes(name));
}

/** What `line` does. */
export function classify(line: string, catalog: CommandInfo[]): Action {
  const text = line.trim();
  if (!text) return { kind: "empty" };
  const slash = parseSlash(text);
  if (!slash) return { kind: "prompt", text };
  const [name, args] = slash;
  const def = findCommand(catalog, name);
  const canonical = def?.name ?? name;
  // `/steer` and `/attach` are the page's where the host takes attachments (their rows are in the catalog only then).
  if (canonical === "steer" && def?.source === "builtin") return { kind: "prompt", text: args, steer: true };
  // Those that go back open a sheet, fill the editor or say one line (REWIND.md §7); never of an older host.
  if (GOES_BACK.includes(canonical) && def?.source === "builtin") return { kind: "web", name: canonical as WebCommand, args };
  // `/terminal` never goes to the engine (TERMINAL-PANE.md R2), whether or not this host offers one; a command the person
  // or the project made under the name is theirs.
  if (canonical === "terminal" && (!def || def.source === "builtin")) return { kind: "web", name: "terminal", args };
  // Bare `/trust`, `/mcp`, `/skills`, `/memory`, `/knowledge`, `/config`, `/team`, `/kanban`, `/snippet` open their place (UI-DESIGN-2 §5); with
  // arguments (`/mcp reconnect x`, `/memory approve 2`, `/config set …`) they are the engine's.
  if (PAGES.includes(canonical) && !args && def?.project !== true) return { kind: "web", name: canonical as WebCommand, args };
  if ((WEB_COMMANDS as readonly string[]).includes(canonical) && canonical !== "terminal" && def?.project !== true) {
    if (PAGES.includes(canonical)) return { kind: "op", op: { type: "command", name: canonical, args }, echo: true };
    return { kind: "web", name: canonical as WebCommand, args };
  }
  if (def?.run === "engine") return { kind: "op", op: { type: "command", name: def.name, args }, echo: true };
  return { kind: "op", op: { type: "run_command", name: canonical, arguments: args }, echo: true };
}

/** A command may be sent while a turn runs only when the catalog says `busy: now`. */
export function allowedWhileBusy(action: Action, catalog: CommandInfo[]): boolean {
  if (action.kind === "prompt" || action.kind === "empty") return true;
  const name = action.kind === "web" ? action.name : action.op.type === "command" ? action.op.name : action.op.type === "run_command" ? action.op.name : "";
  if (action.kind === "web" && ["stop", "queue", "exit", "quit", "attach", "terminal", ...GOES_BACK, ...PAGES].includes(name)) return true;
  return findCommand(catalog, name)?.busy === "now";
}

const pageCommand = (name: string, args: string, summary: string): CommandInfo => ({ name, aliases: [], summary, args, takes_args: args !== "", group: "session", run: "frontend", source: "builtin", project: false, busy: "now", hidden: false });
const ATTACH_COMMANDS = [pageCommand("attach", "[path or address]", "add to the next message"), pageCommand("steer", "<text>", "stop what is running and follow this now")];
const TERMINAL_COMMAND = pageCommand("terminal", "", "show or hide the terminals under the chat");
/** The host's catalog with the page's `/attach` and `/steer`, and `/terminal`, each where this host has what it takes: it
 * does not list them for a browser; a command a person or a project made under one of the names keeps it. */
export const withPageCommands = (catalog: CommandInfo[], has: { attach: boolean; terminal: boolean }): CommandInfo[] => {
  const mine = [...(has.attach ? ATTACH_COMMANDS : []), ...(has.terminal ? [TERMINAL_COMMAND] : [])].filter((p) => !catalog.some((c) => c.name === p.name && !c.hidden));
  return catalog.filter((c) => !mine.some((p) => p.name === c.name)).concat(mine);
};

/** A row of the `/` list; `server`: the MCP server whose prompt it is (0.3.2, MP1). */
export type SlashRow = CommandInfo & { server?: string };

/** The catalog with the prompts of the connected servers, as `/server:prompt`. A name the catalog has keeps it: the
 * engine offers none of those, but this list may be newer. */
export function withServerPrompts(catalog: CommandInfo[], offers: Record<string, McpPrompt[]>, mcp: Record<string, McpStatus>): SlashRow[] {
  const rows = Object.entries(offers).flatMap(([server, prompts]) =>
    mcp[server]?.type !== "connected"
      ? []
      : prompts.map((p): SlashRow => {
          const args = (p.args ?? []).map((a) => (a.required ? `<${a.name}>` : `[${a.name}]`)).join(" ");
          return { name: `${server}:${p.name}`, aliases: [], summary: p.summary ?? "", args, takes_args: args !== "", group: "session", run: "turn", source: "custom", project: false, busy: "wait", hidden: false, server };
        }),
  );
  return rows.length ? [...catalog, ...rows.filter((r) => !findCommand(catalog, r.name))] : catalog;
}

/** The popup's rows for what is typed (`/` and no space yet): built-ins, then yours, then the servers' prompts, then
 * the project's, then prompt snippets; by name. */
export function slashRows(catalog: SlashRow[], line: string): SlashRow[] {
  const m = /^\/(\S*)$/.exec(line);
  if (!m) return [];
  const typed = m[1]!.toLowerCase();
  const rank = (c: SlashRow) => (c.server ? 2 : c.project ? 3 : c.snippet ? 4 : c.source === "builtin" ? 0 : 1);
  return catalog
    .filter((c) => !c.hidden && (c.name.toLowerCase().startsWith(typed) || c.aliases.some((a) => a.toLowerCase().startsWith(typed))))
    .sort((a, b) => rank(a) - rank(b) || (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
}

/** Enter on a popup row (the TUI's rule): a typed built-in runs; a project row only completes (its text was chosen by
 * the repository: never run on one key, a second Enter sends it); an exact name runs; one taking arguments
 * completes, and so does a prompt snippet (its text may be the agent's); else it completes and runs. */
export function enterOnRow(row: CommandInfo, line: string, catalog: CommandInfo[]): { text: string; send: boolean } {
  const typed = line.slice(1);
  const builtin = findCommand(catalog, typed);
  if (builtin && builtin.source === "builtin" && !builtin.project) return { text: line, send: true };
  if (row.project) return { text: `/${row.name} `, send: false };
  if (typed === row.name) return { text: line, send: true };
  if (row.takes_args || row.snippet) return { text: `/${row.name} `, send: false };
  return { text: `/${row.name}`, send: true };
}

/** The `@` list (SA7a Q-C) for a draft that is only `@` and the start of a name: the subagents a person may name, those
 * of a file's name last (their `@name` is the file). Not the chat's own agent, nor a name `@` cannot carry. */
export function atRows(subagents: SubagentInfo[], draft: string, agent?: string): SubagentInfo[] {
  const typed = /^\s*@(\S*)$/.exec(draft)?.[1]?.toLowerCase();
  if (typed === undefined) return [];
  return subagents
    .filter((a) => a.name !== agent && !/\s/.test(a.name) && a.name.toLowerCase().startsWith(typed))
    .sort((a, b) => Number(a.file) - Number(b.file) || (a.name < b.name ? -1 : 1));
}

/** The subagent a draft names with `@name …` where a file has that name: the message refers to the file (§8.2). */
export function atFile(subagents: SubagentInfo[], draft: string): SubagentInfo | undefined {
  const name = /^\s*@(\S+)\s/.exec(draft)?.[1];
  return subagents.find((a) => a.file && a.name === name);
}

/** Text for the clipboard: without its control characters (but newline and tab) and bidi marks, and how many there were.
 * Model text must not carry an escape sequence or a false order into a paste. The same rule as `/copy` in the terminal. */
export function forCopy(source: string): { text: string; removed: number } {
  let removed = 0;
  const text = source.replace(/[\p{Cc}\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/gu, (c) => (c === "\n" || c === "\t" ? c : (removed++, "")));
  return { text, removed };
}

/** The answer of each turn, the newest first: the last text of the turn. A turn that runs has none yet. */
function answers(blocks: readonly Block[], busy: boolean): string[] {
  const out: string[] = [];
  let taken = busy;
  for (const b of [...blocks].reverse()) {
    if (b.kind === "user" && !b.command) taken = false;
    else if (b.kind === "assistant" && !taken && b.text.trim()) {
      out.push(b.text);
      taken = true;
    }
  }
  return out;
}

type MdNode = { type: string; value?: string; children?: MdNode[] };
const codeOf = (n: MdNode): string[] => (n.type === "code" ? [n.value ?? ""] : (n.children ?? []).flatMap(codeOf));

/** What `/copy <args>` copies (V0.3.2-PART-B.md §3.3), or why it copies nothing. */
export function toCopy(blocks: readonly Block[], busy: boolean, args: string): { what: string; source: string } | { why: string } {
  const code = args === "code";
  if (args && !code && !/^0*[1-9]\d*$/.test(args)) return { why: "usage: /copy [<n> | code]" };
  const all = answers(blocks, busy);
  const n = code ? 1 : Number(args || 1);
  const source = all[n - 1];
  if (source === undefined) return { why: all.length ? `this chat has ${all.length} ${all.length === 1 ? "answer" : "answers"}` : "there is no answer to copy yet" };
  if (!code) return { what: n === 1 ? "the last answer" : `answer ${n} from the end`, source };
  const last = codeOf(unified().use(remarkParse).use(remarkGfm).parse(source) as MdNode).at(-1);
  return last === undefined ? { why: "the last answer has no code block" } : { what: "the last code block of the last answer", source: last };
}
