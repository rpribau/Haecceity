// Asks and trust data: card kinds, options, the words for every refusal, the facts of an item (no env values).
import { describe, expect, it } from "vitest";
import { askKind, questionOptions, refusalText } from "../src/state/dialogs";
import { changedFields, commandLine, facts, quote } from "../src/state/trust";
import { RpcError } from "../src/wire/client";
import { bashAsk, planAsk, questionAsk, trustItems } from "../e2e/ask-fixtures";

describe("asks", () => {
  it("exit_plan is the plan card, ask_user the question card, the rest permission cards", () => {
    expect(askKind(planAsk)).toBe("plan");
    expect(askKind(questionAsk)).toBe("question");
    expect(askKind(bashAsk)).toBe("permission");
  });

  it("a question offers at most 4 string options", () => {
    expect(questionOptions({ ...questionAsk, metadata: { options: ["a", 2, "b", "c", "d", "e"] } })).toEqual(["a", "b", "c", "d"]);
    expect(questionOptions({ ...questionAsk, metadata: null })).toEqual([]);
  });

  it("every refusal the host sends has plain words", () => {
    expect(refusalText(new RpcError(-32014, "already answered", { resolved_by: { type: "once" } }))).toBe("Answered in another window.");
    for (const [reason, words] of [
      ["not_paired", /not paired/],
      ["no_trust_capability", /cannot decide trust/],
      ["trust_list_required", /trust list was not loaded/],
      ["too_soon", /too soon/],
      ["stale_hash", /changed while you were looking/],
    ] as const) {
      expect(refusalText(new RpcError(-32020, "refused", { reason }))).toMatch(words);
    }
    expect(refusalText(new RpcError(-32009, "no", { reason: "not_entitled" }))).toMatch(/another client/);
    expect(refusalText(new RpcError(-32008, "yolo"))).toMatch(/--yolo/);
  });
});

describe("trust facts", () => {
  // T44-003, owner's decision 2026-12-19 (was "show the command and the env names, never an env value"): a literal
  // value is shown as the TUI shows it; a value read from the environment stays `{env:NAME}` as the host sends it.
  it("show the command and every env value: literals as written, the environment's as {env:NAME}", () => {
    const rows = facts(trustItems[0]!);
    const text = rows.map(([t, v]) => `${t}: ${v}`).join("\n");
    expect(text).toContain("command: npx -y @acme/docs-mcp@latest");
    expect(text).toContain("env: DOCS_TOKEN={env:DOCS_TOKEN}\nenv: SECRET_LITERAL=s3cr3t-value-never-shown");
    const remote = facts(trustItems[2]!).map(([t, v]) => `${t}: ${v}`).join("\n");
    expect(remote).toContain("headers: Authorization (values not shown)");
  });

  it("quote arguments as a shell reads them, name what changed", () => {
    expect(quote("plain-arg")).toBe("plain-arg");
    expect(quote("it's")).toBe(`'it'\\''s'`);
    expect(commandLine(trustItems[1]!.item)).toBe("sh fmt.sh <script>");
    const a = trustItems[1]!.item;
    expect(changedFields(a, { ...a, command: "sh other.sh" } as typeof a)).toEqual(["command"]);
  });
});
