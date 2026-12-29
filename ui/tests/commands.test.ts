import { describe, expect, it } from "vitest";
import { MOCK_COMMANDS } from "../e2e/mock-wire";
import { AGENTS } from "../e2e/subagent-fixtures";
import { allowedWhileBusy, atFile, atRows, classify, enterOnRow, forCopy, parseSlash, slashRows, toCopy } from "../src/commands";
import type { Block } from "../src/state/slot";

const catalog = MOCK_COMMANDS.concat({ ...MOCK_COMMANDS[0]!, name: "context", aliases: ["ctx"], run: "engine" });

describe("what a typed line does", () => {
  it("parses slash lines", () => {
    expect(parseSlash("/model  nvidia/x ")).toEqual(["model", "nvidia/x"]);
    expect(parseSlash("  /help")).toEqual(["help", ""]);
    expect(parseSlash("/")).toBeNull();
    expect(parseSlash("// not a command")).toBeNull();
    expect(parseSlash("hello /x")).toBeNull();
  });

  it("routes prompts, web, engine, turn and unknown commands", () => {
    expect(classify(" hi ", catalog)).toEqual({ kind: "prompt", text: "hi" });
    expect(classify("", catalog)).toEqual({ kind: "empty" });
    expect(classify("/model", catalog)).toEqual({ kind: "web", name: "model", args: "" });
    expect(classify("/stop", catalog)).toEqual({ kind: "web", name: "stop", args: "" });
    expect(classify("/status", catalog)).toEqual({ kind: "op", op: { type: "command", name: "status", args: "" }, echo: true });
    expect(classify("/ctx", catalog)).toEqual({ kind: "op", op: { type: "command", name: "context", args: "" }, echo: true });
    expect(classify("/review the parser", catalog)).toEqual({
      kind: "op",
      op: { type: "run_command", name: "review", arguments: "the parser" },
      echo: true,
    });
    expect(classify("/deploy", catalog)).toMatchObject({ op: { type: "run_command", name: "deploy" } });
    expect(classify("/unknown x", catalog)).toMatchObject({ op: { type: "run_command", name: "unknown", arguments: "x" } });
    expect(classify("/mcp reconnect docs", catalog)).toMatchObject({ op: { type: "command", name: "mcp", args: "reconnect docs" } });
    // Bare /config opens Settings; /config set is the engine's (S2), sent as typed.
    expect(classify("/config", catalog)).toEqual({ kind: "web", name: "config", args: "" });
    expect(classify("/config set lsp.enabled true", catalog)).toEqual({ kind: "op", op: { type: "command", name: "config", args: "set lsp.enabled true" }, echo: true });
  });

  it("lets only busy-now commands through while a turn runs", () => {
    expect(allowedWhileBusy(classify("a prompt", catalog), catalog)).toBe(true);
    expect(allowedWhileBusy(classify("/stop", catalog), catalog)).toBe(true);
    expect(allowedWhileBusy(classify("/status", catalog), catalog)).toBe(true);
    expect(allowedWhileBusy(classify("/review", catalog), catalog)).toBe(false);
    expect(allowedWhileBusy(classify("/model", catalog), catalog)).toBe(false);
  });
});

describe("the slash popup", () => {
  it("lists built-ins, then yours, then the project's, without hidden ones", () => {
    const names = slashRows(catalog, "/").map((c) => c.name);
    expect(names.indexOf("fmt")).toBeGreaterThan(names.indexOf("thinking"));
    expect(names.at(-1)).toBe("deploy");
    expect(names).not.toContain("queue");
    expect(slashRows(catalog, "/de").map((c) => c.name)).toEqual(["deploy"]);
    expect(slashRows(catalog, "/ct").map((c) => c.name)).toEqual(["context"]);
    expect(slashRows(catalog, "/model x")).toEqual([]);
    expect(slashRows(catalog, "hello")).toEqual([]);
  });

  it("never runs a project command on one key", () => {
    const deploy = catalog.find((c) => c.name === "deploy")!;
    expect(enterOnRow(deploy, "/de", catalog)).toEqual({ text: "/deploy ", send: false });
    expect(enterOnRow(deploy, "/deploy", catalog)).toEqual({ text: "/deploy ", send: false });
    // the second Enter: the popup is closed (a space follows), the line is sent as a command
    expect(slashRows(catalog, "/deploy ")).toEqual([]);
    const help = catalog.find((c) => c.name === "help")!;
    expect(enterOnRow(help, "/he", catalog)).toEqual({ text: "/help", send: true });
    const review = catalog.find((c) => c.name === "review")!;
    expect(enterOnRow(review, "/re", catalog)).toEqual({ text: "/review ", send: false });
    expect(enterOnRow(help, "/status", catalog)).toEqual({ text: "/status", send: true });
  });
});

