// The web front end's own commands (UI.md §6.6), carried out in the tab.
import { forCopy, toCopy } from "../commands";
import { app, toast, type WebActions } from "../state/app";
import { note, openPop } from "../state/attach";
import { openPage } from "../state/dialogs";
import { slot } from "../state/store";
import { userInput } from "../state/slot";
import { terminals, toggle } from "../terminal/state";
import { W } from "../terminal/words";
import { inApp } from "../wire/app";
import { settingsGet } from "../wire/client";
import { visible } from "../text/visible";
import { openSheet } from "../dialogs/ChatSheets";
import { addPage } from "./attach";
import { openPalette } from "./Palette";
import { typed } from "./rewind";
import { showTeam } from "../pages/team/state";

export const webActions: WebActions = {
  run(name, args, controller) {
    switch (name) {
      case "agent":
        if (args) void controller.op({ type: "set_agent", name: args });
        else app.setState({ panel: "agent" });
        return true;
      case "attach":
        // An address is attached at once; anything else is what to look for.
        if (/^https?:\/\//.test(args)) void addPage(args).then((why) => why && note({ text: why }));
        else openPop({ kind: "find", only: "all", q: args });
        return true;
      case "compact":
        void controller.op(args ? { type: "compact_focus", focus: args } : { type: "compact" });
        return true;
      case "copy":
        copy(args);
        return true;
      case "exit":
      case "quit":
        toast(inApp ? "Close the window to leave; the chat is saved." : "Close the tab to leave; the session is saved and hae serve keeps running.");
        return true;
      case "model":
        if (args) void controller.op({ type: "set_model", model: args, thinking: null, reasoning_budget: null });
        else app.setState({ panel: "model" });
        return true;
      case "thinking":
        app.setState({ panel: "model" });
        return true;
      case "queue": {
        const queued = slot.getState().waiting;
        toast(queued.length ? `queued prompts (${queued.length}): ${queued.map((q) => visible(q.text).slice(0, 60)).join(" · ")}` : "no queued prompts");
        return true;
      }
      case "resume":
        if (args) void controller.op({ type: "load_session", id: args });
        else openPalette();
        return true;
      case "snippet":
        openSheet({ kind: "snippets" });
        return true;
      case "rewind":
      case "undo":
      case "redo":
      case "retry":
        return typed(name, args);
      case "stop":
        if (slot.getState().busy) void controller.op({ type: "interrupt" });
        else toast("Nothing is running.");
        return true;
      case "terminal":
        if (terminals.getState().info) void toggle();
        else void sayOff(controller);
        return true;
      case "trust":
      case "mcp":
      case "skills":
      case "memory":
      case "knowledge":
        // `/trust` + Enter is a person's action: the page may list (UI.md §4.2 rule 1). The 0.2 names land on their
        // places: trust → Review, mcp/skills/memory → their Settings section, knowledge → the map.
        openPage(name);
        return true;
      case "config":
        openPage("settings");
        return true;
      case "team":
      case "kanban":
        showTeam(name === "kanban" ? "board" : "map");
        openPage("team");
        return true;
      default:
        return false;
    }
  },
};

/** `/terminal` where this host offers none: one line in the chat and no dock (TERMINAL-PANE.md §17.18). The capability is
 * absent either way, so whether the person turned them off is asked. */
async function sayOff(controller: Parameters<WebActions["run"]>[2]): Promise<void> {
  const mine = app.getState().hostSettings ? await settingsGet(controller).catch(() => null) : null;
  const text = mine?.rows.some((r) => r.key === "terminal.enabled" && r.value === false) ? W.offByYou : W.off;
  say("terminal", "", text);
}

/** What a command of the page did: a reply under its line; a toast while a turn runs. */
function say(name: string, args: string, text: string, isError = false): void {
  if (slot.getState().busy) return toast(text, isError ? "error" : "info");
  slot.setState((s) => {
    const said = userInput(s, `/${name}${args && ` ${args}`}`, true);
    return { ...said, blocks: said.blocks.concat({ kind: "command", id: `b${said.next}`, name, format: "plain", text, isError }), next: said.next + 1 };
  });
}

/** `/copy`: the browser is asked inside the key's own event, or it refuses. */
function copy(args: string): void {
  const { blocks, busy } = slot.getState();
  const found = toCopy(blocks, busy, args);
  if ("why" in found) return say("copy", args, found.why, true);
  const { text, removed } = forCopy(found.source);
  const count = (n: number) => n.toLocaleString("en-US");
  const left = removed ? `; ${count(removed)} control ${removed === 1 ? "character" : "characters"} removed` : "";
  const refused = () => say("copy", args, "the browser did not allow it: use the Copy button", true);
  // A page that is neither https nor of this computer has no clipboard.
  if (!navigator.clipboard) return refused();
  navigator.clipboard.writeText(text).then(() => say("copy", args, `copied ${found.what} (${count([...text].length)} characters)${left}`), refused);
}
