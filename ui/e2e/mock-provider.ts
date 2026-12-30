// A scripted OpenAI-compatible provider for the real-binary e2e (UI.md §9.1): `POST /chat/completions` answers the
// next scripted reply as SSE, the same shapes as the Rust `MockNvidia` (crates/hae/tests/common/mod.rs), so
// `hae serve` runs with no key and no network. Runs inside the Playwright worker; every request body is kept so
// a test can check what the model was sent. A `stall` reply streams its chunks and then holds the response open
// until `release()` (or until hae closes it on Stop).
import { createServer, type IncomingMessage, type Server, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";

export type Reply =
  | { kind: "sse"; chunks: string[] }
  | { kind: "stall"; chunks: string[] }
  | { kind: "status"; status: number; body: string };

const chunk = (delta: object, finish: string | null = null) =>
  JSON.stringify({ choices: [{ index: 0, delta, finish_reason: finish }] });

/** An answer streamed in `parts`. */
export function answer(...parts: string[]): Reply {
  return { kind: "sse", chunks: [...parts.map((p) => chunk({ content: p })), chunk({}, "stop")] };
}

/** Reasoning, then the answer. */
export function thought(reasoning: string, text: string): Reply {
  return { kind: "sse", chunks: [chunk({ reasoning_content: reasoning }), chunk({ content: text }), chunk({}, "stop")] };
}

/** One response with these tool calls. */
export function calls(...list: [id: string, name: string, args: object][]): Reply {
  const deltas = list.map(([id, name, args], index) =>
    chunk({ tool_calls: [{ index, id, type: "function", function: { name, arguments: JSON.stringify(args) } }] }),
  );
  return { kind: "sse", chunks: [...deltas, chunk({}, "tool_calls")] };
}

/** These parts, then the stream stays open (a long turn) until `release()`. */
export function stall(...parts: string[]): Reply {
  return { kind: "stall", chunks: parts.map((p) => chunk({ content: p })) };
}

export function status(code: number, body = '{"message":"mock"}'): Reply {
  return { kind: "status", status: code, body };
}

export class MockProvider {
  private readonly server: Server;
  private readonly replies: Reply[] = [];
  private readonly open = new Set<ServerResponse>();
  /** What `GET /models` lists (ST6a: the model sheet's live list). */
  readonly models: string[] = ["nvidia/nemotron-3-ultra-550b-a55b"];
  /** Every chat request body, in order. */
  readonly requests: Record<string, unknown>[] = [];
  private waiters: (() => void)[] = [];

  private constructor(server: Server) {
    this.server = server;
  }

  static async start(): Promise<MockProvider> {
    const server = createServer();
    const mock = new MockProvider(server);
    server.on("request", (req, res) => void mock.handle(req, res));
    await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
    return mock;
  }

  get url(): string {
    return `http://127.0.0.1:${(this.server.address() as AddressInfo).port}`;
  }

  push(...replies: Reply[]): void {
    this.replies.push(...replies);
  }

  /** Resolves when `n` chat requests have arrived (no sleeps: tests wait on this). */
  async requested(n: number): Promise<void> {
    while (this.requests.length < n) await new Promise<void>((resolve) => this.waiters.push(resolve));
  }

  /** Ends every stalled response cleanly. */
  release(): void {
    for (const res of this.open) {
      res.end(`data: ${chunk({}, "stop")}\n\ndata: [DONE]\n\n`);
    }
    this.open.clear();
  }

  async stop(): Promise<void> {
    for (const res of this.open) res.destroy();
    this.open.clear();
    this.server.closeAllConnections();
    await new Promise<void>((resolve) => this.server.close(() => resolve()));
  }

  private async handle(req: IncomingMessage, res: ServerResponse): Promise<void> {
    const parts: Buffer[] = [];
    for await (const part of req) parts.push(part as Buffer);
    const body = Buffer.concat(parts).toString("utf8");
    if (req.method === "GET" && req.url?.startsWith("/models")) {
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify({ data: this.models.map((id) => ({ id })) }));
      return;
    }
    if (req.method !== "POST" || !req.url?.startsWith("/chat/completions")) {
      res.writeHead(404, { "content-type": "application/json" });
      res.end('{"message":"not found"}');
      return;
    }
    this.requests.push(JSON.parse(body || "null") as Record<string, unknown>);
    const waiters = this.waiters;
    this.waiters = [];
    for (const w of waiters) w();
    const reply = this.replies.shift() ?? status(400, '{"message":"mock script exhausted"}');
    if (reply.kind === "status") {
      res.writeHead(reply.status, { "content-type": "application/json" });
      res.end(reply.body);
      return;
    }
    res.writeHead(200, { "content-type": "text/event-stream" });
    for (const c of reply.chunks) res.write(`data: ${c}\n\n`);
    if (reply.kind === "sse") {
      res.end("data: [DONE]\n\n");
      return;
    }
    this.open.add(res);
    res.on("close", () => this.open.delete(res));
  }
}
