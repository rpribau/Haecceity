// Settings › Agents and commands: the person's agents and commands (map-SETTINGS §4 P3, the approved mock's screens of
// the section and `agentSheet()`). Two lists, one sheet per entry (each row saves by itself) and two forms whose Next
// sends the whole entry as one change. A built-in agent opens as a sheet of changes to it. One made as a file, a
// project's or a plugin's is listed with why and not opened; a saved prompt snippet has its own place and is left out.
// Every name, line and text is the settings' or a project's: shown as text (`visible`).
import { useEffect, useState, type ReactNode } from "react";
import type { JsonValue, SettingKind, SettingRow } from "../../../gen";
import { openPage } from "../../../state/dialogs";
import { app } from "../../../state/app";
import { slot, useStore } from "../../../state/store";
import { visible } from "../../../text/visible";
import { Control, Fact, type ControlEnv, yours } from "../controls";
import { absentRow, blankRow, settingsData, type Origin, type SettingsData } from "../data";
import { EntryList, EntrySheet, NewEntry, type Entry, type SheetRow } from "../entries";
import { wordsFor } from "../Row";
import { AgentNames, CommandNames } from "../rowBlocks";
import { change, notes } from "../save";
import type { RowControlProps, RowDef } from "../sections";
import { sheetView, closeSheet, openSheet, useDraft, type SheetProps } from "../sheet";
import { NAME } from "../tools/servers";

/** The agents the program brings (`BUILTIN_AGENTS`; a test keeps the two in step), each in one line. */
export const BUILT_IN_AGENTS: Record<string, string> = {
  build: "Does the work. New chats start in it unless you choose another.",
  explore: "Searches the project for another agent. It only reads.",
  learn: "Proposes instructions for a project (/learn).",
  "hae-init": "Writes a project's AGENTS.md (/init).",
  "hae-review": "Reviews changes without touching them (/review).",
};
/** These three are only run by their own command: always hidden, whatever the settings say. */
const ALWAYS_HIDDEN = ["learn", "hae-init", "hae-review"];

type Kind = "agent" | "command";

interface Found {
  id: string;
  rows: SettingRow[];
  origin: Origin;
  /** The host's sentence for one made as a file (or a snippet). */
  why: string | null;
}

/** One entry of a map as the host served its rows. */
function entryOf(data: SettingsData, map: Kind, id: string): Found {
  const rows = (data.host?.rows ?? []).filter((r) => r.path[0] === map && r.path[1] === id);
  const origin = rows.some((r) => r.origin === "user") ? "user" : (rows.find((r) => r.origin !== "default")?.origin ?? "default");
  const why = rows.find((r) => r.class === "never" && /^(Made as a file|A saved prompt snippet)/.test(r.why ?? ""))?.why ?? null;
  return { id, rows, origin, why };
}

const idsOf = (data: SettingsData, map: Kind) => [...new Set((data.host?.rows ?? []).filter((r) => r.path[0] === map).map((r) => r.path[1]!))].sort();

const text = (e: Found, field: string): string => {
  const v = e.rows.find((r) => r.path[2] === field)?.value;
  return typeof v === "string" ? v : "";
};
const first = (s: string) => {
  const line = s.split("\n")[0]!;
  return line.length > 100 ? `${line.slice(0, 100)}…` : line;
};

/** Why an entry is not opened from here, or null. */
function closedWhy(e: Found): string | null {
  if (e.why) return e.why;
  switch (e.origin) {
    case "user":
    case "default":
      return null;
    case "project":
    case "imported":
      return "This project's. This page does not change it.";
    case "plugin":
      return "From a plugin. Turn the plugin off to remove it.";
    default:
      return "Set when Haecceity was started. This page does not change it.";
  }
}

/** The agents a chat can start in as the files are now: `agents/list` is what the server started with, so one added
 * or turned off since is taken from the settings rows. */
function startable(data: SettingsData, env: ControlEnv): ControlEnv {
  const names = new Set(env.agents.map((a) => a.name));
  for (const id of idsOf(data, "agent")) {
    const value = (field: string) => data.host?.rows.find((r) => r.key === `agent.${id}.${field}`)?.value;
    if (value("disable") === true || value("hidden") === true || value("mode") === "subagent") names.delete(id);
    else if (!(id in BUILT_IN_AGENTS) && id !== "plan") names.add(id);
  }
  return { ...env, agents: [...names].sort().map((name) => ({ name })) };
}

