import { describe, expect, it } from "vitest";
import { createMockWire, MOCK_DEFAULTS } from "../e2e/mock-wire";
import { ClosedError, connect, MAX_MESSAGE_BYTES, RpcError, TOO_BIG, WireClient } from "../src/wire/client";
import { FakeSocket, mockFactory } from "./fake-socket";

describe("wire client", () => {
  it("refuses a message over the host's 4 MiB limit without sending it; the connection stays (UI.md §11 row 57)", async () => {
    const socket = new FakeSocket();
    const client = new WireClient(socket);
    const big = "é".repeat(MAX_MESSAGE_BYTES / 2); // 2 bytes each in UTF-8: over the limit, under it in UTF-16 units
    await expect(client.request("session/op", { op: { type: "user_input", text: big } })).rejects.toThrow(TOO_BIG);
    expect(socket.sent).toEqual([]);
    const ok = client.request("a");
    socket.deliver(JSON.stringify({ jsonrpc: "2.0", id: JSON.parse(socket.sent[0]!).id, result: "A" }));
    expect(await ok).toBe("A");
  });

  it("initializes with the token and the capabilities", async () => {
    const sockets: FakeSocket[] = [];
    const { client, info } = await connect("ws://x/ws", MOCK_DEFAULTS.token, mockFactory(createMockWire(), sockets));
    expect(info.project.name).toBe("my-project");
    const first = JSON.parse(sockets[0]!.sent[0]!);
    expect(first).toMatchObject({
      jsonrpc: "2.0",
      method: "initialize",
      params: { wire: 1, token: MOCK_DEFAULTS.token, capabilities: { interactive: true, trust_screen: true } },
    });
    expect(await client.request("session/list", {})).toEqual({ sessions: [] });
    await expect(client.request("nope")).rejects.toMatchObject({ code: -32601 });
  });

  it("a refused token is -32003 and the socket closes", async () => {
    const sockets: FakeSocket[] = [];
    const error = await connect("ws://x/ws", "wrong-token-0123456789", mockFactory(createMockWire(), sockets)).catch(
      (e) => e,
    );
    expect(error).toBeInstanceOf(RpcError);
    expect((error as RpcError).code).toBe(-32003);
    expect(sockets[0]!.readyState).toBe(3);
  });

  it("matches answers by id, counts seq per slot and drops replayed events", async () => {
    const socket = new FakeSocket();
    const client = new WireClient(socket);
    const a = client.request("a");
    const b = client.request("b");
    const ids = socket.sent.map((s) => JSON.parse(s).id);
    expect(new Set(ids).size).toBe(2);
    socket.deliver(JSON.stringify({ jsonrpc: "2.0", id: ids[1], result: "B" }));
    socket.deliver(JSON.stringify({ jsonrpc: "2.0", id: ids[0], result: "A" }));
    expect(await Promise.all([a, b])).toEqual(["A", "B"]);

    const seen: number[] = [];
    client.onNotification((n) => seen.push((n.params as { seq: number }).seq));
    const event = (seq: number) =>
      JSON.stringify({ jsonrpc: "2.0", method: "session/event", params: { slot: "s1", seq, event: { type: "x" } } });
    for (const seq of [1, 2, 2, 1, 3]) socket.deliver(event(seq));
    socket.deliver("not json");
    socket.deliver("[1]");
    await new Promise((r) => setTimeout(r, 0));
    expect(seen).toEqual([1, 2, 3]);
    expect(client.seq("s1")).toBe(3);
  });

  it("a close fails every pending request and later ones", async () => {
    const socket = new FakeSocket();
    const client = new WireClient(socket);
    const pending = client.request("a");
    let closed: ClosedError | null = null;
    client.onClose((e) => (closed = e));
    socket.close(1006);
    await expect(pending).rejects.toBeInstanceOf(ClosedError);
    await expect(client.request("b")).rejects.toBeInstanceOf(ClosedError);
    expect(closed).not.toBeNull();
  });
});
