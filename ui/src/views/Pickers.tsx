// Model and thinking picker, agent picker, mode menu (UI-DESIGN-2 §6.6, §4.6): small dialogs over the composer row,
// rows with a tick, the name and its line. Esc or a press outside closes and gives the focus back to the button that
// opened them; every choice is a button with its words. Models of a provider this page saw fail for a missing key
// say so (FirstRun.tsx `keyless`). The model picker (UIB1, after Hermes's): search first, Favourites, Recent, then
// one group per provider, each row named by the model (`Sonnet 5.5`) with a star; one thinking control for the
// model in use that applies at once.
import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import type { AgentInfo, ModelChoice, PermissionMode, Settings } from "../gen";
import { keyless } from "../dialogs/FirstRun";
import { Icon } from "../icons/Icon";
import { app, levels, levelWord, MODE_WORDS, modeCycle, type Level } from "../state/app";
import { findModel, isFavorite, modelName, modelSections, providerName, recentModels, toggleFavorite } from "../state/models";
import { slot, useStore } from "../state/store";
import { controller } from "../start";
import { visible } from "../text/visible";
import { HOME_WORDS } from "../state/home";
import { places } from "../state/places";
import { MODE_NAMES, modesHere } from "./Composer";

/** Room between the top of the window and the box the popover stands on (it is placed `bottom: 100%` of it), less
 * a margin: a popover above the composer never runs off the top (T46-003: the empty chat's composer sits mid-page).
 * Set through the CSSOM, which the CSP allows. */
export function fitAbove(box: HTMLElement | null) {
  const top = (box?.offsetParent as HTMLElement | null)?.getBoundingClientRect().top;
  if (box && top !== undefined && top > 0) box.style.setProperty("--room", `${Math.max(160, Math.floor(top - 16))}px`);
}

