import { useEffect, useState } from "react";
import {
  auditExportJson,
  auditList,
  auditVerify,
  type AuditRow,
  type VerifyResult,
} from "../lib/firewall";
import { auditViewerStore, closeAuditViewer } from "../lib/auditViewer";
import { useStore } from "../lib/store";

/* The audit viewer (brief item 15): a full-window overlay (Ctrl+Shift+A) that
 * shows every AI interaction — prompt, context sources, model, full output, any
 * tool call requested, the user's approve/deny, and the result. Append-only and
 * exportable. Surfaced proudly: this is a feature, not a debug panel. */

function fmtTime(ts: number): string {
  try {
    return new Date(ts * 1000).toLocaleString();
  } catch {
    return String(ts);
  }
}

function DecisionBadge({ row }: { row: AuditRow }) {
  const map: Record<string, string> = {
    approved: "border-accent/50 text-accent",
    denied: "border-danger/50 text-danger",
    expired: "border-border text-text-dim",
    failed: "border-danger text-danger",
    authorized: "border-warn text-warn",
    pending: "border-warn/50 text-warn",
    auto: "border-border text-text-dim",
    none: "border-border text-text-dim",
  };
  const cls = map[row.decision] ?? "border-border text-text-dim";
  const label =
    row.decision === "auto" ? "text answer" : row.decision;
  return (
    <span className={`rounded-full border px-2 py-0.5 text-[10px] uppercase ${cls}`}>
      {label}
    </span>
  );
}

export default function AuditViewer() {
  const { open } = useStore(auditViewerStore);
  const [rows, setRows] = useState<AuditRow[]>([]);
  const [expanded, setExpanded] = useState<Set<number>>(new Set());
  const [copied, setCopied] = useState(false);
  const [error, setError] = useState("");
  const [verify, setVerify] = useState<VerifyResult | null>(null);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && auditViewerStore.get().open) {
        e.preventDefault();
        closeAuditViewer();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  useEffect(() => {
    if (open) {
      let active = true;
      setError("");
      setVerify(null);
      setRows([]);
      void Promise.all([auditList(300), auditVerify()])
        .then(([entries, check]) => {
          if (active) { setRows(entries); setVerify(check); }
        })
        .catch(() => { if (active) setError("Could not load or verify the audit log."); });
      setExpanded(new Set());
      setCopied(false);
      return () => { active = false; };
    }
  }, [open]);

  if (!open) return null;

  const toggle = (id: number) =>
    setExpanded((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  const doExport = async () => {
    setError("");
    setCopied(false);
    try {
      const json = await auditExportJson();
      await navigator.clipboard.writeText(json);
      setCopied(true);
      setTimeout(() => setCopied(false), 2000);
    } catch {
      setError("Could not copy the audit log. Check clipboard access.");
    }
  };

  return (
    <div className="fixed inset-0 z-40 overflow-y-auto bg-bg">
      <div className="mx-auto max-w-3xl px-8 py-10">
        <div className="mb-2 flex items-center justify-between">
          <h1 className="text-xl font-semibold text-text">Audit log</h1>
          <div className="flex items-center gap-2">
            <button
              onClick={() => void doExport()}
              className="rounded-md border border-border px-3 py-1.5 text-sm text-text-dim hover:bg-surface hover:text-text"
            >
              {copied ? "Copied JSON" : "Copy recent JSON"}
            </button>
            <button
              onClick={closeAuditViewer}
              className="rounded-md border border-border px-3 py-1.5 text-sm text-text-dim hover:bg-surface hover:text-text"
            >
              Done (Esc)
            </button>
          </div>
        </div>
        <p className="mb-3 text-xs text-text-dim">
          Local records can include your prompts,
          which pages fed the context, the model, its full output, any action it
          requested and your decision. Copying puts up to 1,000 recent records on your system clipboard.
        </p>
        {error && <div role="alert" className="text-danger">{error}</div>}
        {verify && (
          <div
            className={`mb-6 inline-flex items-center gap-2 rounded-md border px-2.5 py-1 text-[11px] ${
              verify.ok
                ? "border-accent/40 text-accent"
                : "border-danger/50 bg-danger/10 text-danger"
            }`}
            title="Checks consistency of stored entries. Cannot detect removal of the end of the log or a fully rewritten chain."
          >
            {verify.ok ? (
              <>✓ Chain verified — {verify.rows_checked} entries consistent</>
            ) : (
              <>
                ✗ Chain mismatch at entry #
                {verify.broken_id}
              </>
            )}
          </div>
        )}

        {verify && rows.length === 0 && (
          <div className="mt-10 text-center text-sm text-text-dim">
            No interactions recorded yet.
          </div>
        )}

        <div className="space-y-2">
          {rows.map((row) => {
            const isOpen = expanded.has(row.id);
            return (
              <div
                key={row.id}
                className="rounded-lg border border-border bg-surface"
              >
                <button
                  onClick={() => toggle(row.id)}
                  className="flex w-full items-center gap-3 px-4 py-3 text-left"
                >
                  <span className="text-text-dim">{isOpen ? "▾" : "▸"}</span>
                  <span className="min-w-0 flex-1 truncate text-sm text-text">
                    {row.user_prompt || "(no prompt)"}
                  </span>
                  {row.tripwire && (
                    <span
                      className="rounded-full border border-warn/50 px-2 py-0.5 text-[10px] text-warn"
                      title="The page context tripped the injection tripwire"
                    >
                      tripwire
                    </span>
                  )}
                  {row.tool_name && (
                    <span className="rounded-full border border-border px-2 py-0.5 text-[10px] text-text-dim">
                      {row.tool_name}
                    </span>
                  )}
                  <DecisionBadge row={row} />
                  <span className="shrink-0 text-[10px] text-text-dim">
                    {fmtTime(row.ts)}
                  </span>
                </button>

                {isOpen && (
                  <div className="space-y-3 border-t border-border px-4 py-3 text-xs">
                    <Field label="Model">{row.model || "—"}</Field>
                    <Field label="Context sources">
                      {row.context_sources.length
                        ? row.context_sources.join(", ")
                        : "none"}
                    </Field>
                    {row.tool_name && (
                      <>
                        <Field label="Action requested">
                          {row.tool_name}
                          {row.gated ? " (gated)" : ""}
                        </Field>
                        {row.tool_target && (
                          <Field label="Target">{row.tool_target}</Field>
                        )}
                        <Field label="Result">{row.result || "—"}</Field>
                      </>
                    )}
                    {row.notes && <Field label="Notes">{row.notes}</Field>}
                    <div>
                      <div className="mb-1 text-text-dim">Full model output</div>
                      <pre className="max-h-64 overflow-auto whitespace-pre-wrap rounded bg-surface-2 p-2 font-mono text-[11px] text-text">
                        {row.model_output || "(empty)"}
                      </pre>
                    </div>
                  </div>
                )}
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}

function Field({
  label,
  children,
}: {
  label: string;
  children: React.ReactNode;
}) {
  return (
    <div className="flex gap-2">
      <div className="w-32 shrink-0 text-text-dim">{label}</div>
      <div className="min-w-0 flex-1 break-words text-text">{children}</div>
    </div>
  );
}
