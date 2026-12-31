import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { loadSettings, searchUrlFor } from "./settings";
import { createStore } from "./store";
import type { TabsSnapshot } from "./types";

export const tabsStore = createStore<TabsSnapshot>({
  tabs: [],
  groups: [],
  active: null,
});

export type ShortcutAction =
  | "new-tab"
  | "close-tab"
  | "next-tab"
  | "prev-tab"
  | "palette"
  | "address"
  | "sidebar"
  | "audit"
  | "library"
  | "reload";

type ShortcutHandler = (action: ShortcutAction) => void;
let shortcutHandler: ShortcutHandler = () => {};
export function onShortcut(handler: ShortcutHandler) {
  shortcutHandler = handler;
}

/** Turn address-bar input into a navigable URL: URL as-is, bare domain → https, else search. */
export function normalizeInput(raw: string): string {
  const input = raw.trim();
  if (/^https?:\/\//i.test(input)) return input;
  if (/^about:blank$/i.test(input)) return input;
  const domainLike =
    !input.includes(" ") &&
    (input.includes(".") || input.startsWith("localhost"));
  if (domainLike) return `https://${input}`;
  return searchUrlFor(input);
}

export const createTab = (url?: string) =>
  invoke<string>("create_tab", { url: url ?? null });
export const closeTab = (id: string) => invoke("close_tab", { id });
export const activateTab = (id: string) => invoke("activate_tab", { id });

// ---- Tab groups ----------------------------------------------------------
export const createGroup = (tabId?: string) =>
  invoke<string>("create_group", { tabId: tabId ?? null });
export const setTabGroup = (tabId: string, groupId: string | null) =>
  invoke("set_tab_group", { tabId, groupId });
export const updateGroup = (
  groupId: string,
  patch: { name?: string; color?: string; collapsed?: boolean },
) =>
  invoke("update_group", {
    groupId,
    name: patch.name ?? null,
    color: patch.color ?? null,
    collapsed: patch.collapsed ?? null,
  });
export const removeGroup = (groupId: string) =>
  invoke("remove_group", { groupId });
export const navigate = (id: string, input: string) =>
  invoke("navigate", { id, url: normalizeInput(input) }).catch((e) =>
    logToCore(`navigate failed: ${e}`),
  );
export const goBack = (id: string) => invoke("go_back", { id });
export const goForward = (id: string) => invoke("go_forward", { id });
export const reloadTab = (id: string) => invoke("reload_tab", { id });
export const reorderTabs = (order: string[]) =>
  invoke("reorder_tabs", { order });

export function setChromeHeight(height: number) {
  return invoke("set_chrome_height", { height });
}

/** Expand the chrome webview over the whole window (for overlays) or restore. */
export function setChromeExpanded(expanded: boolean) {
  return invoke("set_chrome_expanded", { expanded });
}

/** Navigate the active tab to input, or open a new tab if none exists. */
export async function openInput(input: string) {
  const { active } = tabsStore.get();
  if (active) await navigate(active, input);
  else await createTab(normalizeInput(input));
}

/** Log a chrome-side diagnostic to the devtools console. (No IPC — the
 * dev-only chrome_log bridge was removed for shipping.) */
export function logToCore(message: string) {
  console.debug("[vault]", message);
}

export interface HistoryEntry {
  id: number;
  url: string;
  title: string;
  visited_at: number;
}

export function searchHistory(query: string, limit = 50) {
  return invoke<HistoryEntry[]>("search_history", { query, limit });
}

export interface SemanticHit extends HistoryEntry {
  score: number;
}

/** Semantic (vector) history search — ranks by relevance/meaning, on-device. */
export function searchHistorySemantic(query: string, limit = 8) {
  return invoke<SemanticHit[]>("search_history_semantic", { query, limit });
}

export interface PageExtract {
  tabId: string;
  url: string;
  title: string;
  text: string;
  /** Hidden-content markers for the tripwire (not sent to the model). */
  hidden?: string;
  /** True when the site's per-origin AI policy blocked extraction (item 18). */
  blocked?: boolean;
}

/** Per-site AI policy (item 18): may this URL's origin be sent to the AI? */
export function getSitePolicy(url: string): Promise<boolean> {
  return invoke<boolean>("get_site_policy", { url });
}

export function setSitePolicy(url: string, allowed: boolean): Promise<void> {
  return invoke("set_site_policy", { url, allowed });
}

/** Ask the active tab to extract its readable text (Zone 3 → Zone 2 as DATA).
 * Resolves with the extract, or null if there's no tab / it times out. */
export function extractActivePage(): Promise<PageExtract | null> {
  const { active } = tabsStore.get();
  if (!active) return Promise.resolve(null);
  return extractTabs([active]).then((rs) => rs[0] ?? null);
}

/** Extract readable text from an explicit set of tabs (brief item 9,
 * chat-with-tabs). Fires `request_page_extract` per tab and collects each
 * `page:text` event, matching on `tabId`. Never auto-includes tabs — the
 * caller passes exactly the tabs the user checked. Times out per batch so a
 * hung page can't block the others; returns whatever arrived in tab order. */
export function extractTabs(ids: string[]): Promise<PageExtract[]> {
  if (ids.length === 0) return Promise.resolve([]);
  const wanted = new Set(ids);
  const got = new Map<string, PageExtract>();
  return new Promise((resolve) => {
    let done = false;
    const finish = () => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      void unlisten.then((off) => off());
      // Preserve the caller's order; drop tabs that never reported.
      resolve(ids.map((id) => got.get(id)).filter((v): v is PageExtract => !!v));
    };
    const unlisten = listen<PageExtract>("page:text", (e) => {
      if (wanted.has(e.payload.tabId) && !got.has(e.payload.tabId)) {
        got.set(e.payload.tabId, e.payload);
        if (got.size === wanted.size) finish();
      }
    });
    const timer = setTimeout(finish, 4000);
    for (const id of ids) void invoke("request_page_extract", { id });
  });
}

let initialized = false;
export async function initBrowser(barEl: HTMLElement) {
  if (initialized) return;
  initialized = true;

  try {
    await listen<TabsSnapshot>("tabs:changed", (e) => {
      tabsStore.set(e.payload);
    });
    await listen<ShortcutAction>("shortcut", (e) => {
      shortcutHandler(e.payload);
    });
    logToCore("init: event listeners registered");
    void loadSettings();

    const reportHeight = () => {
      setChromeHeight(barEl.offsetHeight).catch((e) =>
        logToCore(`set_chrome_height failed: ${e}`),
      );
    };
    new ResizeObserver(reportHeight).observe(barEl);
    reportHeight();

    // Bar height must be known before the first tab is created.
    const snapshot = await invoke<TabsSnapshot>("list_tabs");
    logToCore(`init: list_tabs -> ${snapshot.tabs.length} tabs`);
    tabsStore.set(snapshot);
    if (snapshot.tabs.length === 0) {
      const id = await createTab();
      logToCore(`init: created first tab ${id}`);
    }
  } catch (e) {
    logToCore(`init FAILED: ${e}`);
    throw e;
  }
}
