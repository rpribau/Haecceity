// Code helpers › Language servers (map-SETTINGS §3 S): the five built-in ones and yours, each with a switch, one
// server's sheet and the form of a new one. The wire does not serve the built-in ones, so the page keeps their names and
// endings (a test reads crates/hae-lsp/src/servers.rs); it does not say whether a program is on this computer, because
// it does not know. A project's or a plugin's server is shown, never changed here.
import type { SettingRow } from "../../../gen";
import { useStore } from "../../../state/store";
import { visible } from "../../../text/visible";
import { ProgramFields } from "../controls/program";
import { absentRow, settingsData, type SettingsData } from "../data";
import { EntrySheet, NewEntry, type SheetRow } from "../entries";
import { OriginChip, wordsFor } from "../Row";
import { change, notes } from "../save";
import type { RowControlProps, RowDef } from "../sections";
import { closeSheet, openSheet, type SheetProps, useDraft } from "../sheet";
import { NAME } from "../tools/servers";
import { entriesOf, notYours, own, useTyped, waits, type Held } from "./entries";
import { ReviewButton, TextField } from "./review";

export const BUILT_IN_SERVERS: [string, string[]][] = [
  ["rust-analyzer", ["rs"]],
  ["clangd", ["c", "h", "cc", "cpp", "cxx", "hpp", "hh"]],
  ["pyright", ["py", "pyi"]],
  ["typescript", ["ts", "tsx", "js", "jsx", "mjs", "cjs"]],
  ["gopls", ["go"]],
];
const builtIn = (id: string) => BUILT_IN_SERVERS.find(([name]) => name === id)?.[1];

const DEFS: Record<string, RowDef> = {
  enabled: { id: "lsp-enabled", label: "Turned on", meaning: "", key: "lsp.servers.*.enabled" },
  command: { id: "lsp-command", label: "Program", meaning: "Runs on this computer whenever a chat edits a file it reads.", key: "lsp.servers.*.command" },
  extensions: { id: "lsp-extensions", label: "File endings", meaning: "The files it checks.", key: "lsp.servers.*.extensions", example: "zig" },
  env: { id: "lsp-env", label: "Its variables", meaning: "", key: "lsp.servers.*.env" },
  initialization: { id: "lsp-init", label: "Its start options", meaning: "", key: "lsp.servers.*.initialization" },
};

/** The row of one field; a built-in server nobody changed is on and has its own endings. */
function field(data: SettingsData, id: string, name: string): SettingRow | undefined {
  const row = absentRow(data, "lsp.servers", id, name);
  const endings = builtIn(id);
  if (!row || !endings || row.h !== "absent") return row;
  if (name === "enabled") return { ...row, value: row.value ?? true, default: true };
  if (name === "extensions") return { ...row, value: row.value ?? endings, default: endings };
  return row;
}

const endingsOf = (data: SettingsData, id: string) => {
  const v = field(data, id, "extensions")?.value;
  return Array.isArray(v) ? v.map((x) => `.${String(x)}`).join(", ") : "";
};

