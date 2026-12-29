// The web front end's own commands (UI.md §6.6), carried out in the tab.
import { app, toast, type WebActions } from "../state/app";
import { note, openPop } from "../state/attach";
import { openPage } from "../state/dialogs";
import { slot } from "../state/store";
import { visible } from "../text/visible";
import { openSheet } from "../dialogs/ChatSheets";
import { addPage } from "./attach";
import { openPalette } from "./Palette";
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
      case "exit":
      case "quit":
        toast("Close the tab to leave; the session is saved and hae serve keeps running.");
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
      case "stop":
        if (slot.getState().busy) void controller.op({ type: "interrupt" });
        else toast("Nothing is running.");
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
