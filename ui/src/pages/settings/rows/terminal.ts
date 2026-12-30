// Settings › Terminal (SETTINGS-UI.md §9.7): the terminal UI's look, for people who also use it. Owner of the words: ST6r.
import type { SectionDef } from "../sections";
import { Ascii } from "../terminal/Ascii";
import { InPage } from "../terminal/InPage";
import { KeysTable } from "../terminal/Keys";
import { Under } from "../Skills";

const NEXT = "Applies the next time the terminal UI starts.";

export const terminal: SectionDef = {
  id: "terminal",
  group: "More settings",
  title: "Terminal",
  lede: "How the terminal UI looks, for people who also use it.",
  rows: [
    { id: "tui.theme", label: "Theme", meaning: NEXT, key: "tui.theme", choices: { auto: "Automatic", dark: "Dark", light: "Light" } },
    { id: "tui.ascii", label: "Plain characters", meaning: `For terminals that draw boxes and symbols wrongly. ${NEXT}`, key: "tui.ascii", none: "Automatic", choices: { auto: "Automatic", always: "Always", never: "Never" }, control: Ascii },
    { id: "tui.motion", label: "Motion", meaning: NEXT, key: "tui.motion", choices: { full: "Full", reduced: "Reduced" } },
    { id: "tui.show_thinking", label: "Show the model's thinking open", meaning: NEXT, key: "tui.show_thinking" },
    { id: "tui.mouse", label: "The mouse wheel scrolls", meaning: NEXT, key: "tui.mouse" },
    { id: "tui.keybinds", label: "Keys", meaning: `Each action and its keys. ${NEXT}`, key: "tui.keybinds", control: Under, below: KeysTable, more: true },
    { id: "terminals-in-the-page", label: "Terminals in the page", meaning: "Not the terminal UI: a shell of your account under the chat.", control: InPage },
  ],
};
