// The model sheet's rules as plain functions (SETTINGS-UI.md §9.1, the approved mock's `modelSheet`): which providers
// are ready, which models of a provider Haecceity measured, which others the provider itself listed just now, and
// what a search keeps. Every id a provider sent is hostile text: the caller shows it through `visible`.
import type { ModelChoice, SettingRow, SetupModelsResult, SetupProvider } from "../../../gen";
import { findModel } from "../../../state/models";
import { refOf } from "../../setup/model";

/** The model a new chat starts on when no file names one (`hae_config::DEFAULT_MODEL`; a test reads it from there). */
export const BUILT_IN_MODEL = "nvidia/nemotron-3-ultra-550b-a55b";

/** The model for new chats: the host's value, else the built-in one (the host serves none for an unset `model`). */
export const modelForNewChats = (host: SettingRow | undefined): string => (typeof host?.value === "string" && host.value ? host.value : BUILT_IN_MODEL);

/** Ready: a key from any source, no key needed, or Claude Code found. A provider with no key yet comes after; a
 * Claude plan with no Claude Code here is not offered (the set-up says why). */
export function providerGroups(providers: SetupProvider[]): { ready: SetupProvider[]; noKey: SetupProvider[] } {
  const ready = providers.filter((p) => (p.cli != null ? p.cli === "found" : p.key !== "not_set"));
  const noKey = providers.filter((p) => p.cli == null && p.key === "not_set");
  return { ready, noKey };
}

/** One model in the sheet: its reference (what `model` saves), a name and what is known of it. */
export interface SheetModel {
  ref: string;
  name: string;
  /** The model's row in Haecceity's table, when it has one (window, thinking). */
  choice?: ModelChoice;
  measured: boolean;
}

const lastSegment = (id: string) => id.slice(id.lastIndexOf("/") + 1) || id;

/** Haecceity's own rows of a provider: its measured models (a model the person only named in their file is not). */
export function measuredOf(models: ModelChoice[], provider: string): SheetModel[] {
  return models.filter((m) => m.provider === provider && m.note !== "not in hae's table").map((m) => ({ ref: m.id, name: m.name ?? lastSegment(m.id), choice: m, measured: true }));
}

/** What the provider listed, as references, without the measured ones; the person's own named models of it first. */
export function offeredOf(models: ModelChoice[], provider: string, list: SetupModelsResult | null, ids: string[]): SheetModel[] {
  const measured = new Set(measuredOf(models, provider).map((m) => m.ref));
  const out: SheetModel[] = [];
  const add = (ref: string, choice?: ModelChoice) => {
    if (measured.has(ref) || out.some((m) => m.ref === ref)) return;
    out.push({ ref, name: choice?.name ?? lastSegment(ref), choice, measured: false });
  };
  for (const m of models) if (m.provider === provider && m.note === "not in hae's table") add(m.id, m);
  for (const id of list?.models ?? []) {
    const ref = refOf(provider, id, ids);
    const known = findModel(models, ref);
    if (known && measured.has(known.id)) continue;
    add(ref, known);
  }
  return out;
}

/** A search over name and reference, every word somewhere. */
export function matching(list: SheetModel[], query: string): SheetModel[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return words.length ? list.filter((m) => words.every((w) => `${m.name} ${m.ref}`.toLowerCase().includes(w))) : list;
}

/** A model id a person typed, as the host will check it (`well_formed`: no space, no control character, no `{`), so
 * a slip is said before anything is sent. The host decides. */
export function typedProblem(text: string): string | null {
  const t = text.trim();
  if (!t) return "Type the model's id first.";
  if (t.length > 200 || /[\s{}"\\]/.test(t) || [...t].some((c) => c.charCodeAt(0) < 32)) return "A model's id has no spaces, quotes or braces, and at most 200 characters.";
  return null;
}

/** "128k window": the size a person compares. */
export function windowWords(tokens: number): string {
  if (!tokens) return "";
  return tokens >= 1_000_000 ? `${+(tokens / 1_000_000).toFixed(1)}M window` : `${Math.round(tokens / 1000)}k window`;
}
