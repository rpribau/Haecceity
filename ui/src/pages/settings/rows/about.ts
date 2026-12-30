// Settings › About (notes/ABOUT.md): the mark and the version, the updates, the project's licence, the documentation.
// The licences of what Haecceity includes are not here (the owner's decision): docs/WEB-UI.md says where they are.
import type { SectionDef } from "../sections";

export const about: SectionDef = {
  id: "about",
  group: "This computer",
  title: "About",
  lede: "",
  rows: [
    { id: "version", label: "Version", meaning: "", block: "running" },
    { id: "updates", label: "Updates", meaning: "" },
    { id: "update.check", label: "Tell me when a new version is out", meaning: "Once a day Haecceity asks GitHub for the newest version. Nothing about you or your work is sent. It never updates by itself.", key: "update.check" },
    { id: "licence", label: "MIT licence", meaning: "Copyright (c) 2026 rpribau" }, // as `hae --version` prints it
    { id: "documentation", label: "Guides and reference", meaning: "At haecceity.rpribau.dev, in your browser." },
  ],
};
