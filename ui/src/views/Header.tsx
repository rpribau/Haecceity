// The header (UI-DESIGN-2 §4.1): 48 px, the place's title and nothing else unless the place needs it. In a chat the
// title renames on click; at ≤ 860 px the menu button opens the sidebar as a sheet.
import { useState } from "react";
import { Icon } from "../icons/Icon";
import { app } from "../state/app";
import { slot } from "../state/store";
import { controller } from "../start";
import { visible } from "../text/visible";

function MenuButton() {
  return (
    <button
      type="button"
      className="sheet-button icon-btn icon-btn-sm"
      aria-label="Chats and places"
      title="Chats and places"
      aria-haspopup="true"
      onClick={() => app.setState((s) => ({ ...s, panel: s.panel === "sessions" ? null : "sessions" }))}
    >
      <Icon name="panel-left" />
    </button>
  );
}

/** A place's header: its title (Review, Settings, Knowledge). */
export function PlaceHeader({ title }: { title: string }) {
  return (
    <header className="band">
      <MenuButton />
      <h1 className="band-title">{title}</h1>
    </header>
  );
}

/** The chat's header: its title, which renames it. */
export function Header({ title, ready }: { title?: string | null; ready: boolean }) {
  const [editing, setEditing] = useState<string | null>(null);
  const save = () => {
    const text = editing?.trim();
    setEditing(null);
    // No event carries a new title back (the engine only saves it), so the slot takes it once the host accepts:
    // the header and the sidebar's row show it at once.
    if (text && text !== title) void controller?.op({ type: "set_title", title: text }).then((ok) => ok && slot.setState((s) => ({ ...s, title: text })));
  };
  return (
    <header className="band">
      <MenuButton />
      {editing === null ? (
        <h1 className="band-title">
          <button type="button" className="title-button" disabled={!ready} title="Rename this chat" onClick={() => setEditing(title ?? "")}>
            {title ? visible(title) : "New chat"}
          </button>
        </h1>
      ) : (
        <input
          className="title-input field"
          aria-label="Chat title"
          autoFocus
          value={editing}
          maxLength={200}
          onChange={(e) => setEditing(e.target.value)}
          onBlur={save}
          onKeyDown={(e) => {
            if (e.key === "Enter") save();
            if (e.key === "Escape") setEditing(null);
          }}
        />
      )}
    </header>
  );
}