export function LanguageServers({ env, blocked }: RowControlProps) {
  const data = useStore(settingsData, (s) => s);
  const said = useStore(notes, (n) => n);
  const held = entriesOf(data, "lsp.servers", "lsp");
  const all: Held[] = [
    ...BUILT_IN_SERVERS.map(([id]) => held.find((h) => h.id === id) ?? { id, origin: "default" as const }),
    ...held.filter((h) => !builtIn(h.id)),
  ];
  return (
    <>
      <ul className="ext-list" aria-label="Language servers">
        {all.map((h) => {
          const row = field(data, h.id, "enabled");
          const on = row?.value !== false;
          const mine = own(h.origin);
          const note = row && said[row.key];
          return (
            <li key={h.id}>
              <div>
                {mine ? (
                  <button type="button" className="st-link" onClick={() => openSheet("code", (p: SheetProps) => <ServerSheet id={h.id} {...p} />)}>
                    {visible(h.id)}
                  </button>
                ) : (
                  <b>{visible(h.id)}</b>
                )}{" "}
                {h.origin !== "default" && <OriginChip origin={h.origin} />}
                <p className="d">
                  {builtIn(h.id) ? "Built in" : "Added"} · {visible(endingsOf(data, h.id))}.{notYours(h)}
                </p>
                {note && (
                  <p className={note.kind === "saved" ? "save-note" : "save-note swarn"} role="status">
                    {visible(note.text)}
                  </p>
                )}
              </div>
              {waits(h) ? (
                <ReviewButton name={h.id} to={`lsp:${h.id}`} />
              ) : (
                mine &&
                row && (
                  <button
                    type="button"
                    role="switch"
                    className="switch"
                    aria-checked={on}
                    aria-label={`Use ${visible(h.id)}`}
                    disabled={!!blocked}
                    title={blocked ?? undefined}
                    onClick={(e) => void change([{ row, value: !on }], e.nativeEvent, { from: "code", words: wordsFor(env).words, label: () => h.id })}
                  >
                    <span />
                  </button>
                )
              )}
            </li>
          );
        })}
      </ul>
      <button type="button" className="btn btn-secondary btn-sm" disabled={!!blocked} title={blocked ?? undefined} onClick={() => openSheet("code", NewServer)}>
        Add a language server
      </button>
    </>
  );
}

function ServerSheet({ id, env, blocked }: SheetProps & { id: string }) {
  const data = useStore(settingsData, (s) => s);
  const row = (name: string): SheetRow => ({ def: DEFS[name]!, host: field(data, id, name) });
  // Shown only, and only when the file holds one.
  const set = (name: string) => {
    const v = field(data, id, name)?.value;
    return v !== null && v !== undefined && !(Array.isArray(v) && !v.length);
  };
  // Once Remove is pressed it stays passed, held or not: the sheet closes itself on that note.
  const [asked] = useDraft("remove", "");
  const held = data.host?.maps.find((m) => m.key === "lsp.servers")?.ids.includes(id) || asked;
  return (
    <EntrySheet
      section="code"
      back="Code helpers"
      onBack={closeSheet}
      title={id}
      line={builtIn(id) ? "A built-in language server. What you change here is used in place of its own." : "A language server you added."}
      rows={[row("enabled"), row("command"), row("extensions"), ...["env", "initialization"].filter(set).map(row)]}
      remove={held ? { map: "lsp.servers", id } : undefined}
      env={env}
      blocked={blocked}
    />
  );
}

function NewServer({ env }: SheetProps) {
  const data = useStore(settingsData, (s) => s);
  const [name, setName] = useTyped("name", "");
  const [program, setProgram] = useTyped("program", "");
  const [args, setArgs] = useTyped<string[]>("args", []);
  const [endings, setEndings] = useTyped("endings", "");
  const ask = () => {
    if (!NAME.test(name)) return "Give it a name of up to 32 letters, digits, - and _.";
    if (builtIn(name) || entriesOf(data, "lsp.servers", "lsp").some((h) => h.id === name)) return "There is a language server with this name already.";
    if (!program.trim()) return "Type the program's name, or where it is.";
    const list = endings.split(/[,\s]+/).map((x) => x.replace(/^\.+/, "")).filter(Boolean);
    if (!list.length) return "Type the file endings it checks, such as zig.";
    return { map: "lsp.servers", id: name, value: { command: [program.trim(), ...args.map((a) => a.trim()).filter(Boolean)], extensions: list } };
  };
  return (
    <NewEntry section="code" back="Code helpers" onBack={closeSheet} title="Add a language server" ask={ask} onDone={closeSheet} env={env}>
      <TextField id="lsp-name" label="Name" value={name} set={setName} placeholder="zls" />
      <ProgramFields id="lsp-program" label="Program" program={program} setProgram={setProgram} args={args} setArgs={setArgs} />
      <TextField id="lsp-endings" label="File endings, separated by commas" value={endings} set={setEndings} placeholder="zig" />
    </NewEntry>
  );
}