/** An agent's picker (How new chats work, a command's agent) over `startable`. */
export function AgentPick({ row, host, env, blocked, section }: RowControlProps) {
  const data = useStore(settingsData, (s) => s);
  if (!host) return null;
  if (host.class === "never") return <Fact row={host} def={row} env={env} />;
  return <Control row={host} def={row} env={startable(data, env)} blocked={blocked} onChange={(v, e) => void change([{ row: host, ...(v === undefined ? {} : { value: v }) }], e, { from: section, words: wordsFor(env).words, label: () => row.label })} onRefuse={(words) => refuse(host.key, words)} />;
}

const back = () => {
  closeSheet();
  // The list is drawn again: the focus goes to the section's heading, not to the page's top.
  requestAnimationFrame(() => document.getElementById("set-h")?.focus({ preventScroll: true }));
};

export function AgentList({ blocked, row }: RowControlProps) {
  const data = useStore(settingsData, (s) => s);
  if (!data.host) return <AgentNames />; // a host of before 0.3.2 has no rows to open
  const built = Object.keys(BUILT_IN_AGENTS);
  const ids = [...built, ...idsOf(data, "agent").filter((id) => !built.includes(id) && id !== "plan")];
  const open = (id: string) => openSheet("agents", (p) => <AgentSheet id={id} {...p} />);
  const entries: Entry[] = ids.map((id) => {
    const e = entryOf(data, "agent", id);
    const own = built.includes(id) ? undefined : text(e, "description") || first(text(e, "prompt")) || "No description.";
    // A built-in one is always open: what you save is yours and wins.
    const why = built.includes(id) && !e.why ? null : closedWhy(e);
    const off = e.rows.some((r) => r.path[2] === "disable" && r.value === true);
    const line = [off ? "Turned off." : "", built.includes(id) ? `Built in. ${BUILT_IN_AGENTS[id]}` : (own ?? ""), why ?? ""].filter(Boolean).join(" ");
    return { id, line, origin: e.origin, onOpen: why ? undefined : () => open(id) };
  });
  return (
    <div>
      <h3 className="sub3">Agents</h3>
      <p className="fine2">{row.meaning}</p>
      <EntryList label="Agents" entries={entries} empty="No agents." add="Add an agent" blocked={blocked} onAdd={() => openSheet("agents", (p) => <NewAgent {...p} />)} />
    </div>
  );
}

export function CommandList({ blocked }: RowControlProps) {
  const data = useStore(settingsData, (s) => s);
  const trust = useStore(slot, (s) => s.trust);
  if (!data.host) return <CommandNames />;
  const entries: Entry[] = idsOf(data, "command").flatMap((id) => {
    const e = entryOf(data, "command", id);
    if (e.why?.startsWith("A saved prompt snippet")) return [];
    const waits = trust.some((t) => t.item.kind === "command" && t.item.id === id && t.status === "pending");
    const why = closedWhy(e);
    const what = text(e, "description") || first(text(e, "template"));
    return [
      {
        id,
        line: [`/${id}`, what, waits ? "Waits in Review before it can be used." : (why ?? "")].filter(Boolean).join(" · "),
        origin: e.origin,
        onOpen: why ? undefined : () => openSheet("agents", (p) => <CommandSheet id={id} {...p} />),
        right: waits ? (
          <button type="button" className="btn btn-secondary btn-sm" onClick={() => openPage("review")}>
            Review
          </button>
        ) : undefined,
      },
    ];
  });
  return (
    <div>
      <h3 className="sub3">Your commands</h3>
      <EntryList label="Your commands" entries={entries} empty="No commands of yours yet." add="Add a command" blocked={blocked} onAdd={() => openSheet("agents", (p) => <NewCommand {...p} />)} />
    </div>
  );
}

export function HelpersIntro() {
  return (
    <div>
      <h3 className="sub3">Helpers</h3>
      <p className="fine2">A chat can hand a search or a part of the work to a helper. These limits keep helpers in check when nobody is watching: raising one asks first.</p>
    </div>
  );
}

/** `useDraft` for a field a person types in: the store tells React only at the next frame, which would lose letters
 * and the cursor, so the field has state of its own and the draft keeps a copy for after the confirmation. */
function useKept<T>(key: string, initial: T): [T, (value: T) => void] {
  const [kept, keep] = useDraft(key, initial);
  const [value, setValue] = useState(kept);
  return [value, (v) => (setValue(v), keep(v))];
}

