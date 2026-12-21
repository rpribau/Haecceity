import { describe, expect, it } from "vitest";
import { createStore } from "../src/state/store";

describe("store", () => {
  it("applies updates at once and notifies once per frame", () => {
    const frames: (() => void)[] = [];
    const store = createStore({ n: 0 }, (run) => frames.push(run));
    let calls = 0;
    const off = store.subscribe(() => calls++);
    store.setState({ n: 1 });
    store.setState((s) => ({ n: s.n + 1 }));
    store.setState({ n: 3 });
    expect(store.getState().n).toBe(3);
    expect(frames).toHaveLength(1);
    frames.shift()?.();
    expect(calls).toBe(1);
    off();
    store.setState({ n: 4 });
    frames.shift()?.();
    expect(calls).toBe(1);
  });

  it("does not notify when the state is unchanged", () => {
    const frames: (() => void)[] = [];
    const store = createStore({ n: 0 }, (run) => frames.push(run));
    store.setState((s) => s);
    expect(frames).toHaveLength(0);
  });
});
