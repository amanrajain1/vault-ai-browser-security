import { invoke } from "@tauri-apps/api/core";
import { createTab, tabsStore } from "./browser";
import { createStore } from "./store";

/* Workspaces (brief §5.4 #19): named sets of tab URLs, saved to SQLite and
 * restored from the command palette. */

export interface Workspace {
  id: number;
  name: string;
  urls: string[];
  created_at: number;
}

export const workspacesStore = createStore<{ list: Workspace[] }>({ list: [] });

export async function refreshWorkspaces(): Promise<void> {
  try {
    const list = await invoke<Workspace[]>("list_workspaces");
    workspacesStore.set({ list });
  } catch {
    workspacesStore.set({ list: [] });
  }
}

/** Save the current open tabs (http/https only) under a name. */
export async function saveCurrentWorkspace(name: string): Promise<void> {
  const urls = tabsStore
    .get()
    .tabs.map((t) => t.url)
    .filter((u) => u.startsWith("http://") || u.startsWith("https://"));
  await invoke("save_workspace", { name: name.trim(), urls });
  await refreshWorkspaces();
}

/** Restore a workspace: open each of its URLs as a new tab. */
export async function openWorkspace(id: number): Promise<void> {
  const urls = await invoke<string[]>("restore_workspace", { id });
  for (const url of urls) await createTab(url);
}

export async function deleteWorkspace(id: number): Promise<void> {
  await invoke("delete_workspace", { id });
  await refreshWorkspaces();
}
