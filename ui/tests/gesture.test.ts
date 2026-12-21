// The page's trust rules (UI.md §4.2 rules 4-9) on an injected clock.
import { describe, expect, it } from "vitest";
import { KEY_ARRIVAL_MS, KeyArrival, pointerOk, SETTLE_MS, TrustGate, trustedOk } from "../src/dialogs/gesture";

function clock() {
  let t = 1000;
  return { now: () => t, advance: (ms: number) => (t += ms) };
}

describe("TrustGate", () => {
  it("opens only after the end was seen and the view was still for 300 ms", () => {
    const c = clock();
    const gate = new TrustGate(c.now);
    gate.reset();
    c.advance(SETTLE_MS * 10);
    expect(gate.ready()).toBe(false);
    expect(gate.reason()).toMatch(/Read to the end/);
    gate.sawEnd();
    expect(gate.ready()).toBe(true);
    gate.rendered(); // a new TrustState redraws the detail
    expect(gate.ready()).toBe(false);
    expect(gate.reason()).toMatch(/Available in 0.3 s/);
    c.advance(SETTLE_MS - 1);
    expect(gate.ready()).toBe(false);
    c.advance(1);
    expect(gate.ready()).toBe(true);
  });

  it("holds while the window is hidden or unfocused and waits again after focus returns", () => {
    const c = clock();
    const gate = new TrustGate(c.now);
    gate.reset();
    gate.sawEnd();
    c.advance(SETTLE_MS);
    gate.windowState(true, false);
    expect(gate.ready()).toBe(false);
    expect(gate.reason()).toMatch(/background/);
    c.advance(5000);
    gate.windowState(true, true);
    expect(gate.ready()).toBe(false);
    c.advance(SETTLE_MS);
    expect(gate.ready()).toBe(true);
    gate.windowState(false, true);
    expect(gate.ready()).toBe(false);
  });

  it("a new item starts closed again", () => {
    const c = clock();
    const gate = new TrustGate(c.now);
    gate.sawEnd();
    c.advance(SETTLE_MS);
    expect(gate.ready()).toBe(true);
    gate.reset();
    c.advance(SETTLE_MS);
    expect(gate.ready()).toBe(false);
  });
});

describe("KeyArrival", () => {
  const enter = { key: "Enter", repeat: false, isTrusted: true };
  it("Enter acts only when focus arrived by Tab or an arrow at least 250 ms before", () => {
    const c = clock();
    const k = new KeyArrival(c.now);
    const button = {};
    k.focused(button); // focus by code or pointer
    c.advance(KEY_ARRIVAL_MS * 2);
    expect(k.keyOk(button, enter)).toBe(false);
    k.key({ key: "Tab" });
    c.advance(10);
    k.focused(button);
    expect(k.keyOk(button, enter)).toBe(false);
    c.advance(KEY_ARRIVAL_MS);
    expect(k.keyOk(button, enter)).toBe(true);
    expect(k.keyOk(button, { ...enter, key: " " })).toBe(true);
    expect(k.keyOk(button, { ...enter, repeat: true })).toBe(false);
    expect(k.keyOk(button, { ...enter, isTrusted: false })).toBe(false);
    expect(k.keyOk(button, { ...enter, key: "a" })).toBe(false);
  });

  it("a focus long after the last Tab does not count", () => {
    const c = clock();
    const k = new KeyArrival(c.now);
    const button = {};
    k.key({ key: "ArrowRight" });
    c.advance(500);
    k.focused(button);
    c.advance(KEY_ARRIVAL_MS);
    expect(k.keyOk(button, enter)).toBe(false);
  });
});

describe("pointer and trusted activation", () => {
  const active = { isActive: true };
  it("a click acts only from a real pointer with the user's activation", () => {
    expect(pointerOk({ isTrusted: true, detail: 1 }, active)).toBe(true);
    expect(pointerOk({ isTrusted: false, detail: 1 }, active)).toBe(false); // element.click() from a script
    expect(pointerOk({ isTrusted: true, detail: 0 }, active)).toBe(false); // a click made from a key
    expect(pointerOk({ isTrusted: true, detail: 1 }, { isActive: false })).toBe(false);
  });

  it("buttons that grant nothing new take any trusted activation, never a script's", () => {
    expect(trustedOk({ isTrusted: true }, active)).toBe(true);
    expect(trustedOk({ isTrusted: false }, active)).toBe(false);
    expect(trustedOk({ isTrusted: true }, { isActive: false })).toBe(false);
  });
});
