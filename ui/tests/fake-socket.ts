// A WebSocket double wired to the mock wire: frames are delivered asynchronously, as a browser does.
import { createMockWire } from "../e2e/mock-wire";
import type { SocketFactory, SocketLike } from "../src/wire/client";

export class FakeSocket implements SocketLike {
  readyState = 0;
  sent: string[] = [];
  onopen: ((event: unknown) => void) | null = null;
  onmessage: ((event: { data: unknown }) => void) | null = null;
  onclose: ((event: { code?: number }) => void) | null = null;
  onerror: ((event: unknown) => void) | null = null;
  constructor(private readonly feed?: (text: string) => void) {
    queueMicrotask(() => {
      this.readyState = 1;
      this.onopen?.({});
    });
  }
  send(data: string) {
    this.sent.push(data);
    this.feed?.(data);
  }
  /** A frame from the server. */
  deliver(text: string) {
    queueMicrotask(() => this.onmessage?.({ data: text }));
  }
  close(code = 1000) {
    if (this.readyState === 3) return;
    this.readyState = 3;
    queueMicrotask(() => this.onclose?.({ code }));
  }
}

/** A socket factory talking to `mock`; `sockets` collects each socket opened. */
export function mockFactory(mock: ReturnType<typeof createMockWire>, sockets: FakeSocket[] = []): SocketFactory {
  return () => {
    let socket: FakeSocket;
    const feed = mock.connection(
      (text) => socket.deliver(text),
      (code) => socket.close(code),
    );
    socket = new FakeSocket(feed);
    sockets.push(socket);
    return socket;
  };
}
