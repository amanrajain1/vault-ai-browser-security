import { setChromeExpanded } from "./browser";
import { createStore } from "./store";

/* The palette lives in the chrome webview, which must expand to cover the whole
 * window while it's open (sibling tab webviews are opaque). open/close keep the
 * React state and the native chrome geometry in sync. */
export const paletteStore = createStore<{ open: boolean }>({ open: false });

export function openPalette() {
  if (paletteStore.get().open) return;
  void setChromeExpanded(true);
  paletteStore.set({ open: true });
}

export function closePalette() {
  if (!paletteStore.get().open) return;
  paletteStore.set({ open: false });
  void setChromeExpanded(false);
}

export function togglePalette() {
  if (paletteStore.get().open) closePalette();
  else openPalette();
}
