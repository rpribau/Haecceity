// The composer (UI-DESIGN-2 §6.6, §4.6): the editor with the slash popup, the mode written out on the left, the
// model and thinking on the right with the context use beside them (only above 25 %), Send/Stop last; the keys under
// it are App's hint row (W1). Prompts sent while a turn runs or waits show above it as "Next: …". Offline the draft
// stays editable and Send waits (§6.7). Keys of D12: Enter sends, Shift+Enter breaks the line, Shift+Tab cycles the
// mode while the editor is empty, Esc closes the popup or stops the turn, and Tab moves to a waiting ask (§6.3: it
// is next in order; moving there answers nothing).
import "./composer.css";
import { useEffect, useRef, useState } from "react";
import { atFile, atRows, enterOnRow, slashRows } from "../commands";
import type { CommandInfo, PermissionMode, SubagentInfo, UsageSnapshot } from "../gen";
import { Icon, type IconName } from "../icons/Icon";
import { app, levelWord, MODE_WORDS, modeCycle, type AppState } from "../state/app";
import { findModel, nameOf } from "../state/models";
import type { SlotState } from "../state/slot";
import { useStore } from "../state/store";
import { controller } from "../start";
import { visible } from "../text/visible";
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

export function Composer({ slot, ready }: { slot: SlotState; ready: boolean }) {
  const { commands, agents, subagents, models, yoloAllowed } = useStore(app, (s: AppState) => s);
  // Local state, not the frame-batched store: a controlled editor must see each keystroke at once.
  const [draft, setLocalDraft] = useState("");
  const editor = useRef<HTMLTextAreaElement>(null);
  const [selected, setSelected] = useState(0);
  const [dismissed, setDismissed] = useState<string | null>(null);

  // What was typed while the chat was changing: it goes to the chat that opens (T86-002).
  const carried = useRef("");
  // A draft per session survives a reload (UI.md §6.5).
  useEffect(() => {
    if (!slot.sessionId) return;
    const typed = carried.current;
    carried.current = "";
    if (typed) saveDraft(slot.sessionId, typed);
    setLocalDraft(typed || loadDraft(slot.sessionId));
  }, [slot.sessionId]);
  // The knowledge explorer's Ask about it (W6) puts a reference to a node here and focuses the editor.
  useEffect(() => {
    const put = (e: Event) => {
      const text = (e as CustomEvent<unknown>).detail;
      if (typeof text !== "string") return;
      setLocalDraft(text);
      requestAnimationFrame(() => editor.current?.focus());
    };
    window.addEventListener("hae:compose", put);
    return () => window.removeEventListener("hae:compose", put);
  }, []);
  const setDraft = (text: string) => {
    setLocalDraft(text);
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

  const send = (text: string) => {
    // Offline the draft stays: it goes when the connection is back and the person sends it.
    if (!controller || !ready) return;
    if (controller.submit(text, webActions)) {
      setDraft("");
      setDismissed(null);
    }
  };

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
      send(draft);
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
  const tone = mode === "auto" ? " attn" : mode === "yolo" ? " fail" : "";
  return (
    <>
      {slot.waiting.length > 0 && (
        <ol className="next" aria-label="Queued prompts">
          {slot.waiting.map((q, i) => (
            <li key={i}>
              <span className="next-word">Next:</span>
              <span className="next-text">{visible(q.text).slice(0, 200)}</span>
            </li>
          ))}
        </ol>
      )}
      <form
        className="composer"
        aria-label="Composer"
        onSubmit={(e) => {
          e.preventDefault();
          send(draft);
        }}
      >
        {rows.length > 0 && <SlashPopup rows={rows} selected={active} typed={draft.slice(1)} onPick={choose} />}
        {ats.length > 0 && <AtPopup rows={ats} selected={active} typed={draft.trimStart().slice(1)} models={models} onPick={chooseAt} />}
        {noted && <AtPopup rows={[noted]} selected={-1} typed={noted.name} models={models} onPick={() => editor.current?.focus()} />}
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
        />
        <div className="composer-row">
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
          {slot.busy ? (
            <button type="button" className="send" aria-label="Stop" title="Stop (Esc)" onClick={() => void controller?.op({ type: "interrupt" })}>
              <span className="stop" />
            </button>
          ) : (
            <button type="submit" className="send" aria-label="Send" title={ready ? "Send (Enter)" : SEND_WAITS} disabled={!ready || !draft.trim()}>
              <Icon name="arrow-up" />
            </button>
          )}
        </div>
      </form>
    </>
  );
}
