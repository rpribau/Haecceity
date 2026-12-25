// Settings › About. ST5.
import type { SectionDef } from "../sections";

export const about: SectionDef = {
  id: "about",
  group: "This computer",
  title: "About",
  lede: "The version and the licences.",
  rows: [
    { id: "version", label: "Haecceity", meaning: "Web UI alpha." },
    { id: "doctor", label: "Check the setup", meaning: "Keys, providers, servers, the store and your settings.", block: "doctor" },
    { id: "licences", label: "Licences", meaning: "Haecceity is MIT. Inter is SIL OFL 1.1. The third-party licences of the page and the binary." },
    { id: "docs", label: "Documentation", meaning: "https://github.com/rpribau/Haecceity/blob/main/docs/WEB-UI.md · https://github.com/rpribau/Haecceity/blob/main/docs/PROVIDERS.md · https://github.com/rpribau/Haecceity/blob/main/docs/MCP.md · https://github.com/rpribau/Haecceity/blob/main/docs/KNOWLEDGE.md" },
  ],
};
