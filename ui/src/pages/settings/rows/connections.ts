// Settings › Connections (SETTINGS-UI.md §9.4). Owner of the words: ST6m (a server by hand, its sheet, the registry).
// The list (Connections.tsx) opens each server's sheet (tools/ServerSheet.tsx, the rows `mcp.<name>.*`); Add a server
// opens its three ways (tools/AddServer.tsx). The registry's address is not in this page yet (the audit's §4.1).
import type { SectionDef } from "../sections";

export const connections: SectionDef = {
  id: "connections",
  group: "Tools",
  title: "Connections",
  lede: "Servers that give the agent more tools.",
  rows: [
    { id: "servers", label: "Servers", meaning: "", block: "servers", covers: ["mcp.*"] },
    { id: "mcp-add", label: "Add a server", meaning: "From the registry, at an address, or a program on this computer." },
    {
      id: "mcp_catalog.enabled",
      label: "Look for servers in the registry",
      meaning: "Add a server › From the registry searches the public MCP Registry.",
      key: "mcp_catalog.enabled",
      covers: ["mcp_catalog.url"],
    },
  ],
};
