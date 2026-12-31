import { invoke } from "@tauri-apps/api/core";
import { createStore } from "./store";

export interface Settings {
  search_engine: string;
  model: string;
  theme: string;
  /** "local" (Ollama) or a cloud provider id ("anthropic"/"openai"/"openrouter"). */
  provider: string;
  /** Provider-native model id used when provider !== "local". */
  cloud_model: string;
  /** Optional self-hosted SearXNG base URL for the research agent. Empty = use
   * the DuckDuckGo fallback. */
  searxng_url: string;
}

/** Cloud (BYOK) providers the sidebar can route to. `local` stays the default;
 * keys are stored in the OS credential store via set_api_key, never here. */
export interface CloudProvider {
  /** Stable id — matches the Rust `Provider` tag + keyring account. */
  id: "anthropic" | "openai" | "openrouter";
  label: string;
  /** Where data goes — shown verbatim in the sidebar destination badge. */
  destination: string;
  /** A sensible default model + a couple of common ids to seed the dropdown. */
  models: string[];
}

export const CLOUD_PROVIDERS: CloudProvider[] = [
  {
    id: "anthropic",
    label: "Anthropic (Claude)",
    destination: "Sent to Anthropic",
    models: ["claude-opus-4-8", "claude-sonnet-4-6", "claude-haiku-4-5"],
  },
  {
    id: "openai",
    label: "OpenAI",
    destination: "Sent to OpenAI",
    models: ["gpt-4o", "gpt-4o-mini", "o4-mini"],
  },
  {
    id: "openrouter",
    label: "OpenRouter",
    destination: "Sent to OpenRouter",
    models: [
      "anthropic/claude-opus-4-8",
      "openai/gpt-4o",
      "google/gemini-2.5-pro",
    ],
  },
];

export function cloudProvider(id: string): CloudProvider | undefined {
  return CLOUD_PROVIDERS.find((p) => p.id === id);
}

/** Is the current setting a cloud provider (vs local Ollama)? */
export function isCloud(s: Settings): boolean {
  return s.provider !== "local" && cloudProvider(s.provider) !== undefined;
}

/** The model string handed to `ai_chat`. Cloud models are `"<provider>:<id>"`
 * so the Rust router sends them to the right backend; local stays bare. */
export function activeModel(s: Settings): string {
  if (isCloud(s) && s.cloud_model) return `${s.provider}:${s.cloud_model}`;
  return s.model;
}

/** Destination label for the sidebar badge — unmistakable before sending. */
export function destinationLabel(s: Settings): string {
  const p = cloudProvider(s.provider);
  return isCloud(s) && p ? p.destination : "On-device";
}

/** Store a provider's API key in the OS credential store (Rust keyring). The
 * key never round-trips back to the frontend. Empty string clears it. */
export function setApiKey(provider: string, key: string): Promise<void> {
  return invoke("set_api_key", { provider, key });
}

/** Whether a key is stored for a provider (boolean only — never the key). */
export function hasApiKey(provider: string): Promise<boolean> {
  return invoke<boolean>("has_api_key", { provider });
}

/** Search engines the settings page offers. `%s` is the query slot. */
export const SEARCH_ENGINES: Record<string, { label: string; url: string }> = {
  duckduckgo: { label: "DuckDuckGo", url: "https://duckduckgo.com/?q=%s" },
  google: { label: "Google", url: "https://www.google.com/search?q=%s" },
  bing: { label: "Bing", url: "https://www.bing.com/search?q=%s" },
  brave: { label: "Brave", url: "https://search.brave.com/search?q=%s" },
  startpage: {
    label: "Startpage",
    url: "https://www.startpage.com/sp/search?query=%s",
  },
};

const DEFAULTS: Settings = {
  search_engine: "duckduckgo",
  model: "phi4-mini",
  theme: "dark",
  provider: "local",
  cloud_model: "",
  searxng_url: "",
};

export const settingsStore = createStore<Settings>({ ...DEFAULTS });

export function searchUrlFor(query: string): string {
  const engine =
    SEARCH_ENGINES[settingsStore.get().search_engine] ??
    SEARCH_ENGINES.duckduckgo;
  return engine.url.replace("%s", encodeURIComponent(query));
}

/** Is a search URL (used to label the palette navigate action). */
export function isSearchUrl(url: string): boolean {
  return Object.values(SEARCH_ENGINES).some((e) =>
    url.startsWith(e.url.split("%s")[0]),
  );
}

export async function loadSettings() {
  try {
    const s = await invoke<Settings>("get_settings");
    settingsStore.set({ ...DEFAULTS, ...s });
  } catch {
    settingsStore.set({ ...DEFAULTS });
  }
}

export async function saveSetting<K extends keyof Settings>(
  key: K,
  value: Settings[K],
) {
  settingsStore.set({ [key]: value } as Partial<Settings>);
  await invoke("set_setting", { key, value });
}
