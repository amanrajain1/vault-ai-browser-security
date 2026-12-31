import { invoke } from "@tauri-apps/api/core";
import { setChromeExpanded } from "./browser";
import { closePalette } from "./palette";
import { createStore } from "./store";
import type { HistoryEntry } from "./browser";

/* The Library: a full-window chrome overlay (same expand mechanism as Settings)
 * that surfaces the user's own data — History and Bookmarks — as native trusted
 * UI over the SQLite core. Deliberately NOT a web page (no vault:// origin): web
 * content never sees any of this. */

export type LibraryTab = "history" | "bookmarks" | "passwords";

export const libraryStore = createStore<{ open: boolean; tab: LibraryTab }>({
  open: false,
  tab: "history",
});

export function openLibrary(tab: LibraryTab = "history") {
  closePalette();
  void setChromeExpanded(true);
  libraryStore.set({ open: true, tab });
}

export function closeLibrary() {
  if (!libraryStore.get().open) return;
  libraryStore.set({ open: false });
  void setChromeExpanded(false);
}

// ---- History data ---------------------------------------------------------

export const listHistory = (query = "", limit = 500) =>
  invoke<HistoryEntry[]>("list_history", { query, limit });

export const deleteHistoryEntry = (id: number) =>
  invoke("delete_history_entry", { id });

/** since = Unix seconds cutoff; rows with visited_at >= since are removed.
 * Pass 0 (or omit) to clear everything. */
export const clearHistory = (since = 0) =>
  invoke<number>("clear_history", { since });

/** Clear the WebView2 browsing data all tabs share (cookies / disk cache / DOM
 * storage). Separate from history, which lives in SQLite. */
export const clearBrowsingData = (
  cookies: boolean,
  cache: boolean,
  storage: boolean,
) => invoke("clear_browsing_data", { cookies, cache, storage });
