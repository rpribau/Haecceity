// The sheets of a chat's place (SIDEBAR.md §8.3; the approved mock, ui-mock-3/sidebar.html): Move to a project…, and
// Forget this chat… from the menu of a chat, whose engine may not be the one on screen. A chat's title and a folder are
// hostile text, shown through `visible()` (R22).
import "../views/chat-place.css";
import { useEffect, useState } from "react";
import type { Op, PlacesRefusal, SessionEventParams, SessionOpenResult } from "../gen";
import { controller } from "../start";
import { commandFor, errorText, notOpened, toast, type CommandReplyEvent } from "../state/app";
import { HOME, placeOfChat, places, takePicked, type Picked } from "../state/places";
import { createStore, slot, useStore } from "../state/store";
import { visible } from "../text/visible";
import { inApp } from "../wire/app";
import { ClosedError, RpcError } from "../wire/client";
import { Frame, openSheet, Refusal } from "./ChatSheets";
import { trustedOk } from "./gesture";

export interface PlaceSheet {
  kind: "move" | "forget";
  chat: string;
  /** As the list has it. */
  title: string;
  /** The sheet closed and nothing was changed: the focus goes back to the chat's row. */
  back: () => void;
}

const W = {
  sub: "The chat goes to that project and stays there. From your next message on the agent works in that folder, with that project’s rules, and what you allowed in this chat is asked again. The files it made stay where they are.",
  none: "There is no project yet. Open a folder first.",
  running: "Stop it first",
  // shortcut: the engine of the chats with no folder has no map, and `/knowledge forget` lives in it; goes when it can.
  forgetHome: "A chat with no folder cannot be forgotten yet. Move it to a project, and forget it there.",
};

const moving = createStore<{ sheet: PlaceSheet | null }>({ sheet: null });

export function openPlaceSheet(sheet: PlaceSheet): void {
  if (sheet.kind === "move") return moving.setState({ sheet });
  openSheet({ kind: "forget", session: sheet.chat, title: sheet.title, back: sheet.back, run: (args) => forget(sheet.chat, args), done: () => void controller?.refreshSessions().catch(() => {}) });
}

/** `/knowledge <args>` in the chat's own engine, which wakes for it. */
async function forget(chat: string, args: string): Promise<CommandReplyEvent> {
  if (!controller) throw new ClosedError();
  const s = places.getState();
  const place = placeOfChat(s, chat) ?? s.shown;
  if (place === HOME && (s.many || s.noFolder)) throw new Error(W.forgetHome);
  const shown = slot.getState().sessionId === chat;
  // An engine refuses to forget the chat it shows: the page leaves it first, once the person said yes.
  if (shown && args.endsWith(" --yes")) {
    await controller.newChat(place);
    if (slot.getState().sessionId === chat) throw new Error("No new chat opened, so this one is still open here. Nothing was forgotten.");
  }
  const here = place === s.shown && slot.getState().sessionId !== chat;
  const reply = here ? await commandFor(controller, "knowledge", args) : await commandAt(await controller.at(place), "knowledge", args);
  if (reply.is_error) throw new Error(reply.text);
  return reply;
}

/** A command in a chat of its own, which no page shows and nothing is said in. */
async function commandAt(client: Awaited<ReturnType<NonNullable<typeof controller>["at"]>>, name: string, args: string): Promise<CommandReplyEvent> {
  const { slot: id } = await client.request<SessionOpenResult>("session/open", {});
  const stop: (() => void)[] = [];
  try {
    return await new Promise((resolve, reject) => {
      stop.push(
        client.onNotification((n) => {
          const p = n.params as SessionEventParams;
          if (n.method === "session/event" && p.slot === id && p.event.type === "command_reply" && p.event.name === name) resolve(p.event);
        }),
        client.onClose(reject),
      );
      client.request("session/op", { slot: id, op: { type: "command", name, args } satisfies Op }).catch(reject);
    });
  } finally {
    for (const end of stop) end();
    void client.request("session/detach", { slot: id }).catch(() => {});
  }
}

