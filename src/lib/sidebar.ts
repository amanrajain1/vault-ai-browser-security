import { invoke } from "@tauri-apps/api/core";
import { createStore } from "./store";

/** Width of the AI sidebar in CSS px; shared with the native layout inset. */
export const SIDEBAR_WIDTH = 380;

export const sidebarStore = createStore<{ open: boolean }>({ open: false });

function setSidebarWidth(width: number) {
  return invoke("set_sidebar_width", { width }).catch(() => {});
}

export function openSidebar() {
  if (sidebarStore.get().open) return;
  sidebarStore.set({ open: true });
  void setSidebarWidth(SIDEBAR_WIDTH);
}

export function closeSidebar() {
  if (!sidebarStore.get().open) return;
  sidebarStore.set({ open: false });
  void setSidebarWidth(0);
}

export function toggleSidebar() {
  if (sidebarStore.get().open) closeSidebar();
  else openSidebar();
}
