// The composer (UI-DESIGN-2 §6.6, §4.6): the editor with the slash popup, the mode written out on the left, the
// model and thinking on the right with the context use beside them (only above 25 %), Send/Stop last; the keys under
// it are App's hint row (W1). Prompts sent while a turn runs or waits show above it as "Next: …". Offline the draft
// stays editable and Send waits (§6.7). Keys of D12: Enter sends, Shift+Enter breaks the line, Shift+Tab cycles the
// mode while the editor is empty, Esc closes the popup or stops the turn, and Tab moves to a waiting ask (§6.3: it
// is next in order; moving there answers nothing). Where the host takes attachments (0.3.2, ATTACH-STEER-IMAGES.md §5,
// §9.4; the approved mock ui-mock-3): the + first in the row, the chips above the text, paste and drop, and beside a
// running turn Queue (Enter), Steer (⌘ or Ctrl+Enter) and Stop.
import "./composer.css";
import { useEffect, useRef, useState } from "react";
import { atFile, atRows, enterOnRow, slashRows } from "../commands";
import type { CommandInfo, PermissionMode, SubagentInfo, UsageSnapshot } from "../gen";
import { Icon, type IconName } from "../icons/Icon";
import { app, levelWord, MODE_WORDS, modeCycle, type AppState } from "../state/app";
import { attach, note, openPop, refsOf, setChips, type Chip, type Compose } from "../state/attach";
import { findModel, nameOf } from "../state/models";
import type { SlotState } from "../state/slot";
import { slot as current, useStore } from "../state/store";
import { controller } from "../start";
import { visible } from "../text/visible";
import { addPage, attachFiles, carries, dropped, held, pastedAddress, pastedFiles, SAY, STEER_KEY } from "./attach";
import { ChipCard, Chips, Notes } from "./Chips";
import { Finder } from "./Finder";
import { PlusMenu, UrlField } from "./PlusMenu";
import { webActions } from "./webActions";
import { AT_NOTE_ID, AtPopup, atRowId } from "./AtPopup";
import { POPUP_ID, rowId, SlashPopup } from "./SlashPopup";

export const MODE_ICONS: Record<PermissionMode, IconName> = {
  manual: "shield",
  "accept-edits": "file-pen",
  auto: "zap",
  plan: "clipboard-list",
  yolo: "triangle-exclamation-point",
};

/** The engine's modes as the page names them (Design §10: names, capitalised, their meaning beside them once). */
export const MODE_NAMES: Record<PermissionMode, string> = {
  manual: "Manual",
  "accept-edits": "Accept edits",
  auto: "Auto",
  plan: "Plan",
  yolo: "YOLO",
};

/** Send's reason while the connection is down. */
export const SEND_WAITS = "Sends when the connection is back";

const draftKey = (session: string) => `hae.draft.${session}`;

function loadDraft(session: string): string {
  try {
    return sessionStorage.getItem(draftKey(session)) ?? "";
  } catch {
    return "";
  }
}

function saveDraft(session: string, text: string): void {
  try {
    if (text) sessionStorage.setItem(draftKey(session), text);
    else sessionStorage.removeItem(draftKey(session));
  } catch {
    // not kept
  }
}

const kilo = (n: number) => `${Math.round(n / 1000)}k`;

/** "41k of 128k" when the last call used more than a quarter of the window; null otherwise. */
export function contextUse(usage: UsageSnapshot | null | undefined): string | null {
  if (!usage || usage.context_window <= 0) return null;
  const used = usage.usage.total_tokens;
  return used / usage.context_window > 0.25 ? `${kilo(used)} of ${kilo(usage.context_window)}` : null;
}

const NONE: Chip[] = [];

/** The keys under the composer. While a turn runs they say what Enter does, where the host can steer. */
export function KeyHints({ busy }: { busy: boolean }) {
  const steers = useStore(app, (s: AppState) => s.attach !== null);
  const typed = useStore(attach, (s) => s.typed);
  const idle = [["↵", "send"], ["⇧↵", "new line"], ["/", "commands"], ["@", "files and subagents"], ["⇧⇥", "next mode"], ["Esc", "stop"]];
  const hints = !busy || !steers ? idle : typed ? [["↵", "queue"], [STEER_KEY, "steer"], ["Esc", "stop"]] : [["Esc", "stop"], ["↵", "queues what you type"]];
  return (
    <p className="key-hints">
      {hints.map(([key, word]) => (
        <span key={key}>
          <kbd>{key}</kbd> {word}
        </span>
      ))}
    </p>
  );
}