function Popover({ label, className, first, children }: { label: string; className: string; first?: string; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  // Read while rendering, before the focus moves in: the button that opened it gets the focus back.
  const [opener] = useState(() => document.activeElement);
  useLayoutEffect(() => fitAbove(box.current), []);
  useEffect(() => {
    (box.current?.querySelector(first ?? "[aria-pressed=true], button, input") as HTMLElement | null)?.focus();
    box.current?.querySelector("[aria-current=true]")?.scrollIntoView?.({ block: "center" });
    const outside = (e: PointerEvent) => {
      const target = e.target as Node;
      if (!box.current?.contains(target) && !(opener as Node | null)?.contains(target)) app.setState({ panel: null });
    };
    // Esc closes it wherever the focus is (also before the focus has moved in).
    const escape = (e: globalThis.KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      app.setState({ panel: null });
    };
    // The focus leaving it (Tab past its last control, a screen reader's jump) closes it too (T46-005).
    const left = (e: FocusEvent) => {
      const to = e.relatedTarget as Node | null;
      if (to && !box.current?.contains(to) && !(opener as Node | null)?.contains(to)) app.setState({ panel: null });
    };
    const node = box.current;
    document.addEventListener("pointerdown", outside);
    document.addEventListener("keydown", escape);
    node?.addEventListener("focusout", left);
    return () => {
      document.removeEventListener("pointerdown", outside);
      document.removeEventListener("keydown", escape);
      node?.removeEventListener("focusout", left);
      (opener as HTMLElement | null)?.focus?.();
    };
  }, [opener, first]);
  return (
    <div ref={box} className={`popover ${className}`} role="dialog" aria-label={label}>
      <div className="popover-scroll">{children}</div>
    </div>
  );
}

const windowText = (n: number) => (n ? `${Math.round(n / 1000)}k context` : "context unknown");

/** The level a model shows for the session's settings (`high` when it does not offer that one). */
export function shownLevel(model: ModelChoice, settings?: Settings): Level {
  const current = { thinking: settings?.thinking ?? true, budget: settings?.reasoning_budget ?? null };
  return levels(model).some((l) => l.thinking === current.thinking && l.budget === current.budget)
    ? current
    : { thinking: true, budget: null };
}

const Tick = () => <Icon name="check" className="tick" />;

/** ↑ ↓ between the rows' model buttons (and from the search into them), → to a row's star and ← back. */
function moveInList(e: KeyboardEvent<HTMLElement>) {
  const box = e.currentTarget.closest(".picker");
  const rows = [...(box?.querySelectorAll<HTMLElement>(".picker-row > .pick-model") ?? [])];
  const target = e.target as HTMLElement;
  const at = rows.indexOf(target.closest(".picker-row")?.querySelector<HTMLElement>(".pick-model") ?? target);
  const go = (el: HTMLElement | null | undefined) => {
    if (!el) return;
    e.preventDefault();
    el.focus();
  };
  if (e.key === "ArrowDown") go(rows[at + 1]);
  else if (e.key === "ArrowUp") go(at <= 0 ? box?.querySelector<HTMLElement>(".picker-search input") : rows[at - 1]);
  else if (e.key === "Home" && at >= 0) go(rows[0]);
  else if (e.key === "End" && at >= 0) go(rows[rows.length - 1]);
  else if (e.key === "ArrowRight" && target.classList.contains("pick-model")) go(target.parentElement?.querySelector<HTMLElement>(".star"));
  else if (e.key === "ArrowLeft" && target.classList.contains("star")) go(target.parentElement?.querySelector<HTMLElement>(".pick-model"));
}

export function ModelPicker({ models, settings }: { models: ModelChoice[]; settings?: Settings }) {
  const [query, setQuery] = useState("");
  const blocks = useStore(slot, (s) => s.blocks);
  const favorites = useStore(app, (s) => s.favorites);
  const sessions = useStore(app, (s) => s.sessions);
  useEffect(() => void controller?.refreshModels(), []);
  const noKey = keyless(blocks, models, settings);
  const current = findModel(models, settings?.model);
  const sections = modelSections(models, favorites, recentModels(models, sessions), query);
  const level = current ? shownLevel(current, settings) : null;
  const set = (id: string, m: ModelChoice, l: Level | null) =>
    void controller?.op({
      type: "set_model",
      model: id,
      thinking: m.reasoning && l ? l.thinking : null,
      reasoning_budget: m.reasoning && l?.thinking ? l.budget : null,
    });
  const pick = (m: ModelChoice) => {
    app.setState({ panel: null });
    // The thinking level in use carries over when the new model offers it.
    if (m !== current) set(m.id, m, shownLevel(m, settings));
  };
  const head = (s: { title: string; models: ModelChoice[] }) => s.title === "Favourites" || s.title === "Recent";
  return (
    <Popover label="Model and thinking" className="picker" first=".picker-search input">
      <label className="picker-search">
        <Icon name="search" />
        <input
          type="search"
          placeholder="Search models or providers"
          aria-label="Search models"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              const first = sections[0]?.models[0];
              if (first) pick(first);
            } else moveInList(e);
          }}
        />
      </label>
      {models.length === 0 && <p className="picker-meta picker-note">No models listed.</p>}
      {models.length > 0 && sections.length === 0 && <p className="picker-meta picker-note">No model matches.</p>}
      {settings && !current && models.length > 0 && !query && (
        <p className="picker-meta picker-note">In use: {visible(settings.model)} (not in this list)</p>
      )}
      <div className="picker-sections" onKeyDown={moveInList}>
        {sections.map((s, si) => (
          <section key={`${s.title}-${si}`} className="picker-section" aria-labelledby={`picker-h-${si}`}>
            <h3 className="menu-label" id={`picker-h-${si}`}>
              {s.title === "Favourites" && <Icon name="star" className="icon-sm" />}
              {s.title}
            </h3>
            <ul className="picker-list">
              {s.models.map((m) => {
                const missing = noKey.get(m.provider);
                const name = modelName(m);
                const starred = isFavorite(favorites, m);
                const meta = missing
                  ? "No key yet: Settings › Providers and keys adds one"
                  : [head(s) ? providerName(m.provider) : "", windowText(m.context_window), m.reasoning ? "thinks" : "", m.images == null ? "" : m.images ? "sees pictures" : "cannot see pictures", m.note ? visible(m.note) : ""]
                      .filter(Boolean)
                      .join(" · ");
                return (
                  <li key={m.id} className={missing ? "picker-row no-key" : "picker-row"}>
                    <button
                      type="button"
                      className="pick-model"
                      aria-pressed={m === current}
                      aria-current={m === current ? "true" : undefined}
                      title={visible(m.id)}
                      onClick={() => pick(m)}
                    >
                      <Tick />
                      <span className="picker-name">{name}</span>
                      <span className="picker-meta">{meta}</span>
                    </button>
                    <button
                      type="button"
                      className="star"
                      aria-pressed={starred}
                      aria-label={`Favourite: ${name}`}
                      title={starred ? "Remove from favourites" : "Add to favourites (saved in your settings)"}
                      onClick={(e) => void toggleFavorite(m, e.nativeEvent)}
                    >
                      <Icon name="star" />
                    </button>
                  </li>
                );
              })}
            </ul>
          </section>
        ))}
      </div>
      {current && level && levels(current).length > 0 && (
        <div className="picker-thinking">
          <span className="picker-meta" id="picker-thinking-label">
            Thinking for {modelName(current)}
          </span>
          <div className="levels" role="group" aria-labelledby="picker-thinking-label">
            {levels(current).map((l) => {
              const on = l.thinking === level.thinking && l.budget === level.budget;
              return (
                <button key={levelWord(l)} type="button" aria-pressed={on} onClick={() => !on && settings && set(settings.model, current, l)}>
                  {levelWord(l)}
                </button>
              );
            })}
          </div>
        </div>
      )}
    </Popover>
  );
}

