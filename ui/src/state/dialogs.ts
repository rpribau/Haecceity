// Asks and pages (UI7d): what kind of card an ask is, the reply each button sends, the words for every refusal the
// host can send, and the open Capabilities page or Evidence drawer. The host is the gate (UI3); these helpers only
// make sure the page sends what the person chose, once.
import type { PermissionMode, PermissionReply, PermissionRequest, TrustRefusal } from "../gen";
import { inApp } from "../wire/app";
import { RpcError } from "../wire/client";
import { createStore } from "./store";

export type AskKind = "permission" | "plan" | "question";

/** `exit_plan` is the plan card, `ask_user` the question card, anything else a permission card (UI-DECISIONS S4-S6). */
export function askKind(request: PermissionRequest): AskKind {
  if (request.permission === "exit_plan") return "plan";
  if (request.permission === "ask_user") return "question";
  return "permission";
}

const meta = (request: PermissionRequest): Record<string, unknown> =>
  request.metadata && typeof request.metadata === "object" && !Array.isArray(request.metadata)
    ? (request.metadata as Record<string, unknown>)
    : {};

/** A string field of the ask's metadata (model or project text: the caller shows it through `visible`). */
export function metaText(request: PermissionRequest, key: string): string | null {
  const v = meta(request)[key];
  return typeof v === "string" ? v : null;
}

/** What runs that the patterns do not say (T44-001), drawn whole on the card: the command the host attached (a bash
 * ask's own, or the one behind a forced file ask), or an MCP call's arguments. `null` when the patterns are the whole
 * of it. Model text: the caller shows it through `visibleLines`. */
export function askRuns(request: PermissionRequest): string | null {
  const command = metaText(request, "command");
  if (command !== null) return command.trim() === request.patterns.join("\n").trim() ? null : command;
  const m = meta(request);
  return m.mcp && m.arguments !== undefined ? JSON.stringify(m.arguments, null, 2) : null;
}

/** The question's options: strings only, at most 4, as the TUI (`question_options`). */
export function questionOptions(request: PermissionRequest): string[] {
  const options = meta(request).options;
  return Array.isArray(options) ? options.filter((o): o is string => typeof o === "string").slice(0, 4) : [];
}

/** What a card's button sends. Answering a question approves nothing: it is a `Reject` carrying the answer. */
export type CardChoice =
  | { kind: "reply"; reply: PermissionReply }
  | { kind: "plan"; mode: PermissionMode };

const REFUSAL: Record<TrustRefusal, string> = {
  not_paired: "This browser is not paired with hae serve, so it cannot decide trust. Open a new link from hae serve.",
  no_trust_capability: "This connection cannot decide trust. Reload the page.",
  trust_list_required: "The trust list was not loaded in this window. It has been loaded again: review the item.",
  too_soon: "That was too soon after the list loaded. Read the details, then decide again.",
  stale_hash: "This item changed while you were looking. Review it again.",
};

/** Plain words for a refused card or trust decision (WIRE §7, UI3 notes). */
export function refusalText(error: unknown): string {
  if (error instanceof RpcError) {
    const data = (error.data ?? {}) as { reason?: string };
    switch (error.code) {
      case -32014:
        return "Answered in another window.";
      case -32020:
        return REFUSAL[data.reason as TrustRefusal] ?? `Trust decision refused: ${error.message}`;
      case -32009:
        return data.reason === "not_entitled"
          ? "This window cannot answer: the session belongs to another client."
          : error.message;
      case -32008:
        return inApp ? "YOLO is not offered in the app." : "YOLO is off: hae serve was started without --yolo.";
      case -32004:
        return "This session is no longer open here. Reload the page.";
    }
    return error.message;
  }
  return error instanceof Error ? error.message : String(error);
}

/** The places of design 2 (UI-DESIGN-2 §5). The palette is an overlay, not a place. */
/** `setup`: the guided set-up of a model (0.3.1 FR4), opened by itself when `initialize` says `setup_needed`. */
export type Page = "chat" | "knowledge" | "team" | "review" | "settings" | "setup";
/** The sections of Settings (SETTINGS-UI.md §9.0; the rail's order and groups are pages/settings/rows/index.ts). */
export const SETTINGS_SECTIONS = [
  "overview", "models", "providers", "permissions", "isolation", "connections", "skills", "web", "knowledge", "memory",
  "team", "appearance", "about", "verify", "agents", "code", "terminal", "server", "layers",
] as const;
export type SettingsTab = (typeof SETTINGS_SECTIONS)[number];
/** The 0.2 names that bare `/trust`, `/mcp`, `/skills`, `/memory`, `/knowledge` name. */
export type LegacyPage = "trust" | "mcp" | "skills" | "memory" | "knowledge";

/** Where each old name lands now. */
export const LEGACY: Record<LegacyPage, { page: Page; tab: SettingsTab | null }> = {
  trust: { page: "review", tab: null },
  mcp: { page: "settings", tab: "connections" },
  skills: { page: "settings", tab: "skills" },
  memory: { page: "settings", tab: "memory" },
  knowledge: { page: "knowledge", tab: null },
};

export interface PagesState {
  /** The open place. Anything but the chat is opened only from a person's action (UI.md §4.2 rule 1). */
  page: Page;
  /** The Settings section; null outside Settings. */
  tab: SettingsTab | null;
  /** The knowledge node to open in place; null is the map. */
  node: string | null;
  /** Ask ids this window answered: one that disappears otherwise was answered in another window. */
  mine: string[];
}

export const pages = createStore<PagesState>({ page: "chat", tab: null, node: null, mine: [] });

/** Opens a place; an old Capabilities name maps onto its new place (`trust` → Review, `mcp` → Settings ›
 * Connections …); null is the chat. Settings without a section opens Overview. */
export function openPage(page: Page | LegacyPage | null, tab?: SettingsTab): void {
  const to = page === null ? { page: "chat" as const, tab: null } : page in LEGACY ? LEGACY[page as LegacyPage] : { page: page as Page, tab: null };
  const sub = to.page === "settings" ? (tab ?? to.tab ?? "overview") : null;
  pages.setState((s) => ({ ...s, page: to.page, tab: sub, node: null }));
}

/** Opens the knowledge explorer on one node (palette, the outcome's links, Show in map). A person's action only. */
export function openNode(key: string): void {
  pages.setState((s) => ({ ...s, page: "knowledge", tab: null, node: key }));
}

export function markMine(id: string): void {
  pages.setState((s) => ({ ...s, mine: s.mine.concat(id).slice(-50) }));
}
