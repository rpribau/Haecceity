// Code helpers › Hooks (map-SETTINGS §3 S, the mock's hookSheet()): the list, one hook's sheet and the form of a new
// one. A hook of the person's own layer runs with no further question, so the host's confirmation of its command is the
// deliberate act, and the form says so before Next. A project's or a plugin's hook is shown, never changed here.
import { useStore } from "../../../state/store";
import { absentRow, settingsData } from "../data";
import { EntryList, EntrySheet, NewEntry, type SheetRow } from "../entries";
import type { RowControlProps, RowDef } from "../sections";
import { closeSheet, openSheet, type SheetProps } from "../sheet";
import { NAME } from "../tools/servers";
import { entriesOf, notYours, own, useTyped, waits } from "./entries";
import { ReviewButton, TextField } from "./review";

const EVENTS: Record<string, string> = { session_start: "When a chat starts", pre_tool: "Before a tool", post_tool: "After a tool", turn_end: "At the end of a turn" };
const AROUND_TOOLS = ["pre_tool", "post_tool"];

const DEFS: Record<string, RowDef> = {
  event: { id: "hook-event", label: "When it runs", meaning: "", key: "hooks.*.event", choices: EVENTS },
  command: { id: "hook-command", label: "Command", meaning: "Runs on this computer, with no question.", key: "hooks.*.command" },
  tools: { id: "hook-tools", label: "Only around these tools", meaning: "Empty: every tool.", key: "hooks.*.tools", none: "Every tool", example: "bash" },
  enabled: { id: "hook-enabled", label: "Turned on", meaning: "", key: "hooks.*.enabled" },
  timeout_ms: { id: "hook-timeout", label: "Longest it may run", meaning: "", key: "hooks.*.timeout_ms", none: "60 s" },
};

export function Hooks({ blocked }: RowControlProps) {
  const data = useStore(settingsData, (s) => s);
  const entries = entriesOf(data, "hooks", "hook").map((h) => {
    const value = (field: string) => absentRow(data, "hooks", h.id, field)?.value;
    const event = String(value("event") ?? "");
    const off = value("enabled") === false ? " · turned off" : "";
    return {
      id: h.id,
      origin: h.origin,
      line: `${EVENTS[event] ?? event} · ${String(value("command") ?? "")}${off}.${notYours(h)}`,
      onOpen: own(h.origin) ? () => openSheet("code", (p: SheetProps) => <HookSheet id={h.id} {...p} />) : undefined,
      right: waits(h) ? <ReviewButton name={h.id} to={`hook:${h.id}`} /> : undefined,
    };
  });
  return <EntryList label="Hooks" entries={entries} empty="No hooks yet." add="Add a hook" onAdd={() => openSheet("code", NewHook)} blocked={blocked} />;
}

function HookSheet({ id, env, blocked }: SheetProps & { id: string }) {
  const data = useStore(settingsData, (s) => s);
  const row = (field: string): SheetRow => ({ def: DEFS[field]!, host: absentRow(data, "hooks", id, field) });
  const around = AROUND_TOOLS.includes(String(absentRow(data, "hooks", id, "event")?.value));
  return (
    <EntrySheet
      section="code"
      back="Code helpers"
      onBack={closeSheet}
      title={id}
      line="A command of yours, run at a moment of a chat."
      rows={[row("event"), row("command"), ...(around ? [row("tools")] : []), row("enabled")]}
      more={[row("timeout_ms")]}
      remove={{ map: "hooks", id }}
      env={env}
      blocked={blocked}
    />
  );
}

function NewHook({ env }: SheetProps) {
  const data = useStore(settingsData, (s) => s);
  const [name, setName] = useTyped("name", "");
  const [event, setEvent] = useTyped("event", "pre_tool");
  const [command, setCommand] = useTyped("command", "");
  const [tools, setTools] = useTyped("tools", "");
  const around = AROUND_TOOLS.includes(event);
  const ask = () => {
    if (!NAME.test(name)) return "Give it a name of up to 32 letters, digits, - and _.";
    if (entriesOf(data, "hooks", "hook").some((h) => h.id === name)) return "There is a hook with this name already.";
    if (!command.trim()) return "Type the command it runs.";
    const list = tools.split(",").map((t) => t.trim()).filter(Boolean);
    return { map: "hooks", id: name, value: { event, command: command.trim(), ...(around && list.length ? { tools: list } : {}) } };
  };
  return (
    <NewEntry section="code" back="Code helpers" onBack={closeSheet} title="Add a hook" ask={ask} onDone={closeSheet} env={env}>
      <TextField id="hook-name" label="Name" value={name} set={setName} placeholder="fmt" />
      <div className="st-field">
        <label htmlFor="hook-when">When it runs</label>
        <select id="hook-when" className="select" value={event} onChange={(e) => setEvent(e.target.value)}>
          {Object.entries(EVENTS).map(([v, w]) => (
            <option key={v} value={v}>
              {w}
            </option>
          ))}
        </select>
      </div>
      <TextField id="hook-command" label="Command" value={command} set={setCommand} placeholder="cargo fmt" />
      {around && (
        <TextField id="hook-tools" label="Only around these tools, separated by commas (empty: every tool)" value={tools} set={setTools} placeholder="edit, write" />
      )}
      <p className="fine2">A hook added here runs with no further question. Haecceity shows you the command before it saves it.</p>
    </NewEntry>
  );
}
