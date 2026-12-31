import { useEffect, useState } from "react";
import {
  CLOUD_PROVIDERS,
  cloudProvider,
  hasApiKey,
  SEARCH_ENGINES,
  saveSetting,
  setApiKey,
  settingsStore,
  type Settings,
} from "../lib/settings";
import { closeSettings, settingsPanelStore } from "../lib/settingsPanel";
import { useStore } from "../lib/store";

function Row({
  label,
  hint,
  children,
}: {
  label: string;
  hint?: string;
  children: React.ReactNode;
}) {
  return (
    <div className="flex items-center justify-between gap-6 border-b border-border py-4">
      <div>
        <div className="text-sm text-text">{label}</div>
        {hint && <div className="text-xs text-text-dim">{hint}</div>}
      </div>
      {children}
    </div>
  );
}

const selectClass =
  "min-w-44 rounded-md border border-border bg-surface px-2.5 py-1.5 text-sm text-text outline-none focus:border-accent";

/** A password-type input for a provider's API key. The key is write-only from
 * the UI's perspective: we store it via the Rust keyring (`set_api_key`) and
 * only ever read back a boolean "is it set?" — never the key itself. */
function KeyRow({
  provider,
}: {
  provider: (typeof CLOUD_PROVIDERS)[number];
}) {
  const [value, setValue] = useState("");
  const [saved, setSaved] = useState<boolean | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let alive = true;
    void hasApiKey(provider.id).then((h) => {
      if (alive) setSaved(h);
    });
    return () => {
      alive = false;
    };
  }, [provider.id]);

  const save = async () => {
    if (!value.trim()) return;
    setBusy(true);
    try {
      await setApiKey(provider.id, value.trim());
      setValue("");
      setSaved(true);
    } finally {
      setBusy(false);
    }
  };

  const clear = async () => {
    setBusy(true);
    try {
      await setApiKey(provider.id, "");
      setValue("");
      setSaved(false);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex items-center justify-between gap-4 py-2">
      <div className="text-sm text-text">
        {provider.label}
        <span className="ml-2 text-xs text-text-dim">{provider.destination}</span>
      </div>
      <div className="flex items-center gap-2">
        {saved && (
          <span className="text-[11px] text-accent" title="A key is stored">
            key saved
          </span>
        )}
        <input
          type="password"
          value={value}
          spellCheck={false}
          autoComplete="off"
          placeholder={saved ? "replace key…" : "paste API key"}
          onChange={(e) => setValue(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") void save();
          }}
          className="w-44 rounded-md border border-border bg-surface px-2.5 py-1.5 text-sm text-text outline-none focus:border-accent"
        />
        <button
          onClick={() => void save()}
          disabled={busy || !value.trim()}
          className="rounded-md border border-border px-2 py-1.5 text-xs text-text-dim hover:bg-surface hover:text-text disabled:opacity-40"
        >
          Save
        </button>
        {saved && (
          <button
            onClick={() => void clear()}
            disabled={busy}
            className="rounded-md border border-border px-2 py-1.5 text-xs text-danger hover:bg-surface disabled:opacity-40"
          >
            Clear
          </button>
        )}
      </div>
    </div>
  );
}

export default function SettingsPanel() {
  const { open } = useStore(settingsPanelStore);
  const settings = useStore(settingsStore);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && settingsPanelStore.get().open) {
        e.preventDefault();
        closeSettings();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  if (!open) return null;

  const set = <K extends keyof Settings>(key: K, value: Settings[K]) =>
    void saveSetting(key, value);

  const activeCloud = cloudProvider(settings.provider);

  return (
    <div className="fixed inset-0 z-40 overflow-y-auto bg-bg">
      <div className="mx-auto max-w-2xl px-8 py-10">
        <div className="mb-6 flex items-center justify-between">
          <h1 className="text-xl font-semibold text-text">Settings</h1>
          <button
            onClick={closeSettings}
            className="rounded-md border border-border px-3 py-1.5 text-sm text-text-dim hover:bg-surface hover:text-text"
          >
            Done (Esc)
          </button>
        </div>

        <Row label="Default search engine" hint="Used for address-bar searches">
          <select
            className={selectClass}
            value={settings.search_engine}
            onChange={(e) => set("search_engine", e.target.value)}
          >
            {Object.entries(SEARCH_ENGINES).map(([id, e]) => (
              <option key={id} value={id}>
                {e.label}
              </option>
            ))}
          </select>
        </Row>

        <Row
          label="Local AI model"
          hint="Ollama model for the AI sidebar (must fit your VRAM)"
        >
          <input
            className={selectClass}
            value={settings.model}
            spellCheck={false}
            onChange={(e) => set("model", e.target.value)}
          />
        </Row>

        <Row
          label="AI destination"
          hint="On-device is the default and keeps everything local. Cloud sends your prompt (and any included page text) to that provider."
        >
          <select
            className={selectClass}
            value={settings.provider}
            onChange={(e) => {
              const p = e.target.value;
              set("provider", p);
              // Seed a default cloud model when switching onto a provider.
              const cp = cloudProvider(p);
              if (cp && !cp.models.includes(settings.cloud_model)) {
                set("cloud_model", cp.models[0]);
              }
            }}
          >
            <option value="local">On-device (Ollama)</option>
            {CLOUD_PROVIDERS.map((p) => (
              <option key={p.id} value={p.id}>
                {p.label}
              </option>
            ))}
          </select>
        </Row>

        {activeCloud && (
          <Row
            label="Cloud model"
            hint={`Model id passed to ${activeCloud.label}`}
          >
            <input
              className={selectClass}
              value={settings.cloud_model}
              spellCheck={false}
              placeholder={activeCloud.models[0]}
              onChange={(e) => set("cloud_model", e.target.value)}
            />
          </Row>
        )}

        <div className="border-b border-border py-4">
          <div className="text-sm text-text">Cloud API keys (bring your own)</div>
          <div className="mb-1 text-xs text-text-dim">
            Stored in Windows Credential Manager, never in plaintext. Keys are
            used only for your own requests and never leave your machine except
            to the provider you chose.
          </div>
          {CLOUD_PROVIDERS.map((p) => (
            <KeyRow key={p.id} provider={p} />
          ))}
        </div>

        <Row label="Theme" hint="More themes coming later">
          <select
            className={selectClass}
            value={settings.theme}
            onChange={(e) => set("theme", e.target.value)}
          >
            <option value="dark">Dark</option>
          </select>
        </Row>

        <Row
          label="Research search engine"
          hint="Optional SearXNG base URL for the research agent — private and reliable. Leave blank to use the built-in DuckDuckGo fallback."
        >
          <input
            className={`${selectClass} min-w-64`}
            value={settings.searxng_url}
            spellCheck={false}
            placeholder="e.g. http://localhost:8888"
            onChange={(e) => set("searxng_url", e.target.value.trim())}
          />
        </Row>

        <p className="mt-8 text-xs text-text-dim">
          Settings are stored locally in SQLite. Vault sends no telemetry.
        </p>
      </div>
    </div>
  );
}
