import { setChromeExpanded } from "./browser";
import { closePalette } from "./palette";
import { createStore } from "./store";

/* The settings page is a full-window overlay in the chrome webview, same
 * expand mechanism as the command palette. Only one overlay is open at a time. */
export const settingsPanelStore = createStore<{ open: boolean }>({
  open: false,
});

export function openSettings() {
  closePalette();
  void setChromeExpanded(true);
  settingsPanelStore.set({ open: true });
}

export function closeSettings() {
  if (!settingsPanelStore.get().open) return;
  settingsPanelStore.set({ open: false });
  void setChromeExpanded(false);
}
