import { invoke } from "@tauri-apps/api/core";
import { createStore } from "./store";
import { tabsStore } from "./browser";

export interface Bookmark {
  id: number;
  url: string;
  title: string;
  favicon: string;
  folder: string;
  created_at: number;
}

export const addBookmark = (
  url: string,
  title: string,
  favicon?: string | null,
  folder?: string,
) => invoke("add_bookmark", { url, title, favicon: favicon ?? null, folder: folder ?? null });

export const removeBookmark = (url: string) =>
  invoke("remove_bookmark", { url });

export const listBookmarks = () => invoke<Bookmark[]>("list_bookmarks");

export const isBookmarked = (url: string) =>
  invoke<boolean>("is_bookmarked", { url });

/* Tracks whether the *active tab's* URL is bookmarked, so the address-bar star
 * can render filled/empty. Kept as its own tiny store (not folded into tabs)
 * because it's a derived, async lookup. */
export const bookmarkStore = createStore<{ url: string; bookmarked: boolean }>({
  url: "",
  bookmarked: false,
});

/** Re-check the active tab's bookmark state (called when the active URL changes
 * and after a toggle). */
export async function refreshBookmarkState() {
  const { tabs, active } = tabsStore.get();
  const tab = tabs.find((t) => t.id === active);
  const url = tab && tab.url !== "about:blank" ? tab.url : "";
  if (!url) {
    bookmarkStore.set({ url: "", bookmarked: false });
    return;
  }
  try {
    const bookmarked = await isBookmarked(url);
    bookmarkStore.set({ url, bookmarked });
  } catch {
    bookmarkStore.set({ url, bookmarked: false });
  }
}

/** Toggle the active tab's bookmark. */
export async function toggleActiveBookmark() {
  const { tabs, active } = tabsStore.get();
  const tab = tabs.find((t) => t.id === active);
  if (!tab || tab.url === "about:blank") return;
  const { bookmarked } = bookmarkStore.get();
  if (bookmarked) await removeBookmark(tab.url);
  else await addBookmark(tab.url, tab.title || tab.url, tab.favicon);
  await refreshBookmarkState();
}