const refuse = (key: string, words: string) => notes.setState((n) => ({ ...n, [key]: { kind: "refused", text: words } }));

/** A long text with its Save. What is typed is kept while the host's confirmation takes the sheet's place, so
 * Cancel loses nothing. */
function LongText({ section, row, host, env, blocked, required }: RowControlProps & { required?: string }) {
  const own = host && yours(host).value;
  const shown = typeof own === "string" ? own : "";
  const [kept, keep] = useKept<{ base: string; text: string } | null>(host?.key ?? row.id, null);
  if (!host) return null;
  if (host.class === "never") return <span className="sval">{visible(typeof host.value === "string" && host.value ? host.value : "None")}</span>;
  const typed = kept?.base === shown ? kept.text : shown;
  const save = (e: { isTrusted: boolean }) => {
    if (required && !typed.trim()) return refuse(host.key, required);
    void change([{ row: host, ...(typed === "" ? {} : { value: typed }) }], e, { from: section, words: wordsFor(env).words, label: () => row.label });
  };
  return (
    <div className="st-stack">
      <textarea className="field st-long" rows={6} maxLength={"max" in host.kind ? host.kind.max : undefined} value={typed} aria-label={row.label} disabled={!!blocked} title={blocked ?? undefined} onChange={(e) => keep({ base: shown, text: e.target.value })} />
      <button type="button" className="btn btn-secondary btn-sm" disabled={!!blocked || typed === shown} onClick={(e) => save(e.nativeEvent)}>
        Save
      </button>
    </div>
  );
}

const Prompt = (p: RowControlProps) => <LongText {...p} />;
const Template = (p: RowControlProps) => <LongText {...p} required="A command needs its text. Nothing was saved." />;

const fact = (words: string) => () => <span className="sval">{words}</span>;

const ownRules = (id: string) => () => (
  <button
    type="button"
    className="btn btn-secondary btn-sm"
    onClick={() => {
      // The sheet first: a late close of it would drop the draft the picker of Permissions reads.
      closeSheet();
      sheetView.setState({ draft: { "rules-agent": id } });
      openPage("settings", "permissions");
    }}
  >
    Open Permissions
  </button>
);

/** The rows of an agent's sheet; `built` names a built-in one, whose empty values are its own. */
function agentRows(id: string, built: boolean): { rows: RowDef[]; more: RowDef[] } {
  const own = (words: string) => (built ? "As built in" : words);
  const def = (field: string, label: string, rest: Partial<RowDef> = {}): RowDef => ({ id: `agent-${field}`, key: `agent.*.${field}`, label, meaning: "", ...rest });
  const fixed = (field: string, label: string, words: string): RowDef => ({ id: `agent-${field}`, label, meaning: "", control: fact(words) });
  return {
    rows: [
      def("description", "What the agent is for", { meaning: "Shown when you choose an agent; a model reads it to choose a helper.", none: own("None") }),
      built && id !== "build"
        ? fixed("mode", "Where the agent can be used", "As a helper")
        : def("mode", "Where the agent can be used", { choices: { primary: "In a chat", subagent: "As a helper", all: own("Both") }, none: built ? "As built in" : undefined }),
      def("model", "The agent's model", { none: "The chat's model" }),
      def("prompt", "The agent's instructions", { meaning: "In place of Haecceity's own, for this agent.", control: Prompt }),
      def("steps", "Most steps in one turn", { none: own("No limit of its own") }),
      def("enable_thinking", "Thinking", { none: own("The model's own") }),
      ALWAYS_HIDDEN.includes(id) ? fixed("hidden", "Hidden from the lists", "Always") : def("hidden", "Hidden from the lists"),
      ...(id === "build" ? [] : [def("disable", "Turned off")]),
      def("instructions", "Reads your instruction files", { meaning: "AGENTS.md and the other files every chat starts with.", none: own("Yes") }),
      { id: "agent-rules", label: "Its own rules", meaning: "Rules only this agent follows, besides yours.", control: ownRules(id) },
    ],
    more: [
      def("temperature", "Temperature", { meaning: "0 to 2.", none: own("The model's own") }),
      def("top_p", "Top P", { meaning: "0 to 1.", none: own("The model's own") }),
      def("parallel_tool_calls", "Several tools at once", { none: own("The model's own") }),
    ],
  };
}

