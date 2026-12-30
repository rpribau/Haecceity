// Settings › Server and data (SETTINGS-UI.md §9.7, §12): facts of the process, no instruction. ST5.
import { inApp } from "../../../wire/app";
import type { SectionDef } from "../sections";

const inBrowser: SectionDef["rows"] = [
  { id: "address", label: "Address", meaning: "On this computer only; any other host or origin is refused.", pageOrigin: "command_line" },
  { id: "pairing", label: "Paired browsers", meaning: "A restart of Haecceity ends every pairing." },
];

export const server: SectionDef = {
  id: "server",
  group: "More settings",
  title: "Server and data",
  lede: "Where Haecceity runs and what it keeps.",
  rows: [
    ...(inApp ? [] : inBrowser), // the app has no address and nothing to pair
    { id: "export", label: "Export this chat", meaning: "Writes the transcript inside the project; never a key.", block: "export" },
    { id: "doctor", label: "Check the setup", meaning: "Keys, providers, servers, the store and your settings.", block: "doctor" },
  ],
};