export function Composer({ slot, ready }: { slot: SlotState; ready: boolean }) {
  const { commands, agents, subagents, models, yoloAllowed, attach: limits } = useStore(app, (s: AppState) => s);
  // Local state, not the frame-batched store: a controlled editor must see each keystroke at once.
  const [draft, setLocalDraft] = useState("");
  const editor = useRef<HTMLTextAreaElement>(null);
  const [selected, setSelected] = useState(0);
  const [dismissed, setDismissed] = useState<string | null>(null);
  const session = slot.sessionId;
  const kept = useStore(attach, (s) => s.chips[session]);
  const chips = (limits && kept) || NONE;
  const pop = useStore(attach, (s) => s.pop);
  const opened = useStore(attach, (s) => s.opened);
  const picker = useRef<HTMLInputElement | null>(null);
  const [dropping, setDropping] = useState(false);
  /** The address just pasted into an empty editor, offered as a page. */
  const [offer, setOffer] = useState<string | null>(null);
  /** What the page says about text it put in the editor. */
  const [filled, setFilled] = useState<string | null>(null);
  const live = useRef(draft);
  live.current = draft;

  // What was typed while the chat was changing: it goes to the chat that opens (T86-002).
  const carried = useRef("");
  // A draft per session survives a reload (UI.md §6.5).
  useEffect(() => {
    if (!slot.sessionId) return;
    const typed = carried.current;
    carried.current = "";
    if (typed) saveDraft(slot.sessionId, typed);
    setLocalDraft(typed || loadDraft(slot.sessionId));
    setChips(slot.sessionId, (c) => c); // what this chat had, from the last page load too
    attach.setState({ notes: [], pop: null });
    setOffer(null);
    setFilled(null);
  }, [slot.sessionId]);
  // The knowledge explorer's Ask about it (W6) puts a reference to a node here and focuses the editor.
  useEffect(() => {
    const put = (e: Event) => {
      const detail = (e as CustomEvent<unknown>).detail as string | Compose | null;
      const { text, caret, note: line } = typeof detail === "string" ? { text: detail } : (detail ?? {}) as Partial<Compose>;
      if (typeof text !== "string") return;
      setLocalDraft(text);
      setFilled(line ?? null);
      requestAnimationFrame(() => {
        editor.current?.focus();
        if (caret !== undefined) editor.current?.setSelectionRange(caret, caret);
      });
    };
    window.addEventListener("hae:compose", put);
    return () => window.removeEventListener("hae:compose", put);
  }, []);
  const setDraft = (text: string) => {
    setLocalDraft(text);
    setFilled(null);
    if (attach.getState().pop?.kind === "card") openPop(null);
    const moving = !!controller?.switching;
    carried.current = moving ? text : "";
    if (!moving && slot.sessionId) saveDraft(slot.sessionId, text);
  };

  const rows: CommandInfo[] = dismissed === draft || slot.busy ? [] : slashRows(commands, draft);
  // The `@` list: `@` and a name completes it; after a name that is a file here, one line says so and takes no key.
  const named = slot.busy ? undefined : atFile(subagents, draft);
  const noted = named && !dismissed?.trimStart().startsWith(`@${named.name}`) ? named : undefined;
  const ats: SubagentInfo[] = dismissed === draft || slot.busy ? [] : atRows(subagents, draft, slot.settings?.agent);
  const count = rows.length || ats.length;
  const active = count ? Math.min(selected, count - 1) : -1;

  const send = (text: string, steer = false) => {
    // Offline the draft stays: it goes when the connection is back and the person sends it.
    if (!controller || !ready) return;
    // A command of the page or the engine takes no chips: they stay for the message.
    const taken = carries(text) ? chips : NONE;
    if (held(taken)) return;
    // It had not gone after all: what was typed and attached comes back, unless something else is there by now.
    const refused = () => {
      if (taken.length) setChips(session, (now) => (now.length ? now : taken));
      if (current.getState().sessionId !== session) return loadDraft(session) ? undefined : saveDraft(session, text);
      if (!live.current && (steer || taken.length)) setDraft(text);
    };
    if (controller.submit(text, webActions, { attachments: refsOf(taken), steer, refused })) {
      setDraft("");
      setDismissed(null);
      if (taken.length) {
        setChips(session, () => []);
        attach.setState({ notes: [] });
      }
    }
  };

  const typed = !!draft.trim() || chips.length > 0;
  useEffect(() => void attach.setState({ typed }), [typed]);

  /** Closes the popover over the +; the person goes on writing. */
  const backToEditor = () => {
    openPop(null);
    editor.current?.focus();
  };
  const pick = (accept: string) => {
    backToEditor();
    const input = Object.assign(document.createElement("input"), { type: "file", multiple: true, accept });
    input.onchange = () => void attachFiles([...(input.files ?? [])]);
    picker.current = input; // held while the window is open, or the browser may forget it
    input.click();
  };
  const takeOffer = async () => {
    const address = offer!;
    setOffer(null);
    editor.current?.focus();
    const why = await addPage(address);
    if (why) note({ text: why });
    else if (live.current.trim() === address) setDraft(""); // it moved into the chip
  };
  const onPaste = (e: React.ClipboardEvent<HTMLTextAreaElement>) => {
    if (!limits) return;
    const files = pastedFiles(e.clipboardData);
    if (files.length) {
      e.preventDefault();
      void attachFiles(files);
    } else if (!draft.trim()) setOffer(pastedAddress(e.clipboardData.getData("text/plain")));
  };
  // A file let go anywhere else would make the browser leave the page; only the chat takes it.
  useEffect(() => {
    if (!limits) return;
    const files = (e: DragEvent) => !!e.dataTransfer?.types.includes("Files");
    const onChat = (e: DragEvent) => !!(e.target as Element | null)?.closest?.(".stage");
    const over = (e: DragEvent) => {
      if (!files(e)) return;
      e.preventDefault();
      if (!onChat(e)) e.dataTransfer!.dropEffect = "none";
      setDropping(onChat(e));
    };
    const leave = (e: DragEvent) => !e.relatedTarget && setDropping(false);
    const drop = (e: DragEvent) => {
      if (!files(e)) return;
      e.preventDefault();
      setDropping(false);
      if (!onChat(e)) return;
      dropped(e.dataTransfer!);
      editor.current?.focus();
    };
    window.addEventListener("dragover", over);
    window.addEventListener("dragleave", leave);
    window.addEventListener("drop", drop);
    return () => {
      window.removeEventListener("dragover", over);
      window.removeEventListener("dragleave", leave);
      window.removeEventListener("drop", drop);
    };
  }, [limits]);

  const choose = (row: CommandInfo) => {
    const { text, send: now } = enterOnRow(row, draft, commands);
    setDraft(text);
    setSelected(0);
    if (now) send(text);
    editor.current?.focus();
  };

  /** Completes the name; the person writes what to find and sends it. */
  const chooseAt = (row: SubagentInfo) => {
    setDraft(`@${row.name} `);
    setSelected(0);
    editor.current?.focus();
  };

  const onKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (count) {
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        const step = e.key === "ArrowDown" ? 1 : count - 1;
        setSelected((active + step) % count);
        return;
      }
      if (e.key === "Tab" && !e.shiftKey) {
        e.preventDefault();
        if (rows.length) setDraft(`/${rows[active]!.name} `);
        else chooseAt(ats[active]!);
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        setDismissed(draft);
        return;
      }
      if (e.key === "Enter" && !e.shiftKey) {
        e.preventDefault();
        if (rows.length) choose(rows[active]!);
        else chooseAt(ats[active]!);
        return;
      }
    }
    if (noted && e.key === "Escape") {
      e.preventDefault();
      setDismissed(draft);
      return;
    }
    if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault();
      send(draft, !!limits && (e.metaKey || e.ctrlKey));
    } else if (e.key === "Backspace" && !draft && chips.length) {
      e.preventDefault();
      editor.current?.form?.querySelector<HTMLElement>(".att-chip:last-child .att-open")?.focus();
    } else if (e.key === "Tab" && !e.shiftKey && (slot.pending.length > 0 || (slot.card && !slot.busy))) {
      // The waiting ask (or TKL's card question) is next in order (Design §6.3). Focus lands on the ask itself, never on
      // one of its buttons, so a key meant for the editor cannot answer it.
      const ask = document.querySelector<HTMLElement>("section.ask");
      if (ask) {
        e.preventDefault();
        ask.focus();
      }
    } else if (e.key === "Tab" && e.shiftKey && draft === "" && slot.mode) {
      e.preventDefault();
      const order = modeCycle(yoloAllowed);
      const next = order[(order.indexOf(slot.mode) + 1) % order.length] ?? "manual";
      void controller?.op({ type: "set_mode", mode: next, approve: null });
    } else if (e.key === "Escape" && slot.busy) {
      e.preventDefault();
      void controller?.op({ type: "interrupt" });
    }
  };

  const settings = slot.settings;
  // UIB1: the model's name (`Sonnet 5.5`), not the provider/route id; the id is the tooltip. No level for a model
  // that does not think.
  const row = findModel(models, settings?.model);
  const modelText = settings ? nameOf(models, settings.model) : "model";
  const level = settings && row?.reasoning !== false ? levelWord({ thinking: settings.thinking, budget: settings.reasoning_budget }) : null;
  const mode = slot.mode;
  const used = contextUse(slot.usage);
  const why = carries(draft) ? held(chips) : null;
  const blind = row?.images === false;
  const card = pop?.kind === "card" ? chips.find((c) => c.key === pop.chip) : undefined;
  const plusOpen = !!pop && pop.kind !== "card";
  const stop = (quiet: boolean) => (
    <button type="button" className={quiet ? "send att-quiet" : "send"} aria-label="Stop" title="Stop (Esc)" onClick={() => void controller?.op({ type: "interrupt" })}>
      <span className="stop" />
    </button>
  );
  const tone = mode === "auto" ? " attn" : mode === "yolo" ? " fail" : "";
  return (
    <>
      {slot.waiting.length > 0 && (
        <ol className="next" aria-label="Queued prompts">
          {slot.waiting.map((q, i) => (
            <li key={i}>
              <span className="next-word">Next:</span>
              <span className="next-text">
                {visible(q.text).slice(0, 200)}
                {!!q.attachments?.length && ` · ${q.attachments.length} ${q.attachments.length === 1 ? "attachment" : "attachments"}`}
              </span>
            </li>
          ))}
        </ol>
      )}
      <form
        className={dropping ? "composer att-dropping" : "composer"}
        aria-label="Composer"
        onSubmit={(e) => {
          e.preventDefault();
          send(draft);
          if (slot.busy) editor.current?.focus(); // Queue goes away with what it sent
        }}
      >
        {rows.length > 0 && <SlashPopup rows={rows} selected={active} typed={draft.slice(1)} onPick={choose} />}
        {ats.length > 0 && <AtPopup rows={ats} selected={active} typed={draft.trimStart().slice(1)} models={models} onPick={chooseAt} />}
        {noted && <AtPopup rows={[noted]} selected={-1} typed={noted.name} models={models} onPick={() => editor.current?.focus()} />}
        {limits && pop?.kind === "menu" && <PlusMenu key={opened} most={chips.length >= limits.max_attachments ? limits.max_attachments : null} pickImages={() => pick(limits.media_types.join(","))} />}
        {limits && pop?.kind === "find" && <Finder key={opened} only={pop.only} first={pop.q} chips={chips} pickFiles={() => pick("")} done={backToEditor} />}
        {limits && pop?.kind === "url" && <UrlField key={opened} done={backToEditor} />}
        {card && <ChipCard key={card.key} chip={card} />}
        <Chips session={session} chips={chips} blind={blind} pick={() => pick("")} />
        {limits && <Notes blindModel={blind && chips.some((c) => c.kind === "image") ? modelText : null} />}
        <textarea
          ref={editor}
          aria-label="Message"
          placeholder="Tell Haecceity what to do"
          value={draft}
          rows={1}
          role="combobox"
          aria-expanded={count > 0 || !!noted}
          aria-controls={count || noted ? POPUP_ID : undefined}
          aria-activedescendant={rows.length ? rowId(rows[active]!.name) : ats.length ? atRowId(active) : undefined}
          aria-describedby={noted || ats.some((a) => a.file) ? AT_NOTE_ID : undefined}
          aria-autocomplete="list"
          onChange={(e) => {
            setDraft(e.target.value);
            setSelected(0);
          }}
          onKeyDown={onKeyDown}
          onPaste={onPaste}
        />
        {offer && draft.trim() === offer ? (
          <p className="att-offer">
            <button type="button" className="link" onClick={() => void takeOffer()}>
              {SAY.attachPage}
            </button>
            <span>{SAY.offerWhy}</span>
          </p>
        ) : (
          filled && <p className="att-offer">{filled}</p>
        )}
        <div className="composer-row">
          {limits && (
            <button
              type="button"
              className="att-plus icon-btn icon-btn-sm"
              aria-label={SAY.plus}
              title={SAY.plus}
              aria-haspopup="menu"
              aria-expanded={plusOpen}
              disabled={!ready}
              onClick={() => {
                const now = attach.getState().pop; // not what is drawn: Esc and Enter can come within one frame
                openPop(now && now.kind !== "card" ? null : { kind: "menu" });
              }}
            >
              <Icon name="plus" />
            </button>
          )}
          <button
            type="button"
            className={`pick mode-pick${tone}`}
            aria-haspopup="dialog"
            aria-label={`Mode: ${mode ? MODE_WORDS[mode].word : "unknown"}`}
            title={mode ? `${MODE_NAMES[mode]}: ${MODE_WORDS[mode].line} (Shift+Tab in the empty editor cycles)` : undefined}
            disabled={!ready}
            onClick={() => app.setState({ panel: "mode" })}
          >
            <span className="v">{mode ? MODE_NAMES[mode] : "Mode"}</span>
            {/* The meaning beside the name, drawn by CSS so the label stays the name (label in name); `title` says it. */}
            {mode && <span className="long" data-line={MODE_WORDS[mode].line} />}
            <Icon name="chevron-down" className="chev" />
          </button>
          {agents.length > 1 && (
            <button
              type="button"
              className="pick hide-narrow"
              aria-haspopup="dialog"
              aria-label={`Agent: ${settings ? visible(settings.agent) : "unknown"}`}
              disabled={!ready}
              onClick={() => app.setState({ panel: "agent" })}
            >
              <span className="v">{settings ? visible(settings.agent) : "agent"}</span>
              <Icon name="chevron-down" className="chev" />
            </button>
          )}
          <span className="grow" />
          {used && (
            <span className="ctx" title="Context window used by the last call">
              {used}
            </span>
          )}
          <button
            type="button"
            className="pick model-pick"
            aria-haspopup="dialog"
            aria-label={`Model and thinking: ${modelText}${level ? ` · ${level}` : ""}`}
            title={settings ? visible(settings.model) : undefined}
            disabled={!ready}
            onClick={() => app.setState({ panel: "model" })}
          >
            <span className="v">{modelText}</span>
            {level && <span className="level"> · {level}</span>}
            <Icon name="chevron-down" className="chev" />
          </button>
          {!slot.busy ? (
            <button type="submit" className="send" aria-label="Send" title={!ready ? SEND_WAITS : (why ?? "Send (Enter)")} disabled={!ready || !!why || !typed}>
              <Icon name="arrow-up" />
            </button>
          ) : !limits || !typed ? (
            stop(false)
          ) : (
            <>
              <button type="submit" className="att-do att-enter" title={!ready ? SEND_WAITS : (why ?? SAY.queueTitle)} disabled={!ready || !!why}>
                {SAY.queue} <kbd aria-hidden="true">↵</kbd>
              </button>
              <button
                type="button"
                className="att-do"
                title={!ready ? SEND_WAITS : (why ?? SAY.steerTitle)}
                disabled={!ready || !!why}
                onClick={() => {
                  send(draft, true);
                  editor.current?.focus();
                }}
              >
                {SAY.steer} <kbd aria-hidden="true">{STEER_KEY}</kbd>
              </button>
              {stop(true)}
            </>
          )}
        </div>
        {dropping && <div className="att-drop">{SAY.drop}</div>}
      </form>
    </>
  );
}
