import { useSyncExternalStore } from "react";

/* Minimal external store — deliberately dependency-free (working agreement:
 * boring > clever). State object is replaced wholesale on set(), so selectors
 * that return direct references stay referentially stable. */
export function createStore<T extends object>(initial: T) {
  let state = initial;
  const listeners = new Set<() => void>();
  return {
    get: () => state,
    set(partial: Partial<T> | ((s: T) => Partial<T>)) {
      const patch = typeof partial === "function" ? partial(state) : partial;
      state = { ...state, ...patch };
      listeners.forEach((l) => l());
    },
    subscribe(l: () => void) {
      listeners.add(l);
      return () => listeners.delete(l);
    },
  };
}

export function useStore<T extends object>(store: {
  get: () => T;
  subscribe: (l: () => void) => () => void;
}): T {
  return useSyncExternalStore(store.subscribe, store.get);
}
