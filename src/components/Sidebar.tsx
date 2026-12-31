import { useEffect, useRef, useState } from "react";
import { chatStream, listModels, type ChatMessage } from "../ai/ollama";
import {
  assembleMessages,
  selectionPrompt,
  type PageContext,
} from "../ai/prompt";
import {
  extractTabs,
  getSitePolicy,
  setSitePolicy,
  tabsStore,
} from "../lib/browser";
import { clearTripwire, onFirewallEvent, setTripwire } from "../lib/firewall";
import { quickActionStore, takeQuickAction } from "../lib/quickAction";
import { closeSidebar, SIDEBAR_WIDTH, sidebarStore } from "../lib/sidebar";
import {
  activeModel,
  cloudProvider,
  destinationLabel,
  isCloud,
  saveSetting,
  settingsStore,
} from "../lib/settings";
import { useStore } from "../lib/store";
import GateCards from "./GateCard";
import TripwireBanner from "./TripwireBanner";

interface Msg {
  role: "user" | "assistant";
  content: string;
  error?: boolean;
}

export default function Sidebar() {
  const { open } = useStore(sidebarStore);
  const settings = useStore(settingsStore);
  const tabs = useStore(tabsStore);
  const quick = useStore(quickActionStore);
  const [messages, setMessages] = useState<Msg[]>([]);
  const [input, setInput] = useState("");
  const [streaming, setStreaming] = useState(false);
  const [usePage, setUsePage] = useState(true);
  const [models, setModels] = useState<string[]>([]);
  /** Tab ids explicitly checked for chat-with-tabs (brief item 9). Never
   * auto-populated — the user opts each tab in. */
  const [includedTabs, setIncludedTabs] = useState<Set<string>>(new Set());
  /** Per-site AI policy for the active tab's origin (item 18). null = unknown. */
  const [siteAllowed, setSiteAllowed] = useState<boolean | null>(null);
  const scrollRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLTextAreaElement>(null);

  const cloud = isCloud(settings);

  useEffect(() => {
    if (open) {
      // Local model list only matters for the on-device path.
      if (!cloud)
        void listModels().then((list) => {
          setModels(list);
          // If the configured model isn't actually installed (e.g. the default
          // phi4-mini was never pulled), fall back to the first available one so
          // chat works out of the box instead of erroring with "model not found".
          if (list.length > 0 && !list.includes(settingsStore.get().model)) {
            void saveSetting("model", list[0]);
          }
        });
      requestAnimationFrame(() => inputRef.current?.focus());
    }
  }, [open, cloud]);

  useEffect(() => {
    scrollRef.current?.scrollTo({ top: scrollRef.current.scrollHeight });
  }, [messages]);

  // The active tab's URL, for the per-site AI policy control.
  const activeUrl =
    tabs.tabs.find((t) => t.id === tabs.active)?.url ?? "";
  const activeHost = (() => {
    try {
      return activeUrl.startsWith("http") ? new URL(activeUrl).host : "";
    } catch {
      return "";
    }
  })();

  useEffect(() => {
    if (!open || !activeHost) {
      setSiteAllowed(null);
      return;
    }
    let alive = true;
    void getSitePolicy(activeUrl).then((a) => {
      if (alive) setSiteAllowed(a);
    });
    return () => {
      alive = false;
    };
  }, [open, activeUrl, activeHost]);

  // Prune checked tabs that have since closed so we never extract a dead id.
  useEffect(() => {
    setIncludedTabs((prev) => {
      const live = new Set(tabs.tabs.map((t) => t.id));
      let changed = false;
      const next = new Set<string>();
      for (const id of prev) {
        if (live.has(id)) next.add(id);
        else changed = true;
      }
      return changed ? next : prev;
    });
  }, [tabs.tabs]);

  // The firewall parses the completed model stream in Zone 1 and reports the
  // outcome here: a clean text answer (replace the raw stream, which may have
  // contained a tool block) or a pending Gate card (the GateCards component
  // renders it; we replace the assistant bubble with a short line).
  useEffect(() => {
    onFirewallEvent((ev) => {
      const setLastAssistant = (content: string) =>
        setMessages((m) => {
          const copy = [...m];
          for (let i = copy.length - 1; i >= 0; i--) {
            if (copy[i].role === "assistant") {
              copy[i] = { ...copy[i], content };
              break;
            }
          }
          return copy;
        });
      if (ev.kind === "answer") setLastAssistant(ev.text);
      else if (ev.kind === "gate_pending") setLastAssistant(ev.text);
    });
  }, []);

  const runChat = async (
    text: string,
    opts?: { selection?: string; selectionAction?: string },
  ) => {
    if (streaming) return;

    // What the model receives as the user turn: the selection kickoff prompt
    // (Zone-3 data fenced) for a quick action, else the typed text.
    const modelText =
      opts?.selection !== undefined && opts?.selectionAction !== undefined
        ? selectionPrompt(opts.selectionAction, opts.selection)
        : text;

    const history: ChatMessage[] = [
      ...messages
        .filter((m) => !m.error)
        .map((m) => ({ role: m.role, content: m.content })),
      { role: "user", content: modelText },
    ];
    // Show the user's own phrasing in the transcript, not the raw envelope.
    setMessages((m) => [
      ...m,
      { role: "user", content: text },
      { role: "assistant", content: "" },
    ]);
    setStreaming(true);

    const appendToLast = (patch: Partial<Msg>) =>
      setMessages((m) => {
        const copy = [...m];
        const last = copy[copy.length - 1];
        copy[copy.length - 1] = {
          ...last,
          ...patch,
          content: patch.content ?? last.content,
        };
        return copy;
      });

    // Gather page context only on the first turn (don't re-feed every message).
    // Item 9: extract each explicitly-checked tab. Item 8: the active tab via
    // the "Use this page" toggle. A selection quick action carries its own data,
    // so it needs no page context.
    let pages: PageContext[] = [];
    let hiddenText = "";
    const firstTurn = messages.length === 0;
    if (firstTurn && opts?.selection === undefined) {
      clearTripwire();
      const ids = new Set<string>(includedTabs);
      if (usePage && tabs.active) ids.add(tabs.active);
      if (ids.size > 0) {
        const extracts = await extractTabs([...ids]);
        pages = extracts
          .filter((e) => e.text.trim())
          .map((e) => ({ url: e.url, title: e.title, text: e.text }));
        // Hidden markers go to the tripwire only, never into the model envelope.
        hiddenText = extracts
          .map((e) => e.hidden ?? "")
          .filter((h) => h.trim())
          .join("\n\n");
      }
    }

    // Firewall context: what the audit log needs + the untrusted page text for
    // the injection tripwire to scan (already inside the messages as data).
    const firewallContext = {
      user_prompt: text,
      context_sources: pages.map((p) => `${p.title} (${p.url})`),
      source_url: pages[0]?.url ?? "",
      page_text: pages.map((p) => p.text).join("\n\n"),
      hidden_text: hiddenText,
    };

    void chatStream(
      activeModel(settings),
      assembleMessages(history, pages),
      {
        onToken: (t) =>
          setMessages((m) => {
            const copy = [...m];
            copy[copy.length - 1] = {
              ...copy[copy.length - 1],
              content: copy[copy.length - 1].content + t,
            };
            return copy;
          }),
        onTripwire: (reasons) => setTripwire(reasons),
        onDone: () => setStreaming(false),
        onError: (msg) => {
          appendToLast({ content: msg, error: true });
          setStreaming(false);
        },
      },
      firewallContext,
    );
  };

  const send = () => {
    const text = input.trim();
    if (!text || streaming) return;
    setInput("");
    void runChat(text);
  };

  // Item 10: run a forwarded selection quick-action when one is queued.
  useEffect(() => {
    if (!open || streaming) return;
    const qa = quick.pending;
    if (!qa) return;
    takeQuickAction();
    const label =
      qa.action.charAt(0).toUpperCase() + qa.action.slice(1);
    const snippet =
      qa.text.length > 140 ? qa.text.slice(0, 140) + "…" : qa.text;
    void runChat(`${label} the selected text:\n\n“${snippet}”`, {
      selection: qa.text,
      selectionAction: qa.action,
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [quick.pending, open, streaming]);

  if (!open) return null;

  const provider = cloudProvider(settings.provider);
  const ollamaMissing = !cloud && models.length === 0;
  const firstTurn = messages.length === 0;

  const toggleTab = (id: string) =>
    setIncludedTabs((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  return (
    <div
      className="fixed right-0 top-0 z-30 flex h-full flex-col border-l border-border bg-surface"
      style={{ width: SIDEBAR_WIDTH }}
    >
      <header className="flex items-center justify-between border-b border-border px-3 py-2.5">
        <div className="flex items-center gap-2">
          <span className="text-sm font-semibold text-text">Assistant</span>
          <span
            className={
              cloud
                ? "rounded-full border border-warn/50 bg-warn/10 px-2 py-0.5 text-[10px] font-medium text-warn"
                : "rounded-full border border-accent/40 px-2 py-0.5 text-[10px] text-accent"
            }
            title={
              cloud
                ? `Your prompt and any included page text are sent to ${provider?.label}`
                : "Runs locally via Ollama; page data stays on your machine"
            }
          >
            {destinationLabel(settings)}
          </span>
        </div>
        <button
          onClick={closeSidebar}
          className="flex size-6 items-center justify-center rounded text-text-dim hover:bg-surface-2 hover:text-text"
          aria-label="Close sidebar (Ctrl+/)"
        >
          ×
        </button>
      </header>

      <div className="flex items-center gap-2 border-b border-border px-3 py-2 text-xs">
        <span className="text-text-dim">Model</span>
        {cloud && provider ? (
          <select
            className="min-w-0 flex-1 rounded border border-border bg-surface-2 px-2 py-1 text-text outline-none"
            value={settings.cloud_model}
            onChange={(e) => settingsStore.set({ cloud_model: e.target.value })}
          >
            {!provider.models.includes(settings.cloud_model) &&
              settings.cloud_model && (
                <option value={settings.cloud_model}>
                  {settings.cloud_model}
                </option>
              )}
            {provider.models.map((m) => (
              <option key={m} value={m}>
                {m}
              </option>
            ))}
          </select>
        ) : (
          <select
            className="min-w-0 flex-1 rounded border border-border bg-surface-2 px-2 py-1 text-text outline-none"
            value={settings.model}
            onChange={(e) => settingsStore.set({ model: e.target.value })}
          >
            {!models.includes(settings.model) && (
              <option value={settings.model}>{settings.model}</option>
            )}
            {models.map((m) => (
              <option key={m} value={m}>
                {m}
              </option>
            ))}
          </select>
        )}
      </div>

      {cloud && (
        <div className="border-b border-border bg-warn/5 px-3 py-1.5 text-[11px] text-warn">
          {destinationLabel(settings)} — your messages
          {(usePage || includedTabs.size > 0) && " and included page text"} leave
          your device.
        </div>
      )}
      <TripwireBanner />

      <div ref={scrollRef} className="min-h-0 flex-1 space-y-3 overflow-y-auto p-3">
        <GateCards />
        {messages.length === 0 && (
          <div className="mt-6 text-center text-sm text-text-dim">
            {ollamaMissing ? (
              <>
                Ollama isn't reachable. Start it and pull a model
                <br />
                (e.g. <code className="text-text">ollama run phi4-mini</code>),
                then reopen this panel.
              </>
            ) : cloud ? (
              `Ask about this page or anything else. Answers come from ${provider?.label}.`
            ) : (
              "Ask about this page or anything else. Answers are generated on your device."
            )}
          </div>
        )}
        {messages.map((m, i) => (
          <div
            key={i}
            className={
              m.role === "user"
                ? "ml-6 whitespace-pre-wrap rounded-lg bg-surface-2 px-3 py-2 text-sm text-text"
                : m.error
                  ? "mr-6 rounded-lg border border-danger/40 px-3 py-2 text-sm text-danger"
                  : "mr-6 whitespace-pre-wrap px-1 py-1 text-sm text-text"
            }
          >
            {m.content || (streaming && i === messages.length - 1 ? "…" : "")}
          </div>
        ))}
      </div>

      {/* Item 9: pick which open tabs to include as context. Only on the first
          turn (context is fed once), and only when there's more than the active
          tab worth choosing. Never auto-includes anything. */}
      {firstTurn && tabs.tabs.length > 0 && (
        <details className="border-t border-border px-3 py-2 text-xs text-text-dim">
          <summary className="cursor-pointer select-none">
            Include other tabs as context
            {includedTabs.size > 0 && (
              <span className="ml-1 text-accent">({includedTabs.size})</span>
            )}
          </summary>
          <div className="mt-2 max-h-40 space-y-1 overflow-y-auto">
            {tabs.tabs.map((t) => (
              <label
                key={t.id}
                className="flex cursor-pointer items-start gap-2 rounded px-1 py-0.5 hover:bg-surface-2"
                title={t.url}
              >
                <input
                  type="checkbox"
                  className="mt-0.5 accent-accent"
                  checked={includedTabs.has(t.id)}
                  onChange={() => toggleTab(t.id)}
                />
                <span className="min-w-0">
                  <span className="block truncate text-text">
                    {t.title || t.url || "New tab"}
                    {t.id === tabs.active && (
                      <span className="ml-1 text-[10px] text-accent">active</span>
                    )}
                  </span>
                  <span className="block truncate text-[10px] text-text-dim">
                    {t.url}
                  </span>
                </span>
              </label>
            ))}
          </div>
        </details>
      )}

      {activeHost && siteAllowed !== null && (
        <div
          className={`flex items-center justify-between gap-2 border-t px-3 py-1.5 text-[11px] ${
            siteAllowed
              ? "border-border text-text-dim"
              : "border-danger/30 bg-danger/5 text-danger"
          }`}
          title={`Per-site AI policy for ${activeUrl}`}
        >
          <span className="truncate">
            {siteAllowed ? "AI may read " : "AI reading blocked for "}
            <span className="text-text">{activeHost}</span>
          </span>
          <button
            onClick={() => {
              const next = !siteAllowed;
              void setSitePolicy(activeUrl, next).then(() =>
                setSiteAllowed(next),
              );
            }}
            className="shrink-0 rounded border border-border px-2 py-0.5 hover:bg-surface-2"
          >
            {siteAllowed ? "Block" : "Allow"}
          </button>
        </div>
      )}

      <div className="border-t border-border p-2.5">
        <textarea
          ref={inputRef}
          value={input}
          rows={2}
          spellCheck={false}
          placeholder="Message the assistant…"
          onChange={(e) => setInput(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey) {
              e.preventDefault();
              send();
            }
          }}
          className="w-full resize-none select-text rounded-md border border-border bg-surface-2 px-2.5 py-2 text-sm text-text outline-none placeholder:text-text-dim focus:border-accent"
        />
        <div className="mt-1 flex items-center justify-between text-[10px] text-text-dim">
          <label
            className="flex cursor-pointer items-center gap-1.5"
            title="Include this page's text as reference for the first message"
          >
            <input
              type="checkbox"
              checked={usePage}
              onChange={(e) => setUsePage(e.target.checked)}
              className="accent-accent"
            />
            Use this page
          </label>
          {streaming ? (
            <span className="text-accent">generating…</span>
          ) : (
            <span>Enter to send</span>
          )}
        </div>
      </div>
    </div>
  );
}
