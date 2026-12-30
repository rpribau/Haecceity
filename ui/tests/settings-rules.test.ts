// The person's rules as a list and back (map-SETTINGS §3 N4, F11): the value keeps the file's form and order, what it
// cannot say is refused, and adding or moving never changes what another rule decides unasked.
import { describe, expect, it } from "vitest";
import type { JsonValue } from "../src/gen";
import { addRule, LATER, moveRule, readRules, writeRules, type Action, type Rule } from "../src/pages/settings/safety/rules";

const r = (permission: string, pattern: string, action: Action): Rule => ({ permission, pattern, action });
/** `hae_config::wildcard_match`, without the trailing " *" form (no pattern here ends so). */
const match = (text: string, pattern: string) => new RegExp(`^${pattern.replace(/[.+^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*").replace(/\?/g, ".")}$`).test(text);
const decide = (rules: Rule[], tool: string, what: string) => [...rules].reverse().find((x) => match(tool, x.permission) && match(what, x.pattern))?.action;

/** A seeded generator: the same lists every run. */
let seed = 7;
const next = (n: number) => ((seed = (Math.imul(seed, 48271) >>> 0) % 2147483647) >>> 7) % n;
const pick = <T>(list: readonly T[]) => list[next(list.length)]!;
const TOOLS = ["bash", "edit", "read", "*", "git_*", "git_push", "__proto__", "constructor"] as const;
const PATTERNS = ["*", "a*", "abc", "b?", "x y"] as const;
const WHATS = ["abc", "ab", "bz", "x y", "q"];
const randomRule = () => r(pick(TOOLS), pick(PATTERNS), pick(["allow", "ask", "deny"] as const));

describe("the form in the settings", () => {
  it("one word, a word per tool, a word per pattern: read in order and written back the same", () => {
    for (const value of ["ask", { bash: "ask", edit: { "src/*": "allow", "*": "deny" }, read: { "*": "ask" } }] as JsonValue[]) {
      expect(writeRules(readRules(value)!, value)).toEqual(value);
      expect(JSON.stringify(writeRules(readRules(value)!, value))).toBe(JSON.stringify(value));
    }
    expect(readRules("deny")).toEqual([r("*", "*", "deny")]);
    expect(readRules(null)).toEqual([]);
    expect(writeRules([], "ask")).toBeUndefined();
    expect(writeRules([r("*", "*", "ask"), r("bash", "git *", "deny")], "ask")).toEqual({ "*": "ask", bash: { "git *": "deny" } });
    expect(writeRules([r("edit", "*", "ask")], {})).toEqual({ edit: "ask" });
  });

  it("what the page cannot say is not edited: a nested part, a hidden or named value, a name that is only a number", () => {
    for (const value of [["ask"], 3, { bash: ["ask"] }, { bash: { a: { b: "ask" } } }, { bash: "maybe" }, { bash: { "[hidden]": "ask" } }, { bash: { "{env:X}": "ask" } }, { bash: { "8080": "ask" } }, { "7": "ask" }]) {
      expect(readRules(value as JsonValue), JSON.stringify(value)).toBeNull();
    }
    expect(writeRules([r("bash", "8080", "ask")], {})).toBeNull();
    // A tool's rules apart, or the same rule twice, have no form.
    expect(writeRules([r("bash", "a", "ask"), r("edit", "*", "ask"), r("bash", "b", "ask")], {})).toBeNull();
    expect(writeRules([r("bash", "a", "ask"), r("bash", "a", "deny")], {})).toBeNull();
    const proto = writeRules([r("__proto__", "__proto__", "deny")], {})!;
    expect(readRules(JSON.parse(JSON.stringify(proto)) as JsonValue)).toEqual([r("__proto__", "__proto__", "deny")]);
  });

  it("adding puts the rule last, takes the tool's rules with it only when that decides nothing anew, else refuses", () => {
    const rules = [r("bash", "a*", "allow"), r("edit", "*", "deny")];
    expect(addRule(rules, r("bash", "abc", "deny"))).toEqual([r("edit", "*", "deny"), r("bash", "a*", "allow"), r("bash", "abc", "deny")]);
    expect(addRule([r("bash", "a*", "allow"), r("*", "*", "deny")], r("bash", "q", "ask"))).toBe(LATER);
    expect(addRule(rules, r("bash", "a*", "deny"))).toEqual([r("edit", "*", "deny"), r("bash", "a*", "deny")]);
    expect(addRule([], r("bash", "8080", "ask"))).toContain("only a number");
    expect(addRule([], r("bash", "{env:K}", "ask"))).toContain("file or a variable");
  });

  it("moving past another tool takes the tool's rules together", () => {
    const rules = [r("bash", "a", "ask"), r("bash", "b", "ask"), r("edit", "a", "ask"), r("edit", "b", "ask")];
    expect(moveRule(rules, 2, -1)).toEqual([rules[2], rules[3], rules[0], rules[1]]);
    expect(moveRule(rules, 1, 1)).toEqual([rules[2], rules[3], rules[0], rules[1]]);
    expect(moveRule(rules, 0, 1)).toEqual([rules[1], rules[0], rules[2], rules[3]]);
    expect(moveRule(rules, 0, -1)).toBe(rules);
  });

  it("property: after any adds, moves and removals, reading what was written gives the list on the screen", () => {
    let added = 0;
    let refused = 0;
    for (let run = 0; run < 400; run++) {
      let value: JsonValue = next(4) ? {} : "ask";
      for (let step = 0; step < 14; step++) {
        const rules: Rule[] = readRules(value)!;
        const op = next(5);
        let out: Rule[] = rules;
        if (op < 3) {
          const rule = randomRule();
          const got = addRule(rules, rule);
          if (typeof got === "string") {
            refused++;
            continue;
          }
          added++;
          out = got;
          // It decides what it says, and nothing it does not match changes.
          for (const tool of ["bash", "edit", "read", "git_push", "git_x", "__proto__", "constructor", "other"]) {
            for (const what of WHATS) {
              const now = decide(out, tool, what);
              expect(now, JSON.stringify([rules, rule, tool, what])).toBe(match(tool, rule.permission) && match(what, rule.pattern) ? rule.action : decide(rules, tool, what));
            }
          }
        } else if (op === 3 && rules.length) out = moveRule(rules, next(rules.length), next(2) ? 1 : -1);
        else if (rules.length) out = rules.filter((_, i) => i !== next(rules.length));
        const written = writeRules(out, value);
        expect(written, JSON.stringify([value, out])).not.toBeNull();
        value = written === undefined ? {} : (JSON.parse(JSON.stringify(written)) as JsonValue);
        expect(readRules(value)).toEqual(out);
      }
    }
    expect(added).toBeGreaterThan(1000);
    expect(refused).toBeGreaterThan(50);
  });
});
