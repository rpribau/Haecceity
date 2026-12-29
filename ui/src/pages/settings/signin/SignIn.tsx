// Signing in to a server or a forge from the page (SETTINGS-UI.md §8.5, ST7b, ST7c; the approved mock's screen 11). The
// host starts the flow and answers the address; it is shown whole, and opened in a new tab only by the person's own
// click on the link. One flow at a time: it is this window's, and closing the window ends it. What is said is the
// page's or one of the host's fixed sentences, never the server's or the forge's words; no token comes here.
import "./signin.css";
import { useEffect, useRef } from "react";
import type { SignInTarget, SignInWhat } from "../../../gen";
import { trustedOk } from "../../../dialogs/gesture";
import { createStore, useStore } from "../../../state/store";
import { controller } from "../../../start";
import { visible } from "../../../text/visible";
import { ErrorCode, RpcError, signInCancel, signInOut, signInStart, signInStatus } from "../../../wire/client";
import { reloadHost, settingsData, type SettingsData } from "../data";

interface Flow {
  what: SignInWhat;
  id: string;
  /** `open`: the address is there and waits for the person's click; `waiting`: they opened it. */
  phase: "asking" | "open" | "waiting" | "done" | "cancelled" | "failed";
  flow?: string;
  open?: string | null;
  address?: string | null;
  elsewhere?: string | null;
  receiver?: string | null;
  code?: string | null;
  message?: string | null;
}

/** The sign-in of this window, running or just over. */
export const signIn = createStore<{ flow: Flow | null }>({ flow: null });

const running = (f: Flow | null) => f?.phase === "asking" || f?.phase === "open" || f?.phase === "waiting";

/** What the host says of one server or forge: whether a sign-in is kept, and why it is not made here. */
export const targetOf = (data: SettingsData, what: SignInWhat, id: string): SignInTarget | undefined => data.host?.sign_ins?.find((t) => t.what === what && t.id === id);

/** A refusal in the host's own sentence ("settings: another sign-in is running; …"). */
function words(e: unknown): string {
  if (!(e instanceof RpcError) || e.code !== ErrorCode.SettingsRefused) return "Haecceity did not answer. Nothing was saved.";
  const text = e.message.replace(/^settings: /, "").replace(/\.$/, "");
  return `${text.charAt(0).toUpperCase()}${text.slice(1)}.`;
}

/** The flow as it goes on, unless another one took its place. */
const step = (of: Flow, next: Partial<Flow>) => signIn.setState((s) => (s.flow?.what === of.what && s.flow.id === of.id && s.flow.flow === of.flow ? { flow: { ...s.flow, ...next } } : s));

export async function startSignIn(what: SignInWhat, id: string, gesture: { isTrusted: boolean }): Promise<void> {
  if (running(signIn.getState().flow)) return;
  const at: Flow = { what, id, phase: "asking" };
  const c = controller?.client;
  if (!trustedOk(gesture) || !c) return signIn.setState({ flow: { ...at, phase: "failed", message: c ? "Only a click or a key of yours signs in." : "This page is not connected to Haecceity." } });
  signIn.setState({ flow: at });
  try {
    const got = await signInStart(c, { what, id });
    // What is shown is what is opened.
    const usable = !!got.open && !!got.address && /^https?:\/\//.test(got.address) && got.open.startsWith(got.address);
    if (got.open && !usable) void signInCancel(c, { flow: got.flow }).catch(() => {});
    const { flow, open, address, elsewhere, receiver, code } = got;
    if (usable) step(at, { flow, open, address, elsewhere, receiver, code, phase: "open" });
    else if (got.open) return step(at, { phase: "failed", message: "Haecceity answered an address that cannot be opened. Nothing was saved." });
    else step(at, { flow });
    await follow({ ...at, flow });
  } catch (e) {
    step(at, { phase: "failed", message: words(e) });
  }
}

/** Asks how the flow stands until it is over. */
async function follow(of: Flow): Promise<void> {
  const mine = () => signIn.getState().flow?.flow === of.flow && running(signIn.getState().flow);
  while (mine()) {
    const c = controller?.client;
    if (!c) return unknown(of);
    try {
      const s = await signInStatus(c, { flow: of.flow! });
      if (!mine()) return;
      if (s.state === "done") return done(of);
      if (s.state === "cancelled") return step(of, { phase: "cancelled" });
      if (s.state === "failed") return step(of, { phase: "failed", message: s.message });
    } catch {
      return unknown(of);
    }
    await new Promise((r) => setTimeout(r, 1000));
  }
}

/** The host did not say how it ended: it may have kept the sign-in, so what is held is read again. */
function unknown(of: Flow): void {
  step(of, { phase: "failed", message: "This page does not know how the sign-in ended. It may have been saved." });
  if (controller) void reloadHost(controller);
}

function done(of: Flow): void {
  step(of, { phase: "done" });
  if (!controller) return;
  void reloadHost(controller);
  // A server the open chat has starts again with the sign-in.
  if (of.what === "mcp" && settingsData.getState().mcp?.some((r) => r.server === of.id)) controller.send({ type: "mcp_restart", server: of.id, enabled: null }).catch(() => {});
}

