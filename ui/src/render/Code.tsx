// A fenced code block: language name, Copy button, the highlighted tree (rehype-highlight's hast, never an HTML string).
import { createContext, useContext, useEffect, useState, type ReactNode } from "react";
import { Icon } from "../icons/Icon";
import { useStore } from "../state/store";
import { notNow, put } from "../terminal/put";
import { terminals, watchPrompt } from "../terminal/state";
import { W } from "../terminal/words";
import { visible } from "../text/visible";

/** Copy `text` to the clipboard; the label says "Copied" for a moment (D14: on every message and code block). */
export function CopyButton({ text, label }: { text: string; label: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <button
      type="button"
      className="copy-button icon-btn icon-btn-sm"
      aria-label={label}
      title={copied ? "Copied" : "Copy"}
      onClick={() =>
        void navigator.clipboard?.writeText(text).then(
          () => {
            setCopied(true);
            setTimeout(() => setCopied(false), 1500);
          },
          () => {},
        )
      }
    >
      <Icon name={copied ? "check" : "copy"} className="icon-sm" />
      <span className="visually-hidden">{copied ? "Copied" : "Copy"}</span>
    </button>
  );
}

/** The text is a finished answer of the agent, whose shell blocks propose commands. Never the reply of a command, which
 * may show a file or a catalog's text, nor an answer still being written, whose last command may be half there. */
export const Proposes = createContext(false);
const SHELLS = new Set(["sh", "bash", "zsh", "shell", "console"]);

/** "Put in terminal" (TERMINAL-PANE.md §7.2): nothing while no terminal is open, else always there, greyed with its reason
 * when it cannot. `row`: what the work line above it shows, so that a command it does not show is written out here. */
export function PutButton({ command: text, row }: { command: string; row?: string }) {
  // A block's text ends with its last line's end, which is no part of the command.
  const command = text.replace(/\n$/, "");
  const no = useStore(terminals, (s) => notNow(s, command));
  const here = no !== undefined;
  useEffect(() => (here ? watchPrompt() : undefined), [here]);
  if (!here) return null;
  const button = (
    // One click puts it once: the second one of a double click is not another.
    <button type="button" className="copy-button tm-put" aria-disabled={no !== null || undefined} title={no ?? W.putTip} onClick={(e) => e.detail < 2 && void put(command)}>
      <Icon name="terminal" />
      {W.put}
    </button>
  );
  if (row === undefined) return button;
  return (
    <div className="tm-row-acts">
      {button}
      {row !== command && <code title={visible(command)}>{visible(command)}</code>}
    </div>
  );
}

export function Code({ language, text, children }: { language?: string; text: string; children: ReactNode }) {
  const proposes = useContext(Proposes);
  const [copied, setCopied] = useState(false);
  const copy = () => {
    void navigator.clipboard?.writeText(text).then(
      () => {
        setCopied(true);
        setTimeout(() => setCopied(false), 1500);
      },
      () => {},
    );
  };
  return (
    <div className="code-block">
      <div className="code-head">
        <span className="lang">{language ?? "text"}</span>
        <span className="spacer" />
        {proposes && SHELLS.has(language ?? "") && <PutButton command={text} />}
        <button type="button" className="copy-button" onClick={copy} aria-label={`Copy ${language ?? "code"}`}>
          <Icon name={copied ? "check" : "copy"} />
          {copied ? "Copied" : "Copy"}
        </button>
      </div>
      <pre>{children}</pre>
    </div>
  );
}
