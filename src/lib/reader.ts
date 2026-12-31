import { extractActivePage, setChromeExpanded, tabsStore } from "./browser";
import { closePalette } from "./palette";
import { createStore } from "./store";

/* Reader mode (brief §5.4 #20): a clean, distraction-free view of the active
 * page's readable text. Reuses the SAME extraction pipeline as chat-with-page
 * (request_page_extract) — no new Rust. Full-window chrome overlay, same expand
 * mechanism as the palette / settings / audit viewer. */

export interface ReaderState {
  open: boolean;
  loading: boolean;
  title: string;
  url: string;
  text: string;
}

export const readerStore = createStore<ReaderState>({
  open: false,
  loading: false,
  title: "",
  url: "",
  text: "",
});

export async function openReader() {
  if (readerStore.get().open) return;
  closePalette();
  void setChromeExpanded(true);
  const active = tabsStore.get().active;
  readerStore.set({ open: true, loading: true, title: "", url: "", text: "" });
  if (!active) {
    readerStore.set({ loading: false });
    return;
  }
  const extract = await extractActivePage();
  // Only apply if reader is still open and we got something.
  if (!readerStore.get().open) return;
  if (extract) {
    readerStore.set({
      loading: false,
      title: extract.title,
      url: extract.url,
      text: extract.text,
    });
  } else {
    readerStore.set({ loading: false });
  }
}

export function closeReader() {
  if (!readerStore.get().open) return;
  readerStore.set({ open: false });
  void setChromeExpanded(false);
}

export function toggleReader() {
  if (readerStore.get().open) closeReader();
  else void openReader();
}
