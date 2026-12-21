// The page's side of the trust rules (UI.md §4.2, TRUST-WITHOUT-CODE §8.6). The host is the gate (paired connection,
// `trust/list` first, 300 ms, the hash it served); these rules make the page send a decision only after a person saw
// the item and acted on it. Unit-tested with an injected clock (tests/gesture.test.ts).

/** Rule 5: approve buttons wait this long after the detail's last render (and after the window regains focus). */
export const SETTLE_MS = 300;
/** Rule 9: Enter or Space on an approve button acts only this long after focus arrived there by Tab or an arrow. */
export const KEY_ARRIVAL_MS = 250;
/** A focus this soon after a Tab or arrow key counts as arriving by that key. */
const NAV_WINDOW_MS = 100;

export type Now = () => number;
const realNow: Now = () => performance.now();

interface Activation {
  isActive: boolean;
}

/** The browser's user activation (`navigator.userActivation`); absent in older engines, which then rely on `isTrusted`. */
function activation(): Activation | undefined {
  return (globalThis.navigator as Navigator & { userActivation?: Activation } | undefined)?.userActivation;
}

/** Rule 8 for a click: from a real pointer (`isTrusted`, `detail > 0`: a click synthesised from a key has detail 0
 * and is handled by `KeyArrival` instead) with the page's user activation live. `element.click()` is never trusted. */
export function pointerOk(event: { isTrusted: boolean; detail: number }, act: Activation | undefined = activation()): boolean {
  return event.isTrusted && event.detail > 0 && (act?.isActive ?? true);
}

/** Rule 8 for buttons that grant nothing new or are ordinary asks (Reject, Keep, permission cards): any trusted
 * activation, pointer or keyboard, never a script's `click()`. */
export function trustedOk(event: { isTrusted: boolean }, act: Activation | undefined = activation()): boolean {
  return event.isTrusted && (act?.isActive ?? true);
}

/** Rules 4-6: the detail was drawn to its end, has been still for `SETTLE_MS`, and the window is visible and focused. */
export class TrustGate {
  private renderedAt = Number.NEGATIVE_INFINITY;
  private endSeen = false;
  private visible = true;
  private focused = true;

  constructor(private readonly now: Now = realNow) {}

  /** A new item opened: nothing seen yet. */
  reset(): void {
    this.endSeen = false;
    this.renderedAt = this.now();
  }

  /** The detail rendered (again): the wait restarts (rule 5). */
  rendered(): void {
    this.renderedAt = this.now();
  }

  /** The "End of details" marker was on screen (rule 4). */
  sawEnd(): void {
    this.endSeen = true;
  }

  /** The window's state (rule 6); regaining visibility and focus restarts the wait. */
  windowState(visible: boolean, focused: boolean): void {
    if (visible && focused && !(this.visible && this.focused)) this.renderedAt = this.now();
    this.visible = visible;
    this.focused = focused;
  }

  /** Why the approve buttons are disabled, in words; null when they may act. */
  reason(): string | null {
    if (!this.endSeen) return "Read to the end of the details to approve.";
    if (!this.visible || !this.focused) return "Approving waits while this window is in the background.";
    const left = SETTLE_MS - (this.now() - this.renderedAt);
    if (left > 0) return `Available in ${(left / 1000).toFixed(1)} s.`;
    return null;
  }

  ready(): boolean {
    return this.reason() === null;
  }

  /** Milliseconds until the wait ends (0 when it has or when something else blocks). */
  waitLeft(): number {
    if (!this.endSeen || !this.visible || !this.focused) return 0;
    return Math.max(0, SETTLE_MS - (this.now() - this.renderedAt));
  }
}

/** Rule 9: how focus reached a control. Only a Tab or arrow key just before the focus counts; a pointer, a script's
 * `focus()` or a focus on open does not. */
export class KeyArrival {
  private lastNav = Number.NEGATIVE_INFINITY;
  private arrived = new WeakMap<object, number>();

  constructor(private readonly now: Now = realNow) {}

  /** Every keydown in the document (capture phase). */
  key(event: { key: string }): void {
    if (event.key === "Tab" || event.key.startsWith("Arrow")) this.lastNav = this.now();
  }

  /** A control received focus. */
  focused(target: object): void {
    if (this.now() - this.lastNav <= NAV_WINDOW_MS) this.arrived.set(target, this.now());
    else this.arrived.delete(target);
  }

  /** Enter or Space on `target` may act: trusted, not auto-repeat, focus arrived by key `KEY_ARRIVAL_MS` ago. */
  keyOk(target: object, event: { key: string; repeat: boolean; isTrusted: boolean }): boolean {
    if (!event.isTrusted || event.repeat || (event.key !== "Enter" && event.key !== " ")) return false;
    const at = this.arrived.get(target);
    return at !== undefined && this.now() - at >= KEY_ARRIVAL_MS;
  }
}

/** One per page: fed by a capture-phase keydown listener the trust page installs while it is open. */
export const keyArrival = new KeyArrival();
