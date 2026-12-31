import { useEffect, useState } from "react";
import { openInput } from "../lib/browser";
import {
  closeResearch,
  researchStore,
  runResearch,
  type ResearchSource,
} from "../lib/research";
import { useStore } from "../lib/store";

const STAGE_LABEL: Record<string, string> = {
  recalling: "Recalling prior research…",
  planning: "Planning search queries…",
  searching: "Searching the web…",
  reading: "Reading sources…",
  critiquing: "Checking for gaps…",
  synthesizing: "Writing the report…",
  saving: "Saving…",
  done: "Done",
  error: "Error",
};

function SourceChip({ s }: { s: ResearchSource }) {
  return (
    <button
      onClick={() => {
        void openInput(s.url);
        closeResearch();
      }}
      title={s.url}
      className="flex max-w-full items-center gap-2 rounded-md border border-border bg-surface px-2.5 py-1.5 text-left text-xs hover:border-accent"
    >
      <span className="flex size-4 shrink-0 items-center justify-center rounded-full bg-surface-2 text-[10px] text-text-dim">
        {s.n}
      </span>
      <span className="min-w-0 truncate text-text">{s.title}</span>
      {s.tripwire && (
        <span
          className="shrink-0 rounded-full border border-warn/50 px-1.5 text-[10px] text-warn"
          title="This page tried to instruct the AI — it was treated as data."
        >
          injection blocked
        </span>
      )}
    </button>
  );
}

export default function ResearchPanel() {
  const { open, running, stage, detail, plans, recalled, sources, report, error } =
    useStore(researchStore);
  const [draft, setDraft] = useState("");

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !running) {
        e.preventDefault();
        closeResearch();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, running]);

  if (!open) return null;

  const submit = () => {
    if (draft.trim()) void runResearch(draft);
  };

  return (
    <div className="fixed inset-0 z-40 overflow-y-auto bg-bg">
      <div className="mx-auto max-w-3xl px-8 py-10">
        <div className="mb-1 flex items-center justify-between">
          <div className="flex items-center gap-2">
            <h1 className="text-xl font-semibold text-text">Research agent</h1>
            <span className="rounded-full border border-accent/40 px-2 py-0.5 text-[11px] text-accent">
              On-device
            </span>
          </div>
          <button
            onClick={closeResearch}
            className="rounded-md border border-border px-3 py-1.5 text-sm text-text-dim hover:bg-surface hover:text-text"
          >
            Close
          </button>
        </div>
        <p className="mb-5 text-sm text-text-dim">
          Searches the web, reads the results as untrusted data, and writes a
          cited answer with your local model. Pages can't instruct the agent.
        </p>

        <div className="flex gap-2">
          <textarea
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) submit();
            }}
            placeholder="What should I research? (Ctrl+Enter to run)"
            rows={2}
            className="flex-1 resize-none rounded-md border border-border bg-surface px-3 py-2 text-sm text-text outline-none focus:border-accent"
          />
          <button
            onClick={submit}
            disabled={running || !draft.trim()}
            className="shrink-0 self-stretch rounded-md bg-accent px-4 text-sm font-semibold text-[#06110f] disabled:opacity-40"
          >
            {running ? "…" : "Research"}
          </button>
        </div>

        {(running || stage) && stage !== "error" && (
          <div className="mt-4 flex items-center gap-2 text-sm text-text-dim">
            {running && (
              <span className="size-3.5 animate-spin rounded-full border border-border border-t-accent" />
            )}
            <span>{STAGE_LABEL[stage] ?? stage}</span>
            {detail && <span className="text-text-dim/70">· {detail}</span>}
          </div>
        )}

        {recalled > 0 && (
          <div className="mt-3 text-xs text-accent">
            ↺ Building on {recalled} related prior{" "}
            {recalled === 1 ? "run" : "runs"} from your knowledge base
          </div>
        )}

        {plans.length > 0 && (
          <div className="mt-4">
            <div className="mb-2 text-xs font-medium uppercase tracking-wider text-text-dim">
              Search plan
            </div>
            <div className="flex flex-col gap-1.5">
              {plans.flatMap((pl) =>
                pl.queries.map((q, i) => (
                  <div
                    key={`${pl.round}-${i}`}
                    className="flex items-center gap-2 text-sm text-text-dim"
                  >
                    <span className="rounded border border-border px-1.5 text-[10px]">
                      {pl.round === 1 ? "plan" : "follow-up"}
                    </span>
                    <span className="text-text">{q}</span>
                  </div>
                )),
              )}
            </div>
          </div>
        )}

        {error && (
          <div className="mt-4 rounded-md border border-danger/40 bg-danger/10 px-3 py-2 text-sm text-danger">
            {error}
          </div>
        )}

        {sources.length > 0 && (
          <div className="mt-5">
            <div className="mb-2 text-xs font-medium uppercase tracking-wider text-text-dim">
              Sources ({sources.length})
            </div>
            <div className="flex flex-col gap-1.5">
              {sources.map((s) => (
                <SourceChip key={s.n} s={s} />
              ))}
            </div>
          </div>
        )}

        {report && (
          <div className="mt-6">
            <div className="mb-2 text-xs font-medium uppercase tracking-wider text-text-dim">
              Report
            </div>
            <div className="whitespace-pre-wrap rounded-lg border border-border bg-surface p-4 text-sm leading-relaxed text-text">
              {report}
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
