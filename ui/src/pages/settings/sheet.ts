// The one entry sheet or new-entry form open (map-SETTINGS §3 S): Settings.tsx draws it in place of the section's body
// and it closes when the person leaves the section. A later section opens its own without touching Settings.tsx.
import type { ComponentType } from "react";
import { pages, type SettingsTab } from "../../state/dialogs";
import { createStore, useStore } from "../../state/store";
import type { ControlEnv } from "./controls";

export interface SheetProps {
  env: ControlEnv;
  blocked: string | null;
}

export const sheetView = createStore<{ open: { section: SettingsTab; View: ComponentType<SheetProps> } | null; draft: Record<string, unknown> }>({ open: null, draft: {} });

export const openSheet = (section: SettingsTab, View: ComponentType<SheetProps>) => sheetView.setState({ open: { section, View }, draft: {} });
export const closeSheet = () => sheetView.setState({ open: null, draft: {} });

pages.subscribe(() => {
  const p = pages.getState();
  const open = sheetView.getState().open;
  if (open && (p.page !== "settings" || p.tab !== open.section)) closeSheet();
});

/** State of a sheet kept outside it: the host's confirmation takes its place, and it comes back as it was. */
export function useDraft<T>(key: string, initial: T): [T, (value: T) => void] {
  const kept = useStore(sheetView, (s) => s.draft[key]) as T | undefined;
  return [kept ?? initial, (value) => sheetView.setState((s) => ({ ...s, draft: { ...s.draft, [key]: value } }))];
}
