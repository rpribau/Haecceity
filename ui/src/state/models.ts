// The one model list every chooser reads (UIB1): the composer's picker, the palette and Settings. A person reads a
// model's name (`Sonnet 5.5`) under its provider's heading, never `claude-subscription/sonnet`; the id stays what is
// sent, saved and typed. Favourites (`ui.favorite_models`, saved by the star through `/config set`) come first, then
// the models of the latest chats, then every provider's group in the server's order.
import type { ModelChoice, SessionSummary } from "../gen";
import { saveSetting, type SaveResult } from "../pages/settings/save";
import { visible } from "../text/visible";
import { app, toast } from "./app";

/** Provider ids a person knows by another spelling; any other id is shown as it is. */
const PROVIDER_NAMES: Record<string, string> = {
  nvidia: "NVIDIA",
  openrouter: "OpenRouter",
  openai: "OpenAI",
  anthropic: "Anthropic",
  "claude-subscription": "Claude subscription",
  google: "Google",
  groq: "Groq",
  deepseek: "DeepSeek",
  mistral: "Mistral",
  ollama: "Ollama",
  lmstudio: "LM Studio",
};

export const providerName = (provider: string): string => PROVIDER_NAMES[provider] ?? visible(provider);

/** The row a model id selects: its own id or one of its aliases. */
export const findModel = (models: ModelChoice[], id: string | undefined): ModelChoice | undefined =>
  id ? models.find((m) => m.id === id || m.aliases?.includes(id)) : undefined;

/** What a person reads for a row. */
export const modelName = (m: ModelChoice): string => visible(m.name ?? m.id);

/** What a person reads for a model id: its row's name, else the id as typed (a model the table lacks). */
export const nameOf = (models: ModelChoice[], id: string): string => {
  const m = findModel(models, id);
  return m ? modelName(m) : visible(id);
};

export const isFavorite = (favorites: string[], m: ModelChoice): boolean =>
  favorites.some((f) => f === m.id || m.aliases?.includes(f));

/** The models of the latest chats (newest first), at most `limit`: the "Recent" section. */
export function recentModels(models: ModelChoice[], sessions: SessionSummary[], limit = 3): ModelChoice[] {
  const out: ModelChoice[] = [];
  for (const s of [...sessions].sort((a, b) => b.updated_ms - a.updated_ms)) {
    const m = findModel(models, s.model);
    if (m && !out.includes(m)) out.push(m);
    if (out.length === limit) break;
  }
  return out;
}

export interface ModelSection {
  /** The heading: "Favourites", "Recent" or a provider's name. */
  title: string;
  models: ModelChoice[];
}

/** Does a row match a search: its name, id, aliases or provider (as id or as shown), every word somewhere. */
export function matches(m: ModelChoice, query: string): boolean {
  const hay = [m.name ?? "", m.id, ...(m.aliases ?? []), m.provider, providerName(m.provider)].join(" ").toLowerCase();
  return query.toLowerCase().split(/\s+/).filter(Boolean).every((w) => hay.includes(w));
}

/** The picker's sections. Without a query: Favourites (in starred order), Recent (not starred), then one group per
 * provider with every model. With one: the provider groups of the matches only, as Hermes's picker does. */
export function modelSections(models: ModelChoice[], favorites: string[], recent: ModelChoice[], query = ""): ModelSection[] {
  const q = query.trim();
  const shown = q ? models.filter((m) => matches(m, q)) : models;
  const out: ModelSection[] = [];
  if (!q) {
    const starred = favorites.map((f) => findModel(models, f)).filter((m, i, all): m is ModelChoice => !!m && all.indexOf(m) === i);
    if (starred.length) out.push({ title: "Favourites", models: starred });
    const latest = recent.filter((m) => !starred.includes(m));
    if (latest.length) out.push({ title: "Recent", models: latest });
  }
  // Not twice in one open list (Hermes's rule): a starred or recent model is only in its section.
  const listed = new Set(out.flatMap((s) => s.models));
  for (const m of shown) {
    if (listed.has(m)) continue;
    const title = providerName(m.provider);
    const group = out.find((s) => s.title === title && s.models[0]?.provider === m.provider);
    if (group) group.models.push(m);
    else out.push({ title, models: [m] });
  }
  return out;
}

/** Star or unstar a model: `/config set ui.favorite_models` on the person's own gesture; the list is updated when the
 * server wrote it, and the reason is shown when it did not. */
export async function toggleFavorite(m: ModelChoice, gesture: { isTrusted: boolean }): Promise<SaveResult> {
  const now = app.getState().favorites;
  const next = isFavorite(now, m) ? now.filter((f) => f !== m.id && !m.aliases?.includes(f)) : [...now, m.id];
  const result = await saveSetting("ui.favorite_models", next, gesture);
  if (result.saved) app.setState({ favorites: next });
  else toast(result.text);
  return result;
}
