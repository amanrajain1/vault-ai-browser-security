import {
  activateTab,
  closeTab,
  createGroup,
  createTab,
  normalizeInput,
  openInput,
  reloadTab,
  tabsStore,
} from "./browser";
import { toggleAuditViewer } from "./auditViewer";
import { openReader } from "./reader";
import { openTour } from "./onboarding";
import { openLibrary } from "./library";
import { openResearch } from "./research";
import { toggleActiveBookmark } from "./bookmarks";
import { isSearchUrl } from "./settings";
import { openSettings } from "./settingsPanel";
import {
  deleteWorkspace,
  openWorkspace,
  saveCurrentWorkspace,
  workspacesStore,
} from "./workspaces";

/** Where "Send feedback" points. Keep in sync with the repo URL in README. */
const FEEDBACK_URL = "https://github.com/vyomops/vault/issues/new";

export interface PaletteCommand {
  id: string;
  title: string;
  subtitle?: string;
  /** Grouping label shown as a section header. */
  group: string;
  /** Extra text folded into fuzzy matching (synonyms, shortcut hints). */
  keywords?: string;
  run: () => void | Promise<void>;
}

/* The command registry is intentionally a plain function returning an array,
 * rebuilt each time the palette opens. Later phases (AI commands, semantic
 * history search) push more entries here — no plugin framework needed yet. */
export function buildCommands(): PaletteCommand[] {
  const { tabs, active } = tabsStore.get();
  const commands: PaletteCommand[] = [
    {
      id: "tab.new",
      title: "New tab",
      group: "Tabs",
      keywords: "open create ctrl+t",
      run: () => void createTab(),
    },
    {
      id: "tab.close",
      title: "Close current tab",
      group: "Tabs",
      keywords: "ctrl+w",
      run: () => {
        if (active) void closeTab(active);
      },
    },
    {
      id: "tab.reload",
      title: "Reload page",
      group: "Tabs",
      keywords: "refresh f5",
      run: () => {
        if (active) void reloadTab(active);
      },
    },
    {
      id: "tab.group",
      title: "Group this tab",
      subtitle: "Start a new tab group with the current tab",
      group: "Tabs",
      keywords: "group organize color collapse",
      run: () => {
        if (active) void createGroup(active);
      },
    },
    {
      id: "app.research",
      title: "Research agent",
      subtitle: "Search the web and get a cited answer from your local model",
      group: "Vault",
      keywords: "research agent search web deep dive investigate learn",
      run: () => openResearch(),
    },
    {
      id: "app.history",
      title: "History",
      group: "Vault",
      keywords: "library recent visited pages clear ctrl+h",
      run: () => openLibrary("history"),
    },
    {
      id: "app.bookmarks",
      title: "Bookmarks",
      group: "Vault",
      keywords: "library favorites saved starred pages",
      run: () => openLibrary("bookmarks"),
    },
    {
      id: "app.passwords",
      title: "Passwords",
      subtitle: "Your credential vault (stored in Windows Credential Manager)",
      group: "Vault",
      keywords: "library credentials logins vault keyring secrets",
      run: () => openLibrary("passwords"),
    },
    {
      id: "app.bookmark-add",
      title: "Bookmark this page",
      group: "Vault",
      keywords: "star save favorite add",
      run: () => void toggleActiveBookmark(),
    },
    {
      id: "app.reader",
      title: "Reader mode",
      group: "Vault",
      keywords: "read distraction free article clean text",
      run: () => void openReader(),
    },
    {
      id: "app.audit",
      title: "View audit log",
      group: "Vault",
      keywords: "security history actions approved denied firewall",
      run: () => toggleAuditViewer(),
    },
    {
      id: "app.settings",
      title: "Open settings",
      group: "Vault",
      keywords: "preferences search engine model theme",
      run: () => openSettings(),
    },
    {
      id: "app.tour",
      title: "Show welcome tour",
      subtitle: "Replay the first-run introduction",
      group: "Vault",
      keywords: "onboarding intro help guide getting started walkthrough",
      run: () => openTour(),
    },
    {
      id: "app.feedback",
      title: "Send feedback",
      subtitle: "Report a bug or request a feature on GitHub",
      group: "Vault",
      keywords: "bug report issue support contact help github",
      // A user-initiated chrome action — opens the issue tracker in a new tab.
      // Not an AI action, so it doesn't go through the Gate.
      run: () => void createTab(FEEDBACK_URL),
    },
  ];

  // Restore / delete entries for each saved workspace (brief §5.4 #19).
  for (const ws of workspacesStore.get().list) {
    commands.push({
      id: `ws.open.${ws.id}`,
      title: `Open workspace: ${ws.name}`,
      subtitle: `${ws.urls.length} tab${ws.urls.length === 1 ? "" : "s"}`,
      group: "Workspaces",
      keywords: "restore workspace tabs",
      run: () => void openWorkspace(ws.id),
    });
    commands.push({
      id: `ws.del.${ws.id}`,
      title: `Delete workspace: ${ws.name}`,
      group: "Workspaces",
      keywords: "remove workspace",
      run: () => void deleteWorkspace(ws.id),
    });
  }

  // One "switch to" entry per open tab (except the active one).
  for (const tab of tabs) {
    if (tab.id === active) continue;
    commands.push({
      id: `switch.${tab.id}`,
      title: tab.title || "New tab",
      subtitle: tab.url,
      group: "Switch to tab",
      keywords: tab.url,
      run: () => void activateTab(tab.id),
    });
  }

  return commands;
}

/** Parameterized "save workspace" command: typing `save workspace <name>` (or
 * `ws <name>`) in the palette offers to save the current tabs under <name>. */
export function saveWorkspaceCommandFor(query: string): PaletteCommand | null {
  const m = query.trim().match(/^(?:save workspace|ws)\s+(.+)$/i);
  if (!m) return null;
  const name = m[1].trim();
  if (!name) return null;
  return {
    id: "ws.save",
    title: `Save current tabs as workspace “${name}”`,
    group: "Workspaces",
    run: () => void saveCurrentWorkspace(name),
  };
}

/** When the query looks navigable, offer a synthesized open/search action. */
export function navigateCommandFor(query: string): PaletteCommand | null {
  const q = query.trim();
  if (!q) return null;
  const target = normalizeInput(q);
  const search = isSearchUrl(target);
  return {
    id: "navigate",
    title: search ? `Search for “${q}”` : `Open ${q}`,
    subtitle: search ? "Search engine" : target,
    group: "Navigate",
    run: () => void openInput(q),
  };
}

/** Map a history row to an "open this page" palette command. */
export function historyCommand(entry: {
  id: number;
  url: string;
  title: string;
}): PaletteCommand {
  return {
    id: `history.${entry.id}`,
    title: entry.title || entry.url,
    subtitle: entry.url,
    group: "History",
    keywords: entry.url,
    run: () => void openInput(entry.url),
  };
}
