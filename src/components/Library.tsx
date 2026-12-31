import { useEffect, useMemo, useState } from "react";
import { openInput, type HistoryEntry } from "../lib/browser";
import {
  clearBrowsingData,
  clearHistory,
  closeLibrary,
  deleteHistoryEntry,
  libraryStore,
  listHistory,
  openLibrary,
  type LibraryTab,
} from "../lib/library";
import {
  listBookmarks,
  removeBookmark,
  type Bookmark,
} from "../lib/bookmarks";
import {
  addCredential,
  copyCredential,
  deleteCredential,
  listCredentials,
  type Credential,
} from "../lib/credentials";
import { useStore } from "../lib/store";

function dayLabel(tsSec: number): string {
  const d = new Date(tsSec * 1000);
  const today = new Date();
  const y = new Date();
  y.setDate(today.getDate() - 1);
  const same = (a: Date, b: Date) =>
    a.getFullYear() === b.getFullYear() &&
    a.getMonth() === b.getMonth() &&
    a.getDate() === b.getDate();
  if (same(d, today)) return "Today";
  if (same(d, y)) return "Yesterday";
  return d.toLocaleDateString(undefined, {
    weekday: "long",
    month: "short",
    day: "numeric",
  });
}

function fmtTime(tsSec: number): string {
  try {
    return new Date(tsSec * 1000).toLocaleTimeString(undefined, {
      hour: "2-digit",
      minute: "2-digit",
    });
  } catch {
    return "";
  }
}

function Favicon({ src, title }: { src?: string; title: string }) {
  const [ok, setOk] = useState(true);
  if (src && ok)
    return (
      <img
        src={src}
        alt=""
        onError={() => setOk(false)}
        className="size-4 shrink-0 rounded-sm"
      />
    );
  return (
    <span className="flex size-4 shrink-0 items-center justify-center rounded-sm bg-border text-[9px] text-text-dim">
      {(title[0] ?? "?").toUpperCase()}
    </span>
  );
}