export function AgentPicker({ agents, current }: { agents: AgentInfo[]; current?: string }) {
  return (
    <Popover label="Agent" className="agent-menu">
      <ul className="picker-list">
        {agents.map((a) => (
          <li key={a.name} className="picker-row">
            <button
              type="button"
              aria-pressed={a.name === current}
              onClick={() => {
                app.setState({ panel: null });
                void controller?.op({ type: "set_agent", name: a.name });
              }}
            >
              <Tick />
              <span className="picker-name">{visible(a.name)}</span>
              {a.description && <span className="picker-meta">{visible(a.description)}</span>}
            </button>
          </li>
        ))}
      </ul>
    </Popover>
  );
}

export function ModeMenu({ mode, yolo }: { mode?: PermissionMode; yolo: boolean }) {
  const noFolder = useStore(places, (s) => s.noFolder);
  const able = modesHere(yolo, noFolder);
  return (
    <Popover label="Mode" className="mode-menu">
      <ul className="picker-list">
        {modeCycle(yolo && !noFolder).map((m) => (
          <li key={m} className="picker-row">
            <button
              type="button"
              aria-pressed={m === mode}
              disabled={!able.includes(m)}
              onClick={() => {
                app.setState({ panel: null });
                void controller?.op({ type: "set_mode", mode: m, approve: null });
              }}
            >
              <Tick />
              <span className={m === "yolo" ? "picker-name yolo" : "picker-name"}>{MODE_NAMES[m]}</span>
              <span className="picker-meta">{able.includes(m) ? MODE_WORDS[m].line : HOME_WORDS.needs(MODE_WORDS[m].line)}</span>
            </button>
          </li>
        ))}
      </ul>
      <p className="popover-cap">
        Every mode still asks before project code runs for the first time and before a repeated failing call.{" "}
        <kbd className="key">⇧⇥</kbd> cycles.
      </p>
    </Popover>
  );
}
