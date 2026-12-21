// A fenced code block: language name, Copy button, the highlighted tree (rehype-highlight's hast, never an HTML string).
import { useState, type ReactNode } from "react";
import { Icon } from "../icons/Icon";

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

export function Code({ language, text, children }: { language?: string; text: string; children: ReactNode }) {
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
        <button type="button" className="copy-button" onClick={copy} aria-label={`Copy ${language ?? "code"}`}>
          <Icon name={copied ? "check" : "copy"} />
          {copied ? "Copied" : "Copy"}
        </button>
      </div>
      <pre>{children}</pre>
    </div>
  );
}