async function cancel(f: Flow): Promise<void> {
  const c = controller?.client;
  if (!c || !f.flow) return;
  // `follow` says how it ended: a sign-in that was done just before stays done.
  await signInCancel(c, { flow: f.flow }).catch(() => {});
  const s = await signInStatus(c, { flow: f.flow }).catch(() => null);
  if (s?.state === "cancelled") step(f, { phase: "cancelled" });
}

async function signOut(what: SignInWhat, id: string, gesture: { isTrusted: boolean }): Promise<void> {
  const c = controller?.client;
  if (!trustedOk(gesture) || !c) return;
  try {
    await signInOut(c, { what, id });
    signIn.setState({ flow: null });
  } catch (e) {
    signIn.setState({ flow: { what, id, phase: "failed", message: words(e) } });
  }
  if (controller) await reloadHost(controller);
}

/** The button of a list: starts the sign-in and opens the place that shows it. */
export function SignInButton({ what, id, onStarted }: { what: SignInWhat; id: string; onStarted?: () => void }) {
  return (
    <button type="button" className="btn btn-primary btn-sm" aria-label={`Sign in to ${visible(id)}`} onClick={(e) => (void startSignIn(what, id, e.nativeEvent), onStarted?.())}>
      Sign in
    </button>
  );
}

/** The control: sign in, the address to open, its end, sign out. `onDone`: signed in. */
export function SignIn({ what, id, onDone }: { what: SignInWhat; id: string; onDone?: () => void }) {
  const data = useStore(settingsData, (s) => s);
  const any = useStore(signIn, (s) => s.flow);
  const f = any?.what === what && any.id === id ? any : null;
  const target = targetOf(data, what, id);
  const held = f?.phase === "done" ? "signed_in" : (target?.held ?? "none");
  const box = useRef<HTMLDivElement>(null);
  const phase = f?.phase;
  // The button that was pressed goes away with its state: the keyboard stays here.
  const before = useRef(phase);
  useEffect(() => {
    if (before.current !== phase && (document.activeElement === document.body || !document.activeElement)) box.current?.focus({ preventScroll: true });
    before.current = phase;
    if (phase === "done") onDone?.();
  }, [phase]);
  const out = (
    <button type="button" className="btn btn-ghost btn-sm" aria-label={`Sign out of ${visible(id)}`} onClick={(e) => void signOut(what, id, e.nativeEvent)}>
      Sign out
    </button>
  );
  let body;
  if (f && phase === "asking") body = <p className="st-q st-0">Asking {visible(id)} where you sign in…</p>;
  else if (f && (phase === "open" || phase === "waiting"))
    body = (
      <>
        <p className="st-0">Its sign-in page:</p>
        <code className="si-address">{visible(f.address!)}</code>
        {f.elsewhere && (
          <p className="swarn st-0">
            This page is not on {visible(id)}’s own address: it is on <b>{visible(f.elsewhere)}</b>. Go on only if you expect that.
          </p>
        )}
        {f.receiver && (
          <p className="swarn st-0">
            After you sign in there, the proof that it was you is sent to <b>{visible(f.receiver)}</b>. That is neither this page nor {visible(id)}’s own address. Go on only if you expect that.
          </p>
        )}
        {f.code && (
          <p className="st-0">
            Type this code there: <code className="si-code">{visible(f.code)}</code>
          </p>
        )}
        {phase === "waiting" && <p className="st-q st-0">Finish signing in in the new tab…</p>}
        <div className="si-acts">
          <a
            className={`btn btn-sm ${phase === "open" ? "btn-primary" : "btn-secondary"}`}
            href={f.open!}
            target="_blank"
            rel="noopener noreferrer"
            onClick={(e) => (trustedOk(e.nativeEvent) ? step(f, { phase: "waiting" }) : e.preventDefault())}
          >
            {phase === "open" ? "Open it in a new tab" : "Open it again"}
          </a>
          <button type="button" className="btn btn-ghost btn-sm" onClick={() => void cancel(f)}>
            Cancel
          </button>
        </div>
      </>
    );
  else if (held === "signed_in" && phase !== "failed")
    body = (
      <div className="si-acts">
        <span className="st ok st-0">Signed in</span>
        {out}
      </div>
    );
  else
    body = (
      <>
        {phase === "cancelled" && <p className="st-q st-0">Signing in was cancelled. Nothing changed.</p>}
        {phase === "failed" && <p className="swarn st-0">{visible(f?.message ?? "The sign-in did not end well. Nothing was saved.")}</p>}
        {phase === "failed" && held === "signed_in" && <p className="st-q st-0">A sign-in is kept on this computer now.</p>}
        {!f && held === "again" && <p className="st-q st-0">Your sign-in is not accepted any more.</p>}
        {target?.why && phase !== "failed" && <p className="st-q st-0">{visible(target.why)}</p>}
        <div className="si-acts">
          {!target?.why && held !== "signed_in" && <SignInButton what={what} id={id} />}
          {held !== "none" && out}
        </div>
      </>
    );
  return (
    <div className="si" ref={box} tabIndex={-1} role="group" aria-label={`Signing in to ${visible(id)}`}>
      <div className="si-body" aria-live="polite">
        {body}
      </div>
    </div>
  );
}