const commandRows: RowDef[] = [
  { id: "command-template", key: "command.*.template", label: "The command's text", meaning: "Sent to the model when you run it. $ARGUMENTS is what you type after the name.", control: Template },
  { id: "command-description", key: "command.*.description", label: "What the command is for", meaning: "Shown in the list of commands.", none: "None" },
  { id: "command-agent", key: "command.*.agent", label: "The command's agent", meaning: "", none: "The chat's agent", control: AgentPick },
  { id: "command-model", key: "command.*.model", label: "The command's model", meaning: "", none: "The chat's model" },
];

/** A sheet's rows from the host's: the served one, else one made from the map's field (a built-in nobody changed). */
const sheetRows = (data: SettingsData, map: Kind, id: string, defs: RowDef[]): SheetRow[] => defs.map((def) => ({ def, host: def.key ? absentRow(data, map, id, def.key.split(".")[2]!) : undefined }));

function Gone({ title, what }: { title: string; what: string }) {
  return (
    <>
      <button type="button" className="btn btn-ghost btn-sm cat-back" onClick={back}>
        ‹ Agents and commands
      </button>
      <h2 id="set-h" tabIndex={-1}>
        {visible(title)}
      </h2>
      <p className="fine2">This {what} is no longer in your settings.</p>
    </>
  );
}

function AgentSheet({ id, env, blocked }: SheetProps & { id: string }) {
  const data = useStore(settingsData, (s) => s);
  const built = id in BUILT_IN_AGENTS;
  const e = entryOf(data, "agent", id);
  const asked = useStore(notes, (n) => n[`agent.${id}`]);
  if (!built && !e.rows.length && asked?.kind !== "saved") return <Gone title={id} what="agent" />;
  const { rows, more } = agentRows(id, built);
  return (
    <EntrySheet
      section="agents"
      back="Agents and commands"
      onBack={back}
      title={id}
      line={built ? "Built into Haecceity. What you change here is yours, in every project." : "Yours, in every project. Haecceity shows what changes before it saves."}
      rows={sheetRows(data, "agent", id, rows)}
      more={sheetRows(data, "agent", id, more)}
      remove={built ? undefined : { map: "agent", id }}
      env={env}
      blocked={blocked}
    />
  );
}

function CommandSheet({ id, env, blocked }: SheetProps & { id: string }) {
  const data = useStore(settingsData, (s) => s);
  const e = entryOf(data, "command", id);
  const asked = useStore(notes, (n) => n[`command.${id}`]);
  if (!e.rows.length && asked?.kind !== "saved") return <Gone title={`/${id}`} what="command" />;
  // A command without its text does nothing: no Reset on that row.
  const rows = sheetRows(data, "command", id, commandRows).map((r) => (r.def.id === "command-template" && r.host ? { ...r, host: { ...r.host, mine: undefined } } : r));
  return <EntrySheet section="agents" back="Agents and commands" onBack={back} title={`/${id}`} line="Yours, in every project. Haecceity shows what changes before it saves." rows={rows} remove={{ map: "command", id }} env={env} blocked={blocked} />;
}

// ── The two forms ──

function Field({ label, help, children }: { label: string; help?: string; children: ReactNode }) {
  return (
    <label className="st-field">
      <span>{label}</span>
      {children}
      {help && <span className="fine2">{help}</span>}
    </label>
  );
}

/** A choice of the form, drawn by the page's own control; it saves nothing. */
function Pick({ def, kind, value, set, env, blocked }: SheetProps & { def: RowDef; kind: SettingKind; value: string; set: (v: string) => void }) {
  const row = { ...blankRow(["new", def.id], def.key ?? def.id, kind), value };
  return (
    <div className="st-field">
      <span>{def.label}</span>
      <Control row={row} def={def} env={env} blocked={blocked} onChange={(v: JsonValue | undefined) => set(typeof v === "string" ? v : "")} onRefuse={() => {}} />
    </div>
  );
}

/** What is wrong with a new name, or null. */
function nameProblem(name: string, taken: string[]): string | null {
  if (!name) return "Give it a name.";
  if (!NAME.test(name)) return "A name is 1 to 32 letters, digits, - and _.";
  return taken.some((t) => t.toLowerCase() === name.toLowerCase()) ? `There is one named ${name} already.` : null;
}

/** Only what the person filled in. */
const filled = (o: Record<string, string>): JsonValue => Object.fromEntries(Object.entries(o).filter(([, v]) => v.trim() !== ""));

