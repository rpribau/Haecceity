// A minimal MCP server on stdio for the real-binary e2e: `initialize`, `tools/list` (one tool, `echo`), `tools/call`,
// `ping`. Newline-delimited JSON-RPC as the MCP stdio transport specifies. Run as `node e2e/mcp-fixture.ts` (Node
// strips the types; no dependency). `FIXTURE_FAIL=1` makes it exit at once (a failing server).
import { createInterface } from "node:readline";

if (process.env.FIXTURE_FAIL === "1") {
  process.stderr.write("fixture: told to fail\n");
  process.exit(3);
}

const send = (message: object) => process.stdout.write(`${JSON.stringify(message)}\n`);

createInterface({ input: process.stdin }).on("line", (line) => {
  let msg: { id?: number | string; method?: string; params?: Record<string, unknown> };
  try {
    msg = JSON.parse(line);
  } catch {
    return;
  }
  if (msg.id === undefined || !msg.method) return; // notifications and answers need no reply
  const reply = (result: object) => send({ jsonrpc: "2.0", id: msg.id, result });
  switch (msg.method) {
    case "initialize":
      reply({
        protocolVersion: (msg.params?.protocolVersion as string | undefined) ?? "2025-06-18",
        capabilities: { tools: {} },
        serverInfo: { name: "e2e-fixture", version: "1.0.0" },
      });
      break;
    case "tools/list":
      reply({
        tools: [
          {
            name: "echo",
            description: "Echo the text back.",
            inputSchema: { type: "object", properties: { text: { type: "string" } }, required: ["text"] },
          },
        ],
      });
      break;
    case "tools/call":
      reply({ content: [{ type: "text", text: `echo: ${String((msg.params?.arguments as { text?: string })?.text)}` }] });
      break;
    case "ping":
      reply({});
      break;
    default:
      send({ jsonrpc: "2.0", id: msg.id, error: { code: -32601, message: "method not found" } });
  }
});