function HistoryPane() {
  const [query, setQuery] = useState("");
  const [entries, setEntries] = useState<HistoryEntry[]>([]);
  const [loading, setLoading] = useState(true);

  const reload = () => {
    setLoading(true);
    listHistory(query)
      .then(setEntries)
      .finally(() => setLoading(false));
  };

  useEffect(() => {
    const t = setTimeout(reload, 120); // debounce search
    return () => clearTimeout(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [query]);

  const groups = useMemo(() => {
    const out: { label: string; items: HistoryEntry[] }[] = [];
    for (const e of entries) {
      const label = dayLabel(e.visited_at);
      const last = out[out.length - 1];
      if (last && last.label === label) last.items.push(e);
      else out.push({ label, items: [e] });
    }
    return out;
  }, [entries]);

  const clear = async (since: number) => {
    await clearHistory(since);
    reload();
  };

  // Wipe everything: SQLite history + the WebView2 cookies/cache/site data.
  const clearAll = async () => {
    await clearHistory(0);
    await clearBrowsingData(true, true, true);
    reload();
  };

  const del = async (id: number) => {
    await deleteHistoryEntry(id);
    setEntries((es) => es.filter((e) => e.id !== id));
  };

  const startOfToday = () => {
    const d = new Date();
    d.setHours(0, 0, 0, 0);
    return Math.floor(d.getTime() / 1000);
  };

  return (
    <div>
      <div className="mb-4 flex items-center gap-2">
        <input
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Search history…"
          spellCheck={false}
          className="h-9 flex-1 rounded-md border border-border bg-surface px-3 text-sm text-text outline-none focus:border-accent"
        />
        <ClearMenu
          onClear={clear}
          onClearData={() => void clearBrowsingData(true, true, true)}
          onClearAll={clearAll}
          startOfToday={startOfToday}
        />
      </div>

      {loading ? (
        <div className="py-16 text-center text-sm text-text-dim">Loading…</div>
      ) : groups.length === 0 ? (
        <div className="py-16 text-center text-sm text-text-dim">
          {query ? "No matching history." : "No history yet."}
        </div>
      ) : (
        groups.map((g) => (
          <div key={g.label} className="mb-5">
            <div className="mb-1.5 text-xs font-medium uppercase tracking-wider text-text-dim">
              {g.label}
            </div>
            {g.items.map((e) => (
              <Row
                key={e.id}
                favicon={undefined}
                title={e.title || e.url}
                url={e.url}
                meta={fmtTime(e.visited_at)}
                onOpen={() => {
                  void openInput(e.url);
                  closeLibrary();
                }}
                onDelete={() => void del(e.id)}
              />
            ))}
          </div>
        ))
      )}
    </div>
  );
}

function ClearMenu({
  onClear,
  onClearData,
  onClearAll,
  startOfToday,
}: {
  onClear: (since: number) => void;
  onClearData: () => void;
  onClearAll: () => void;
  startOfToday: () => number;
}) {
  const [open, setOpen] = useState(false);
  const run = (fn: () => void) => {
    setOpen(false);
    fn();
  };
  const item = (label: string, fn: () => void, danger = false) => (
    <button
      onClick={() => run(fn)}
      className={`block w-full px-3 py-1.5 text-left text-sm hover:bg-surface-2 ${
        danger ? "text-danger" : "text-text"
      }`}
    >
      {label}
    </button>
  );
  return (
    <div className="relative">
      <button
        onClick={() => setOpen((o) => !o)}
        className="h-9 whitespace-nowrap rounded-md border border-border px-3 text-sm text-text-dim hover:bg-surface hover:text-text"
      >
        Clear ▾
      </button>
      {open && (
        <div className="absolute right-0 z-10 mt-1 w-56 overflow-hidden rounded-md border border-border bg-surface py-1 shadow-xl">
          <div className="px-3 pb-1 pt-1 text-[10px] uppercase tracking-wider text-text-dim">
            History
          </div>
          {item("Last hour", () => onClear(Math.floor(Date.now() / 1000) - 3600))}
          {item("Today", () => onClear(startOfToday()))}
          {item("All history", () => onClear(0))}
          <div className="my-1 border-t border-border" />
          <div className="px-3 pb-1 pt-1 text-[10px] uppercase tracking-wider text-text-dim">
            Site data
          </div>
          {item("Cookies, cache & site data", onClearData)}
          <div className="my-1 border-t border-border" />
          {item("Everything (history + site data)", onClearAll, true)}
        </div>
      )}
    </div>
  );
}

function BookmarksPane() {
  const [items, setItems] = useState<Bookmark[]>([]);
  const [loading, setLoading] = useState(true);

  const reload = () => {
    setLoading(true);
    listBookmarks()
      .then(setItems)
      .finally(() => setLoading(false));
  };
  useEffect(reload, []);

  const del = async (url: string) => {
    await removeBookmark(url);
    setItems((b) => b.filter((x) => x.url !== url));
  };

  if (loading)
    return <div className="py-16 text-center text-sm text-text-dim">Loading…</div>;
  if (items.length === 0)
    return (
      <div className="py-16 text-center text-sm text-text-dim">
        No bookmarks yet. Click the ☆ in the address bar to save a page.
      </div>
    );

  return (
    <div>
      {items.map((b) => (
        <Row
          key={b.id}
          favicon={b.favicon || undefined}
          title={b.title || b.url}
          url={b.url}
          meta=""
          onOpen={() => {
            void openInput(b.url);
            closeLibrary();
          }}
          onDelete={() => void del(b.url)}
        />
      ))}
    </div>
  );
}

function CredentialsPane() {
  const [items, setItems] = useState<Credential[]>([]);
  const [loading, setLoading] = useState(true);
  const [adding, setAdding] = useState(false);
  const [origin, setOrigin] = useState("");
  const [username, setUsername] = useState("");
  const [secret, setSecret] = useState("");
  const [copied, setCopied] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);

  const reload = () => {
    setLoading(true);
    listCredentials()
      .then(setItems)
      .finally(() => setLoading(false));
  };
  useEffect(reload, []);

  const save = async () => {
    setError(null);
    try {
      await addCredential(origin, username, secret);
      setOrigin("");
      setUsername("");
      setSecret("");
      setAdding(false);
      reload();
    } catch (e) {
      setError(String(e));
    }
  };

  const copy = async (id: number) => {
    setError(null);
    try {
      await copyCredential(id);
      setCopied(id);
      setTimeout(() => setCopied((c) => (c === id ? null : c)), 1500);
    } catch (e) {
      setError(`Copy failed: ${e}`);
    }
  };

  const del = async (id: number) => {
    await deleteCredential(id);
    setItems((c) => c.filter((x) => x.id !== id));
  };

  return (
    <div>
      <div className="mb-3 flex items-center justify-between">
        <p className="max-w-md text-xs text-text-dim">
          Passwords are stored in Windows Credential Manager, never in plaintext.
          The assistant can't read them, and Vault never fills them into pages —
          copy and paste yourself.
        </p>
        <button
          onClick={() => setAdding((a) => !a)}
          className="shrink-0 rounded-md border border-border px-3 py-1.5 text-sm text-text-dim hover:bg-surface hover:text-text"
        >
          {adding ? "Cancel" : "Add"}
        </button>
      </div>

      {adding && (
        <div className="mb-4 rounded-lg border border-border bg-surface p-4">
          <div className="flex flex-col gap-2">
            <input
              value={origin}
              onChange={(e) => setOrigin(e.target.value)}
              placeholder="Site (e.g. github.com)"
              spellCheck={false}
              className="h-9 rounded-md border border-border bg-bg px-3 text-sm text-text outline-none focus:border-accent"
            />
            <input
              value={username}
              onChange={(e) => setUsername(e.target.value)}
              placeholder="Username or email"
              spellCheck={false}
              autoComplete="off"
              className="h-9 rounded-md border border-border bg-bg px-3 text-sm text-text outline-none focus:border-accent"
            />
            <input
              type="password"
              value={secret}
              onChange={(e) => setSecret(e.target.value)}
              placeholder="Password"
              autoComplete="new-password"
              onKeyDown={(e) => {
                if (e.key === "Enter") void save();
              }}
              className="h-9 rounded-md border border-border bg-bg px-3 text-sm text-text outline-none focus:border-accent"
            />
          </div>
          {error && <div className="mt-2 text-xs text-danger">{error}</div>}
          <div className="mt-3 flex justify-end">
            <button
              onClick={() => void save()}
              disabled={!origin.trim() || !secret}
              className="rounded-md bg-accent px-4 py-1.5 text-sm font-semibold text-[#06110f] disabled:opacity-40"
            >
              Save password
            </button>
          </div>
        </div>
      )}

      {error && !adding && (
        <div className="mb-3 rounded-md border border-danger/40 bg-danger/10 px-3 py-2 text-xs text-danger">
          {error}
        </div>
      )}

      {loading ? (
        <div className="py-16 text-center text-sm text-text-dim">Loading…</div>
      ) : items.length === 0 ? (
        <div className="py-16 text-center text-sm text-text-dim">
          No saved passwords yet.
        </div>
      ) : (
        <div className="flex flex-col gap-1">
          {items.map((c) => (
            <div
              key={c.id}
              className="group flex items-center gap-3 rounded-md px-2 py-2 hover:bg-surface"
            >
              <span className="flex size-7 shrink-0 items-center justify-center rounded bg-surface-2 text-xs text-text-dim">
                {(c.origin[0] ?? "?").toUpperCase()}
              </span>
              <div className="min-w-0 flex-1">
                <div className="truncate text-sm text-text">{c.origin}</div>
                <div className="truncate text-xs text-text-dim">
                  {c.username || "—"} · ••••••••
                </div>
              </div>
              <button
                onClick={() => void copy(c.id)}
                className="shrink-0 rounded-md border border-border px-2.5 py-1 text-xs text-text-dim hover:border-accent hover:text-accent"
              >
                {copied === c.id ? "Copied ✓" : "Copy"}
              </button>
              <button
                onClick={() => void del(c.id)}
                aria-label="Delete"
                className="hidden size-6 shrink-0 items-center justify-center rounded text-text-dim hover:bg-border hover:text-danger group-hover:flex"
              >
                ×
              </button>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

function Row({
  favicon,
  title,
  url,
  meta,
  onOpen,
  onDelete,
}: {
  favicon?: string;
  title: string;
  url: string;
  meta: string;
  onOpen: () => void;
  onDelete: () => void;
}) {
  return (
    <div className="group flex items-center gap-3 rounded-md px-2 py-1.5 hover:bg-surface">
      <Favicon src={favicon} title={title} />
      <button onClick={onOpen} className="min-w-0 flex-1 text-left">
        <div className="truncate text-sm text-text">{title}</div>
        <div className="truncate text-xs text-text-dim">{url}</div>
      </button>
      {meta && <div className="shrink-0 text-xs text-text-dim">{meta}</div>}
      <button
        onClick={onDelete}
        aria-label="Remove"
        className="hidden size-6 shrink-0 items-center justify-center rounded text-text-dim hover:bg-border hover:text-danger group-hover:flex"
      >
        ×
      </button>
    </div>
  );
}

export default function Library() {
  const { open, tab } = useStore(libraryStore);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        closeLibrary();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open]);

  if (!open) return null;

  const TabBtn = ({ id, label }: { id: LibraryTab; label: string }) => (
    <button
      onClick={() => openLibrary(id)}
      className={`rounded-md px-3 py-1.5 text-sm ${
        tab === id
          ? "bg-surface-2 text-text"
          : "text-text-dim hover:bg-surface hover:text-text"
      }`}
    >
      {label}
    </button>
  );

  return (
    <div className="fixed inset-0 z-40 overflow-y-auto bg-bg">
      <div className="mx-auto max-w-2xl px-8 py-10">
        <div className="mb-6 flex items-center justify-between">
          <h1 className="text-xl font-semibold text-text">Library</h1>
          <button
            onClick={closeLibrary}
            className="rounded-md border border-border px-3 py-1.5 text-sm text-text-dim hover:bg-surface hover:text-text"
          >
            Close
          </button>
        </div>
        <div className="mb-6 flex gap-1">
          <TabBtn id="history" label="History" />
          <TabBtn id="bookmarks" label="Bookmarks" />
          <TabBtn id="passwords" label="Passwords" />
        </div>
        {tab === "history" ? (
          <HistoryPane />
        ) : tab === "bookmarks" ? (
          <BookmarksPane />
        ) : (
          <CredentialsPane />
        )}
      </div>
    </div>
  );
}
