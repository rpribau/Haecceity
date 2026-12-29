// The terminal's bar (TERMINAL-PANE.md §6.2, §6.5; the approved mock ui-mock-3/terminal.html): the tabs, + and the way
// to hide it; at the narrow width one menu instead of the tabs. × on a tab is for the pointer; the keyboard has Delete
// and F2, and the tabs say so.
import { useEffect, useLayoutEffect, useRef, type KeyboardEvent } from "react";
import { Icon } from "../icons/Icon";
import { useStore } from "../state/store";
import { visible } from "../text/visible";
import { close, frontTab, hide, isFull, pick, rename, start, terminals, toggle, type Tab } from "./state";
import { fill, W } from "./words";

export const tabId = (key: number) => `tm-tab-${key}`;
const focusTab = (key: number) => requestAnimationFrame(() => document.getElementById(tabId(key))?.focus());

const Dot = () => (
  <span className="tm-dot">
    <span className="visually-hidden">{W.output}: </span>
  </span>
);

/** In the chat's lower right corner: the dock opens and closes under it (UX1). The words of Go to anything, and its key. */
export function CornerButton() {
  const open = useStore(terminals, (s) => s.open);
  return (
    <button
      type="button"
      className="icon-btn icon-btn-sm tm-corner"
      aria-label={W.terminal}
      aria-expanded={open}
      aria-keyshortcuts="Control+`"
      title={`${open ? W.hide : W.terminal} (⌃\`)`}
      onClick={() => void toggle()}
    >
      <Icon name="terminal" />
    </button>
  );
}

export function Bar({ offline }: { offline: boolean }) {
  const s = useStore(terminals, (x) => x);
  const front = frontTab(s);
  const full = isFull(s);
  const another = full ? fill(W.limit, { n: s.info!.max }) : W.another;
  return (
    <div className="tm-bar">
      <div className="tm-tabs" role="tablist" aria-label={W.others}>
        {s.tabs.map((t, i) => (
          <TabButton key={t.key} tab={t} tabs={s.tabs} at={i} front={t.key === s.front} renaming={t.key === s.renaming} />
        ))}
      </div>
      <button type="button" className="icon-btn icon-btn-sm tm-new" aria-label={another} title={another} aria-disabled={full || offline || undefined} onClick={() => !offline && void start()}>
        <Icon name="plus" />
      </button>
      <TabMenu front={front} tabs={s.tabs} open={s.menu} full={full || offline} />
      {s.renaming !== null && <RenameField key={s.renaming} tab={s.tabs.find((t) => t.key === s.renaming)!} />}
      {front?.cut && <span className="tm-cut">{W.cut}</span>}
      <span className="grow" />
      <button type="button" className="icon-btn icon-btn-sm tm-hide" aria-label={W.hide} title={`${W.hide} (⌃\`)`} onClick={() => hide()}>
        <Icon name="x" />
      </button>
    </div>
  );
}

function TabButton({ tab, tabs, at, front, renaming }: { tab: Tab; tabs: Tab[]; at: number; front: boolean; renaming: boolean }) {
  const editName = () => tab.id && terminals.setState({ renaming: tab.key });
  const onKey = (e: KeyboardEvent) => {
    const n = tabs.length;
    const to = { ArrowRight: (at + 1) % n, ArrowLeft: (at + n - 1) % n, Home: 0, End: n - 1 }[e.key];
    if (to !== undefined) {
      e.preventDefault();
      pick(tabs[to]!.key, false);
      focusTab(tabs[to]!.key);
    } else if (e.key === "F2") {
      e.preventDefault();
      editName();
    } else if (e.key === "Delete") void close(tab.key);
  };
  return (
    <button
      type="button"
      role="tab"
      id={tabId(tab.key)}
      className={`tm-tab${renaming ? " tm-renaming" : ""}`}
      aria-selected={front}
      aria-controls="tm-pane"
      aria-keyshortcuts="F2 Delete"
      tabIndex={front ? 0 : -1}
      title={visible(tab.shell) || undefined}
      onClick={() => pick(tab.key, true, false)}
      onDoubleClick={editName}
      onKeyDown={onKey}
    >
      {tab.dot && <Dot />}
      <span className="tm-name">{visible(tab.name)}</span>
      <span
        className="tm-x"
        aria-hidden="true"
        title={W.close}
        onClick={(e) => {
          e.stopPropagation();
          void close(tab.key);
        }}
        onDoubleClick={(e) => e.stopPropagation()}
      >
        <Icon name="x" />
      </span>
    </button>
  );
}

