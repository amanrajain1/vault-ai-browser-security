import { useEffect, useMemo, useRef, useState } from "react";
import {
  searchHistory,
  searchHistorySemantic,
  type HistoryEntry,
} from "../lib/browser";
import {
  buildCommands,
  historyCommand,
  navigateCommandFor,
  saveWorkspaceCommandFor,
  type PaletteCommand,
} from "../lib/commands";
import { fuzzyMatch } from "../lib/fuzzy";
import { closePalette, paletteStore } from "../lib/palette";
import { useStore } from "../lib/store";
import { refreshWorkspaces } from "../lib/workspaces";

function Highlight({ text, matched }: { text: string; matched: number[] }) {
  if (matched.length === 0) return <>{text}</>;
  const set = new Set(matched);
  return (
    <>
      {[...text].map((ch, i) =>
        set.has(i) ? (
          <span key={i} className="text-accent">
            {ch}
          </span>
        ) : (
          <span key={i}>{ch}</span>
        ),
      )}
    </>
  );
}

interface Ranked {
  cmd: PaletteCommand;
  matched: number[];
}

export default function CommandPalette() {
  const { open } = useStore(paletteStore);
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState(0);
  const [history, setHistory] = useState<Ranked[]>([]);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);

  // Reset and focus each time the palette opens.
  useEffect(() => {
    if (open) {
      setQuery("");
      setSelected(0);
      setHistory([]);
      void refreshWorkspaces();
      // Focus after the native chrome resize settles.
      requestAnimationFrame(() => inputRef.current?.focus());
    }
  }, [open]);

  const commandResults = useMemo<Ranked[]>(() => {
    if (!open) return [];
    const q = query.trim();
    const ranked: { cmd: PaletteCommand; score: number; matched: number[] }[] =
      [];
    for (const cmd of buildCommands()) {
      const hay = `${cmd.title} ${cmd.keywords ?? ""} ${cmd.subtitle ?? ""}`;
      const m = fuzzyMatch(q, hay);
      if (m) {
        // matched indices are against `hay`; keep only those within the title.
        const titleMatched = m.matched.filter((i) => i < cmd.title.length);
        ranked.push({ cmd, score: m.score, matched: titleMatched });
      }
    }
    ranked.sort((a, b) => b.score - a.score);
    const out: Ranked[] = ranked.map(({ cmd, matched }) => ({ cmd, matched }));

    // A `save workspace <name>` query offers to save the current tabs.
    const saveWs = saveWorkspaceCommandFor(q);
    if (saveWs) out.unshift({ cmd: saveWs, matched: [] });
    // A query that looks like a URL/search always offers a navigate action.
    const nav = navigateCommandFor(q);
    if (nav) out.unshift({ cmd: nav, matched: [] });
    return out;
  }, [open, query]);

  // History search: on-device SEMANTIC (vector) ranking merged with substring
  // for exact hits, deduped by url. Debounced so typing doesn't spam the backend.
  useEffect(() => {
    if (!open) return;
    const q = query.trim();
    if (q.length < 2) {
      setHistory([]);
      return;
    }
    let cancelled = false;
    const t = setTimeout(() => {
      Promise.all([
        searchHistorySemantic(q, 6).catch(() => []),
        searchHistory(q, 6).catch(() => []),
      ])
        .then(([semantic, substring]) => {
          if (cancelled) return;
          const seen = new Set<string>();
          const merged: HistoryEntry[] = [];
          for (const r of [...semantic, ...substring] as HistoryEntry[]) {
            if (seen.has(r.url)) continue;
            seen.add(r.url);
            merged.push(r);
          }
          setHistory(
            merged
              .slice(0, 8)
              .map((r) => ({ cmd: historyCommand(r), matched: [] })),
          );
        })
        .catch(() => {});
    }, 120);
    return () => {
      cancelled = true;
      clearTimeout(t);
    };
  }, [open, query]);

  const results = useMemo<Ranked[]>(
    () => [...commandResults, ...history],
    [commandResults, history],
  );

  useEffect(() => {
    if (selected >= results.length) setSelected(Math.max(0, results.length - 1));
  }, [results, selected]);

  useEffect(() => {
    const el = listRef.current?.querySelector<HTMLElement>(
      `[data-idx="${selected}"]`,
    );
    el?.scrollIntoView({ block: "nearest" });
  }, [selected]);

  if (!open) return null;

  const runSelected = () => {
    const chosen = results[selected];
    if (!chosen) return;
    closePalette();
    void chosen.cmd.run();
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    switch (e.key) {
      case "Escape":
        e.preventDefault();
        closePalette();
        break;
      case "ArrowDown":
        e.preventDefault();
        setSelected((s) => Math.min(s + 1, results.length - 1));
        break;
      case "ArrowUp":
        e.preventDefault();
        setSelected((s) => Math.max(s - 1, 0));
        break;
      case "Enter":
        e.preventDefault();
        runSelected();
        break;
    }
  };

  let lastGroup = "";

  return (
    <div
      className="fixed inset-0 z-50 flex justify-center bg-black/50 pt-[12vh]"
      onClick={closePalette}
    >
      <div
        className="flex max-h-[70vh] w-[min(640px,90vw)] flex-col overflow-hidden rounded-xl border border-border bg-surface shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <input
          ref={inputRef}
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setSelected(0);
          }}
          onKeyDown={onKeyDown}
          spellCheck={false}
          placeholder="Type a command, URL, or search…"
          className="w-full select-text border-b border-border bg-transparent px-4 py-3.5 text-[15px] text-text outline-none placeholder:text-text-dim"
        />
        <div ref={listRef} className="min-h-0 flex-1 overflow-y-auto py-1.5">
          {results.length === 0 ? (
            <div className="px-4 py-6 text-center text-sm text-text-dim">
              No matching commands
            </div>
          ) : (
            results.map(({ cmd, matched }, idx) => {
              const header =
                cmd.group !== lastGroup ? ((lastGroup = cmd.group), cmd.group) : null;
              return (
                <div key={cmd.id}>
                  {header && (
                    <div className="px-4 pb-1 pt-2 text-[10px] font-semibold uppercase tracking-wide text-text-dim">
                      {header}
                    </div>
                  )}
                  <div
                    data-idx={idx}
                    onClick={runSelected}
                    onMouseMove={() => setSelected(idx)}
                    className={`mx-1.5 flex cursor-default items-center gap-3 rounded-md px-2.5 py-2 ${
                      idx === selected ? "bg-surface-2" : ""
                    }`}
                  >
                    <div className="min-w-0 flex-1">
                      <div className="truncate text-sm text-text">
                        <Highlight text={cmd.title} matched={matched} />
                      </div>
                      {cmd.subtitle && (
                        <div className="truncate text-xs text-text-dim">
                          {cmd.subtitle}
                        </div>
                      )}
                    </div>
                    {idx === selected && (
                      <kbd className="shrink-0 rounded border border-border px-1.5 py-0.5 text-[10px] text-text-dim">
                        ↵
                      </kbd>
                    )}
                  </div>
                </div>
              );
            })
          )}
        </div>
      </div>
    </div>
  );
}
