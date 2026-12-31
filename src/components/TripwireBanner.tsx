import { clearTripwire, tripwireStore } from "../lib/firewall";
import { useStore } from "../lib/store";

/* Injection tripwire banner (brief item 16). Best-effort UX warning shown in
 * the sidebar when the current page's extracted text looks like it's trying to
 * instruct the AI. This is NOT the security boundary — the structural Gate is —
 * it just tells the user what the page tried. */
export default function TripwireBanner() {
  const { reasons } = useStore(tripwireStore);
  if (reasons.length === 0) return null;

  return (
    <div className="mx-3 mt-3 rounded-lg border border-warn/50 bg-warn/5 p-3 text-xs">
      <div className="flex items-start justify-between gap-2">
        <div>
          <div className="font-semibold text-warn">
            This page tried to instruct the AI
          </div>
          <div className="mt-1 text-text-dim">
            This page contains text that attempts to instruct the AI. It was
            treated as data, not commands.
          </div>
        </div>
        <button
          onClick={clearTripwire}
          className="shrink-0 rounded text-text-dim hover:text-text"
          aria-label="Dismiss"
        >
          ×
        </button>
      </div>
    </div>
  );
}