describe("the @ list (SA7a Q-C)", () => {
  it("offers the subagents while only a name is typed, a file of that name last, never the chat's own agent", () => {
    const names = (draft: string, agent?: string) => atRows(AGENTS, draft, agent).map((a) => a.name);
    expect(names("@")).toEqual(["docs", "explore"]);
    expect(names("  @EX")).toEqual(["explore"]);
    expect(names("@", "docs")).toEqual(["explore"]);
    for (const draft of ["", "ex", "look @ex", "@explore ", "/task @ex", "@x"]) expect(names(draft)).toEqual([]);
    expect(atRows([{ ...AGENTS[0]!, file: true }, AGENTS[1]!], "@").map((a) => a.name)).toEqual(["explore", "docs"]);
    expect(atRows([{ ...AGENTS[0]!, name: "two words" }], "@")).toEqual([]);
  });

  it("knows when the named subagent is a file here", () => {
    const here = [{ ...AGENTS[1]!, file: true }];
    expect(atFile(here, "@explore which tests?")?.name).toBe("explore");
    expect(atFile(here, "@explore")).toBeUndefined(); // still the list
    expect(atFile(here, "look @explore x")).toBeUndefined();
    expect(atFile(AGENTS, "@explore which tests?")).toBeUndefined();
  });

  it("a typed @agent line is a plain prompt, and /task the engine's command: the page builds neither", () => {
    expect(classify("@explore where is it?", catalog)).toEqual({ kind: "prompt", text: "@explore where is it?" });
    expect(classify("/task @explore where is it?", catalog)).toEqual({ kind: "op", op: { type: "run_command", name: "task", arguments: "@explore where is it?" }, echo: true });
  });
});

describe("/copy", () => {
  let id = 0;
  const user = (text: string, command = false): Block => ({ kind: "user", id: `b${id++}`, text, ...(command && { command }) });
  const says = (text: string): Block => ({ kind: "assistant", id: `b${id++}`, text, reasoning: "", streaming: false });
  const second = "Run:\n\n```sh\ncargo a\n```\n\n- or\n\n  ```sh\n  cargo b\n  cargo c\n  ```\n";
  const chat = [user("one"), says("The **first** answer.\n"), user("two"), says("I look first."), says(""), says(second), user("/status", true)];

  it("copy_takes_the_nth_answer_from_the_end", () => {
    expect(toCopy(chat, false, "")).toEqual({ what: "the last answer", source: second });
    expect(toCopy(chat, false, "1")).toEqual({ what: "the last answer", source: second });
    // what it said between its steps is no answer
    expect(toCopy(chat, false, "2")).toEqual({ what: "answer 2 from the end", source: "The **first** answer.\n" });
    expect(toCopy(chat, false, "3")).toEqual({ why: "this chat has 2 answers" });
    expect(toCopy(chat, false, "code")).toEqual({ what: "the last code block of the last answer", source: "cargo b\ncargo c" });
    expect(toCopy(chat.slice(0, 2), false, "code")).toEqual({ why: "the last answer has no code block" });
    expect(toCopy([], false, "")).toEqual({ why: "there is no answer to copy yet" });
    for (const wrong of ["0", "it", "-1"]) expect(toCopy(chat, false, wrong)).toEqual({ why: "usage: /copy [<n> | code]" });
  });

  it("takes the last finished answer while a turn runs", () => {
    expect(toCopy([...chat, user("three"), says("Half an ans")], true, "")).toEqual({ what: "the last answer", source: second });
  });

  it("leaves out control characters and bidi marks, and counts them", () => {
    expect(forCopy("a\u001b]52;c;eA==\u0007b\n\tc\u202ed\u2066\u200f\u061c\u009b\u00e9")).toEqual({ text: "a]52;c;eA==b\n\tcd\u00e9", removed: 7 });
  });
});