/** Over its tab and not in it: a list of tabs may hold only tabs. */
function RenameField({ tab }: { tab: Tab }) {
  const field = useRef<HTMLInputElement>(null);
  const done = useRef(false);
  useLayoutEffect(() => {
    const over = document.getElementById(tabId(tab.key));
    const el = field.current!;
    const [bar, at] = [el.parentElement!.getBoundingClientRect(), over?.getBoundingClientRect()];
    el.style.setProperty("left", `${(at?.left ?? bar.left) - bar.left}px`);
    el.focus();
    el.select();
  }, [tab.key]);
  const keep = (text: string | null, back: boolean) => {
    if (done.current) return;
    done.current = true;
    void rename(tab.key, text);
    if (back) focusTab(tab.key);
  };
  return (
    <input
      ref={field}
      className="field tm-rename"
      aria-label={W.rename}
      maxLength={40}
      defaultValue={tab.name}
      onKeyDown={(e) => {
        if (e.nativeEvent.isComposing) return;
        if (e.key === "Enter") {
          // or the same key presses the tab it gives the focus to
          e.preventDefault();
          keep(e.currentTarget.value, true);
        } else if (e.key === "Escape") {
          e.stopPropagation();
          keep(null, true);
        }
      }}
      onBlur={(e) => keep(e.currentTarget.value, false)}
    />
  );
}

/** §6.5: the front tab's name opens the others, "New terminal", and the one way to close by touch (proposal 14). */
function TabMenu({ front, tabs, open, full }: { front?: Tab; tabs: Tab[]; open: boolean; full: boolean }) {
  const button = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const shut = () => terminals.setState({ menu: false });
  useEffect(() => {
    if (!open) return;
    menu.current?.querySelector<HTMLElement>('[aria-checked="true"]')?.focus();
    const out = (e: Event) => !menu.current?.contains(e.target as Node) && !button.current?.contains(e.target as Node) && shut();
    document.addEventListener("pointerdown", out);
    // A click in the terminal itself: its document takes the focus and the page hears no click.
    window.addEventListener("blur", shut);
    return () => {
      document.removeEventListener("pointerdown", out);
      window.removeEventListener("blur", shut);
    };
  }, [open]);
  const onKey = (e: KeyboardEvent) => {
    const items = [...menu.current!.querySelectorAll<HTMLElement>("button")];
    const at = items.indexOf(document.activeElement as HTMLElement);
    const to = { ArrowDown: at + 1, ArrowUp: at - 1 + items.length, Home: 0, End: items.length - 1 }[e.key];
    if (to !== undefined) {
      e.preventDefault();
      items[to % items.length]!.focus();
    } else if (e.key === "Escape" || e.key === "Tab") {
      e.preventDefault();
      e.stopPropagation();
      shut();
      button.current?.focus();
    }
  };
  const elsewhere = tabs.some((t) => t.dot && t !== front);
  return (
    <>
      <button ref={button} type="button" className="tm-menu" aria-haspopup="menu" aria-expanded={open} onClick={() => terminals.setState({ menu: !open })}>
        <span className="tm-name">{visible(front?.name ?? W.terminal)}</span>
        {elsewhere && <Dot />}
        <Icon name="chevron-down" className="icon-sm" />
      </button>
      {open && (
        <div ref={menu} className="popover tm-pop" role="menu" aria-label={W.others} onKeyDown={onKey}>
          {tabs.map((t) => (
            <button key={t.key} type="button" className="menu-item" role="menuitemradio" aria-checked={t === front} onClick={() => pick(t.key, true, false)}>
              <span className="tm-check">{t === front ? <Icon name="check" className="icon-sm" /> : t.dot && <Dot />}</span>
              <span className="tm-name">{visible(t.name)}</span>
            </button>
          ))}
          <div className="tm-rule" role="separator" />
          <button type="button" className="menu-item" role="menuitem" aria-disabled={full || undefined} onClick={() => !full && void start()}>
            <span className="tm-check">
              <Icon name="plus" className="icon-sm" />
            </span>
            {W.another}
          </button>
          {front && (
            <button type="button" className="menu-item" role="menuitem" onClick={() => void close(front.key)}>
              <span className="tm-check">
                <Icon name="x" className="icon-sm" />
              </span>
              {W.closeIt}
            </button>
          )}
        </div>
      )}
    </>
  );
}
