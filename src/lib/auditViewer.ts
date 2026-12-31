import { setChromeExpanded } from "./browser";
import { closePalette } from "./palette";
import { createStore } from "./store";

/* The audit viewer is a full-window overlay in the chrome webview, using the
 * same expand mechanism as the settings page and command palette (only one
 * overlay open at a time). Opened by Ctrl+Shift+A. */
export const auditViewerStore = createStore<{ open: boolean }>({ open: false });

export function openAuditViewer() {
  closePalette();
  void setChromeExpanded(true);
  auditViewerStore.set({ open: true });
}

export function closeAuditViewer() {
  if (!auditViewerStore.get().open) return;
  auditViewerStore.set({ open: false });
  void setChromeExpanded(false);
}

export function toggleAuditViewer() {
  if (auditViewerStore.get().open) closeAuditViewer();
  else openAuditViewer();
}