/** Mounted once by the App. */
export function PlaceSheetHost() {
  const { sheet } = useStore(moving, (s) => s);
  const picked = useStore(places, (s) => s.picked);
  useEffect(() => {
    if (!picked || (picked.for === "move" && sheet)) return; // the sheet takes it
    takePicked();
    // The page's own chooser says it itself.
    if (picked.for === "find" && inApp) picked.place ? toast(`Its chats now work in ${visible(picked.place.path)}.`) : toast(notOpened(picked.why), "error");
  }, [picked, sheet]);
  return sheet && <MoveSheet key={sheet.chat} s={sheet} picked={picked} />;
}

const why = (error: unknown): string => ((error as { data?: { reason?: PlacesRefusal } }).data?.reason === "running" && error instanceof RpcError ? W.running : errorText(error));

function MoveSheet({ s, picked }: { s: PlaceSheet; picked: Picked | null }) {
  const projects = useStore(places, (p) => p.list?.projects ?? NONE).filter((p) => !p.gone);
  const chooser = useStore(places, (p) => p.folders !== null);
  const [to, setTo] = useState<string | null>(null);
  const [added, setAdded] = useState<Picked["place"]>();
  const [choosing, setChoosing] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    if (picked?.for !== "move") return;
    takePicked();
    setChoosing(false);
    setError(picked.place ? null : notOpened(picked.why));
    if (!picked.place) return;
    setAdded(picked.place);
    setTo(picked.place.id);
  }, [picked]);
  // The page's chooser stands in this sheet's place; the system's picker over it.
  if (choosing) return null;
  const close = () => {
    if (busy) return;
    moving.setState({ sheet: null });
    s.back();
  };
  const rows = added && !projects.some((p) => p.id === added.id) ? [{ ...added, note: " · becomes a project" }, ...projects] : projects;
  const choose = () => {
    setError(null);
    if (!inApp) setChoosing(true);
    controller?.chooseForMove(() => setChoosing(false));
  };
  const move = async () => {
    if (!controller || to === null || busy) return;
    setBusy(true);
    setError(null);
    try {
      await controller.moveChat(s.chat, to);
    } catch (e) {
      setError(why(e));
      return setBusy(false);
    }
    moving.setState({ sheet: null });
    await controller.openChat(s.chat);
    document.querySelector<HTMLElement>('form[aria-label="Composer"] textarea')?.focus();
  };
  return (
    <Frame
      title={`Move “${visible(s.title)}” to a project`}
      className="sb-move"
      close={close}
      actions={
        <>
          <button type="button" className="btn btn-ghost" disabled={busy} onClick={close}>
            Cancel
          </button>
          <span className="grow" />
          <button type="button" className="btn btn-primary" disabled={to === null || busy} aria-busy={busy} onClick={(e) => trustedOk(e.nativeEvent) && void move()}>
            Move
          </button>
        </>
      }
    >
      <p className="ask-ctx">{W.sub}</p>
      {rows.length ? (
        <ul className="sb-pick" role="radiogroup" aria-label="The project">
          {rows.map((p) => (
            <li key={p.id} role="none">
              <button type="button" role="radio" aria-checked={to === p.id} disabled={busy} onClick={() => setTo(p.id)}>
                <b>{visible(p.name)}</b>
                <span className="sb-of">
                  {visible(p.path)}
                  {"note" in p && p.note}
                </span>
              </button>
            </li>
          ))}
        </ul>
      ) : (
        <p className="ask-ctx">{W.none}</p>
      )}
      {(inApp || chooser) && (
        <p className="sb-other">
          <button type="button" className="btn btn-secondary btn-sm" aria-haspopup="dialog" disabled={busy} onClick={choose}>
            Open a folder…
          </button>
        </p>
      )}
      <Refusal text={error} />
    </Frame>
  );
}
const NONE: never[] = [];
