// One model's settings (map-SETTINGS P1, the approved mock's `tuning()`): the list of the models some file changes
// (`models.<id>`), Choose a model (the model sheet, writing nothing), and a model's sheet: the ordinary rows of its
// fields, each saving by itself (a field no file holds yet adds the entry), thinking with the levels of the model, and
// Remove for an entry of the person's own. Every id and value from a file or a provider is shown through `visible`.
import { useRef, useState } from "react";
import type { SettingRow } from "../../../gen";
import { findModel, modelName, providerName } from "../../../state/models";
import { useStore } from "../../../state/store";
import { absentRow, hostRowOf, settingsData, type Origin, type SettingsData } from "../data";
import { EntryList, EntrySheet, type SheetRow } from "../entries";
import { MODEL_FIELDS } from "../rows/models";
import type { RowControlProps, RowDef } from "../sections";
import { closeSheet, openSheet, type SheetProps } from "../sheet";
import { valueWords } from "../words";
import { ModelSheet, Thinking } from "./ModelSheet";
import { levelsOf } from "./thinking";

/** Read when drawn: rows/models.ts names this file's list, so the two import each other. */
const defOf = (name: string) => [...MODEL_FIELDS.basic, ...MODEL_FIELDS.tune].find(([n]) => n === name)?.[1];

export const openModel = (id: string) => openSheet("models", (props) => <ModelTuning id={id} {...props} />);

const rowsOf = (data: SettingsData, id: string): SettingRow[] => (data.host?.rows ?? []).filter((r) => r.path[0] === "models" && r.path[1] === id);

/** A field some file holds (the host serves an empty map for `options` nobody set). */
const says = (r: SettingRow) => r.value !== null && !(typeof r.value === "object" && !Object.keys(r.value).length);

/** The models a file says something about, in the order the host serves them. */
function changedModels(data: SettingsData): string[] {
  return [...new Set((data.host?.rows ?? []).filter((r) => r.path[0] === "models" && says(r)).map((r) => r.path[1]!))];
}

/** What a model's entry changes, in one line. */
function lineOf(rows: SettingRow[], env: SheetProps["env"]): string {
  return rows
    .filter(says)
    .map((r) => {
      const def = defOf(r.path[2]!);
      return def ? `${def.label}: ${r.path[2] === "prompt_addendum" ? "added" : valueWords(r, r.value, def, env.models)}` : "Thinking changed";
    })
    .filter((x, i, all) => all.indexOf(x) === i)
    .join(" · ");
}

/** Under "One model's settings": the models changed, and Choose a model. */
export function ModelList({ env, blocked }: RowControlProps) {
  const data = useStore(settingsData, (s) => s);
  const [choosing, setChoosing] = useState(false);
  if (!data.host?.maps.some((m) => m.key === "models" && m.fields.length)) return null; // an older host
  const entries = changedModels(data).map((id) => {
    const rows = rowsOf(data, id);
    return { id, line: lineOf(rows, env), origin: rows.find(says)?.origin as Origin, onOpen: () => openModel(id) };
  });
  return (
    <div className="st-models">
      <EntryList label="Models you changed" entries={entries} empty="No model is changed." add="Choose a model" onAdd={() => setChoosing(true)} blocked={blocked} />
      {choosing && <ModelSheet host={hostRowOf(data, "model")} onClose={() => setChoosing(false)} onPick={openModel} />}
    </div>
  );
}

function ModelTuning({ id, env, blocked }: SheetProps & { id: string }) {
  const data = useStore(settingsData, (s) => s);
  const model = findModel(env.models, id);
  // Kept while the sheet is open: the component must stay the same one between redraws.
  const [thinking] = useState<RowDef>(() => ({ id: "tune-thinking", label: "Thinking", meaning: "How long it thinks before it answers. More thinking is slower and costs more.", control: (props: RowControlProps) => <Thinking {...props} model={id} /> }));
  const rows = (fields: [string, RowDef][]): SheetRow[] =>
    fields.flatMap(([name, def]) => {
      const host = absentRow(data, "models", id, name);
      return host ? [{ def, host }] : [];
    });
  const basic = rows(MODEL_FIELDS.basic);
  if (levelsOf(model).length) basic.push({ def: thinking, host: undefined });
  const measured = model && model.note !== "not in hae's table";
  const provider = model?.provider ?? id.slice(0, Math.max(id.indexOf("/"), 0));
  const line = `${provider ? `${providerName(provider)} · ` : ""}${measured ? "Measured with Haecceity. Change a number only if you know why." : "Haecceity has not measured it: it uses general settings for it."}`;
  // Once there, Remove stays until the sheet closes: EntrySheet closes it on the answer to its own Remove, and the
  // rows may be read again (the entry gone) before that answer is on screen.
  const mine = useRef(false);
  mine.current ||= rowsOf(data, id).some((r) => r.mine !== undefined && r.mine !== null);
  return <EntrySheet section="models" back="Models" onBack={closeSheet} title={model ? modelName(model) : id} line={line} rows={basic} more={rows(MODEL_FIELDS.tune)} remove={mine.current ? { map: "models", id } : undefined} env={env} blocked={blocked} />;
}
