import { approveGate, denyGate, gateNotice, gateStore } from "../lib/firewall";
import { useStore } from "../lib/store";

/* The Gate card (brief item 14): the human-approval boundary, rendered inside
 * the AI sidebar. The model can REQUEST open_url / save_note; nothing runs until
 * the user approves here. No "always allow" — every action is confirmed. */
export default function GateCards() {
  const { requests } = useStore(gateStore);
  const notice = useStore(gateNotice);
  if (!notice.message && requests.length === 0) return null;

  return (
    <div className="space-y-2">
      {notice.message && (
        <div role={notice.error ? "alert" : "status"} className="break-all rounded bg-surface-2 p-2 text-xs">
          <button className="float-right ml-2 underline" onClick={() => gateNotice.set({ message: "" })}>Dismiss</button>
          {notice.message}
        </div>
      )}
      {requests.map((req) => (
        <div
          key={req.id}
          className="rounded-lg border border-warn/50 bg-warn/5 p-3"
        >
          <div className="mb-1 flex items-center gap-2">
            <span
              className="rounded-full border border-warn/50 px-2 py-0.5 text-[10px] font-semibold uppercase tracking-wide text-warn"
              title="This action needs your approval before Vault runs it"
            >
              Approve within 5 min
            </span>
            <span className="text-[10px] text-text-dim">{req.tool}</span>
          </div>
          <div className="break-all text-sm text-text">{req.description}</div>
          {/* For a URL action, show the REAL host most prominently — that's
             what the user is actually deciding to trust. */}
          {req.host && (
            <div className="mt-1.5 flex items-baseline gap-2">
              <span className="text-[10px] uppercase tracking-wide text-text-dim">
                Going to
              </span>
              <span
                className={`font-mono text-sm font-semibold ${req.suspicious ? "text-danger" : "text-text"}`}
              >
                {req.host}
              </span>
            </div>
          )}
          {req.target && (
            <div className="mt-1 break-all rounded bg-surface-2 px-2 py-1 font-mono text-[11px] text-text-dim">
              {req.target}
            </div>
          )}
          {req.tool === "save_note" && (
            <div className="mt-2 text-xs text-text">
              <strong>Save locally and export to Markdown</strong>
              <div className="my-1 break-all">Source: <bdi>{req.note_source || "None"}</bdi></div>
              <pre tabIndex={0} aria-label="Note content" className="max-h-44 overflow-auto whitespace-pre-wrap break-all rounded bg-surface-2 p-2">
                {req.note_content ?? "Preview unavailable. Deny and request a new note."}
              </pre>
            </div>
          )}
          {req.suspicious && req.warning && (
            <div className="mt-1.5 rounded border border-danger/50 bg-danger/10 px-2 py-1 text-[11px] text-danger">
              ⚠ {req.warning}
            </div>
          )}
          <div className="mt-2.5 flex gap-2">
            <button
              disabled={req.tool === "save_note" && req.note_content == null}
              onClick={() => void approveGate(req.id)}
              className="flex-1 rounded-md bg-accent px-3 py-1.5 text-sm font-medium text-bg hover:opacity-90"
            >
              Approve
            </button>
            <button
              onClick={() => void denyGate(req.id)}
              className="flex-1 rounded-md border border-border px-3 py-1.5 text-sm text-text-dim hover:bg-surface-2 hover:text-text"
            >
              Deny
            </button>
          </div>
        </div>
      ))}
    </div>
  );
}
