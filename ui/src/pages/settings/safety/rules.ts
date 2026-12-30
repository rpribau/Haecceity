// The person's permission rules as a list, and back into the form the settings keep them in (map-SETTINGS §3 N4):
// one word (`"ask"`), a word per tool, or a word per pattern per tool. The list is in the order the rules apply (the
// last one that matches wins), so a list the form cannot say in that order is refused, never written reordered.
import type { JsonValue } from "../../../gen";

export type Action = "allow" | "ask" | "deny";
export interface Rule {
  permission: string;
  pattern: string;
  action: Action;
}

const isAction = (v: unknown): v is Action => v === "allow" || v === "ask" || v === "deny";
const isObject = (v: unknown): v is Record<string, JsonValue> => typeof v === "object" && v !== null && !Array.isArray(v);

/** A name this page cannot keep in its place: a browser puts a whole number first among an object's names. */
export const numberName = (s: string) => /^(0|[1-9]\d{0,9})$/.test(s) && Number(s) < 4294967295;
/** A value the page cannot send back: a file or a variable named, or one the host hid. */
export const sealed = (s: string) => /\{(env|file):|\[hidden\]/.test(s);

/** The rules of a settings value, or null when this page does not edit it. */
export function readRules(value: JsonValue | undefined | null): Rule[] | null {
  if (value === undefined || value === null) return [];
  if (isAction(value)) return [{ permission: "*", pattern: "*", action: value }];
  if (!isObject(value)) return null;
  const out: Rule[] = [];
  for (const [permission, tool] of Object.entries(value)) {
    const patterns: [string, unknown][] = isObject(tool) ? Object.entries(tool) : [["*", tool]];
    for (const [pattern, action] of patterns) {
      if (!isAction(action) || [permission, pattern].some((s) => numberName(s) || sealed(s))) return null;
      out.push({ permission, pattern, action });
    }
  }
  return out;
}

/** The value that says `rules` in this order, in the form `was` had where it can; `undefined`: no rules, the key is
 * removed; null: the form cannot say it (a tool's rules apart, a rule twice). */
export function writeRules(rules: Rule[], was: JsonValue | undefined | null): JsonValue | undefined | null {
  if (!rules.length) return undefined;
  if (rules.some((r) => [r.permission, r.pattern].some((s) => numberName(s) || sealed(s)))) return null;
  const only = rules.length === 1 && rules[0]!.permission === "*" && rules[0]!.pattern === "*";
  if (only && typeof was === "string") return rules[0]!.action;
  const blocks: [string, Rule[]][] = [];
  for (const r of rules) {
    const last = blocks[blocks.length - 1];
    if (last?.[0] === r.permission) last[1].push(r);
    else if (blocks.some(([p]) => p === r.permission)) return null;
    else blocks.push([r.permission, [r]]);
  }
  if (blocks.some(([, list]) => new Set(list.map((r) => r.pattern)).size !== list.length)) return null;
  const before = isObject(was) ? was : {};
  // `fromEntries`: a tool or a pattern called `__proto__` is a name like any other.
  return Object.fromEntries(
    blocks.map(([permission, list]) => {
      const word = list.length === 1 && list[0]!.pattern === "*" && !(Object.hasOwn(before, permission) && isObject(before[permission]));
      return [permission, word ? list[0]!.action : Object.fromEntries(list.map((r) => [r.pattern, r.action]))];
    }),
  );
}

export const sameRule = (a: Rule, b: Rule) => a.permission === b.permission && a.pattern === b.pattern;

/** Whether two tool names can both match one call: the same, or one of them a wildcard. */
const overlap = (a: string, b: string) => a === b || /[*?]/.test(a) || /[*?]/.test(b);

export const LATER = "Another rule for this tool comes later. Move it first.";
export const NUMBER = "This page cannot keep a rule with only a number for a tool or a pattern in its place. Write it another way, such as with a * after it.";

/** `rules` with `rule` last. The same rule written before is shadowed by it, so it is taken away. The tool's other
 * rules move to the end with it, only when nothing they pass could match the same call and decide otherwise. */
export function addRule(rules: Rule[], rule: Rule): Rule[] | string {
  if ([rule.permission, rule.pattern].some(numberName)) return NUMBER;
  if ([rule.permission, rule.pattern].some(sealed)) return "A rule cannot name a file or a variable. Nothing was saved.";
  const kept = rules.filter((r) => !sameRule(r, rule));
  const first = kept.findIndex((r) => r.permission === rule.permission);
  if (first < 0) return [...kept, rule];
  const mine = kept.filter((r) => r.permission === rule.permission);
  const after = kept.slice(first).filter((r) => r.permission !== rule.permission);
  if (mine.some((m) => after.some((a) => overlap(m.permission, a.permission) && a.action !== m.action))) return LATER;
  return [...kept.slice(0, first), ...after, ...mine, rule];
}

/** The rule at `i` one place up or down. Past another tool's rules, its tool's rules go together: they stay in one
 * place in the settings. */
export function moveRule(rules: Rule[], i: number, by: -1 | 1): Rule[] {
  const j = i + by;
  const [a, b] = [rules[i], rules[j]];
  if (!a || !b) return rules;
  const out = [...rules];
  if (a.permission === b.permission) {
    out[i] = b;
    out[j] = a;
    return out;
  }
  const block = (at: number) => {
    let from = at;
    let to = at + 1;
    while (rules[from - 1]?.permission === rules[at]!.permission) from--;
    while (rules[to]?.permission === rules[at]!.permission) to++;
    return [from, to] as const;
  };
  const [first, second] = by < 0 ? [block(j), block(i)] : [block(i), block(j)];
  return [...rules.slice(0, first[0]), ...rules.slice(...second), ...rules.slice(...first), ...rules.slice(second[1])];
}

const TOOLS: Record<string, string> = { bash: "Run a command", edit: "Edit a file", read: "Read a file", webfetch: "Read a page", "*": "Any tool" };
/** The tools offered by name in "Add a rule". */
export const COMMON = ["bash", "edit", "read", "webfetch", "*"] as const;
export const toolWords = (permission: string) => TOOLS[permission] ?? permission;
export const DOES: Record<Action, string> = { allow: "Allow without asking", ask: "Ask first", deny: "Never allow" };
export const ruleWords = (r: Rule) => (r.pattern === "*" ? toolWords(r.permission) : `${toolWords(r.permission)}, ${r.pattern}`);
