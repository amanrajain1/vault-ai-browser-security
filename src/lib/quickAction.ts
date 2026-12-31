import { listen } from "@tauri-apps/api/event";
import { openSidebar } from "./sidebar";
import { createStore } from "./store";

/** A selection quick-action forwarded from a tab's in-page menu (brief item 10).
 * The tab reports `{action, text}` via the self-scoped `report_selection`
 * command; Rust emits `selection:action`. We stash it here (bumping `seq` so
 * repeats of the same action re-fire) and open the sidebar to run it. The text
 * is Zone-3 DATA — the sidebar wraps it in a fenced envelope, never as an
 * instruction. */
export interface QuickAction {
  action: string;
  text: string;
  /** Monotonic so the Sidebar effect re-runs even on identical action+text. */
  seq: number;
}

export const quickActionStore = createStore<{ pending: QuickAction | null }>({
  pending: null,
});

/** Consume the pending action (returns it once, then clears it). */
export function takeQuickAction(): QuickAction | null {
  const { pending } = quickActionStore.get();
  if (pending) quickActionStore.set({ pending: null });
  return pending;
}

let seq = 0;
let initialized = false;

/** Wire the `selection:action` event → open sidebar + queue the action. */
export async function initQuickActions() {
  if (initialized) return;
  initialized = true;
  await listen<{ action: string; text: string }>("selection:action", (e) => {
    const { action, text } = e.payload;
    if (!action || !text || !text.trim()) return;
    quickActionStore.set({ pending: { action, text, seq: ++seq } });
    openSidebar();
  });
}