const MODEL: RowDef = { id: "new-model", label: "Its model", meaning: "", none: "The chat's model" };
const WHERE: RowDef = { id: "new-mode", label: "Where it can be used", meaning: "", choices: { primary: "In a chat", subagent: "As a helper", all: "Both" } };
const RUNS_IN: RowDef = { id: "new-agent", label: "Its agent", meaning: "", none: "The chat's agent" };

function NewAgent({ env, blocked }: SheetProps) {
  const data = useStore(settingsData, (s) => s);
  const [name, setName] = useKept("name", "");
  const [description, setDescription] = useKept("description", "");
  const [mode, setMode] = useKept("mode", "all");
  const [model, setModel] = useKept("model", "");
  const [prompt, setPrompt] = useKept("prompt", "");
  useEffect(() => document.getElementById("new-name")?.focus(), []);
  return (
    <NewEntry
      section="agents"
      back="Agents and commands"
      onBack={back}
      onDone={back}
      title="Add an agent"
      env={env}
      ask={() => {
        const id = name.trim();
        const problem = nameProblem(id, [...Object.keys(BUILT_IN_AGENTS), "plan", ...idsOf(data, "agent")]);
        return problem ?? { map: "agent", id, value: filled({ description, mode: mode === "all" ? "" : mode, model, prompt }) };
      }}
    >
      <Field label="Name" help="For example: reviewer.">
        <input id="new-name" className="field mono st-text" value={name} maxLength={32} spellCheck={false} autoComplete="off" onChange={(e) => setName(e.target.value)} />
      </Field>
      <Field label="What it is for" help="Shown when you choose an agent.">
        <input className="field st-text" value={description} maxLength={500} autoComplete="off" onChange={(e) => setDescription(e.target.value)} />
      </Field>
      <Field label="Its instructions" help="What it is told at the start of every chat.">
        <textarea className="field st-long" rows={6} maxLength={20000} value={prompt} onChange={(e) => setPrompt(e.target.value)} />
      </Field>
      <Pick def={WHERE} kind={{ kind: "choice", values: ["primary", "subagent", "all"] }} value={mode} set={setMode} env={env} blocked={blocked} />
      <Pick def={MODEL} kind={{ kind: "model", nullable: true }} value={model} set={setModel} env={env} blocked={blocked} />
    </NewEntry>
  );
}

function NewCommand({ env, blocked }: SheetProps) {
  const data = useStore(settingsData, (s) => s);
  const commands = useStore(app, (s) => s.commands);
  const [name, setName] = useKept("name", "");
  const [template, setTemplate] = useKept("template", "");
  const [description, setDescription] = useKept("description", "");
  const [agent, setAgent] = useKept("agent", "");
  const [model, setModel] = useKept("model", "");
  useEffect(() => document.getElementById("new-name")?.focus(), []);
  return (
    <NewEntry
      section="agents"
      back="Agents and commands"
      onBack={back}
      onDone={back}
      title="Add a command"
      env={env}
      ask={() => {
        const id = name.trim().replace(/^\//, "");
        const problem = nameProblem(id, [...commands.flatMap((c) => [c.name, ...c.aliases]), ...idsOf(data, "command")]);
        if (problem) return problem;
        if (!template.trim()) return "Type the command's text.";
        return { map: "command", id, value: filled({ template, description, agent, model }) };
      }}
    >
      <Field label="Name" help="Without the /. For example: ship.">
        <input id="new-name" className="field mono st-text" value={name} maxLength={33} spellCheck={false} autoComplete="off" onChange={(e) => setName(e.target.value)} />
      </Field>
      <Field label="Its text" help="Sent to the model when you run it. $ARGUMENTS is what you type after the name.">
        <textarea className="field st-long" rows={6} maxLength={20000} value={template} onChange={(e) => setTemplate(e.target.value)} />
      </Field>
      <Field label="What it is for" help="Shown in the list of commands.">
        <input className="field st-text" value={description} maxLength={500} autoComplete="off" onChange={(e) => setDescription(e.target.value)} />
      </Field>
      <Pick def={RUNS_IN} kind={{ kind: "agent" }} value={agent} set={setAgent} env={startable(data, env)} blocked={blocked} />
      <Pick def={MODEL} kind={{ kind: "model", nullable: true }} value={model} set={setModel} env={env} blocked={blocked} />
    </NewEntry>
  );
}
