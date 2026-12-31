import { setChromeExpanded } from "./browser";
import { closePalette } from "./palette";
import { createStore } from "./store";

/* First-run welcome tour. Full-window chrome overlay, same expand mechanism as
 * the command palette / settings. "Seen" is persisted in localStorage, which is
 * empty on a fresh install — so the tour shows exactly once, on the first launch
 * after setup, and never again (bump the key suffix to re-show after a redesign). */

const SEEN_KEY = "vault.tour.seen.v1";

export const onboardingStore = createStore<{ open: boolean; step: number }>({
  open: false,
  step: 0,
});

export function openTour() {
  closePalette();
  void setChromeExpanded(true);
  onboardingStore.set({ open: true, step: 0 });
}

export function nextStep() {
  onboardingStore.set((s) => ({ step: s.step + 1 }));
}

export function prevStep() {
  onboardingStore.set((s) => ({ step: Math.max(0, s.step - 1) }));
}

export function finishTour() {
  if (!onboardingStore.get().open) return;
  try {
    localStorage.setItem(SEEN_KEY, "1");
  } catch {
    /* private mode / storage disabled — worst case the tour shows again */
  }
  onboardingStore.set({ open: false, step: 0 });
  void setChromeExpanded(false);
}

/** Show the tour once, on the first launch after install. */
export function maybeStartTour() {
  let seen = false;
  try {
    seen = localStorage.getItem(SEEN_KEY) === "1";
  } catch {
    seen = false;
  }
  if (!seen) openTour();
}
