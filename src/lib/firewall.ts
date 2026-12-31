import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { createStore } from "./store";

/* Frontend glue for the Action Firewall (Zone 1 owns the logic; this only
 * renders requests and forwards the user's approve/deny). */

export interface GateRequest {
  id: string;
  tool: string;
  /** Plain-English description of the action. */
  description: string;
  /** The EXACT target (full URL, or note title + destination). */
  target: string;
  note_content?: string | null;
  note_source?: string | null;
  /** For open_url: the real host, shown prominently so the user judges where
   * they're going. Null for non-URL tools. */
  host?: string | null;
  /** True when the target looks deceptive (punycode / lookalike / creds). */
  suspicious?: boolean;
  /** Why it was flagged, if suspicious. */
  warning?: string | null;
}

/** Pending Gate requests awaiting user approval, newest last. */
export const gateStore = createStore<{ requests: GateRequest[] }>({
  requests: [],
});

/** The last injection-tripwire hit for the current page context (banner). */
export const tripwireStore = createStore<{ reasons: string[] }>({
  reasons: [],
});

export function clearTripwire() {
  if (tripwireStore.get().reasons.length) tripwireStore.set({ reasons: [] });
}

export function setTripwire(reasons: string[]) {
  tripwireStore.set({ reasons });
}

function addGate(req: GateRequest) {
  gateStore.set((s) => ({ requests: [...s.requests, req] }));
}

function removeGate(id: string) {
  gateStore.set((s) => ({ requests: s.requests.filter((r) => r.id !== id) }));
}

export const gateNotice = createStore({ message: "", error: false });
const deciding = new Set<string>();

async function decide(id: string, approve: boolean) {
  if (deciding.has(id)) return;
  deciding.add(id);
  gateNotice.set({ message: "", error: false });
  try {
    const result = await invoke<string | null>(approve ? "gate_approve" : "gate_deny", { id });
    removeGate(id);
    gateNotice.set({ message: result || "Request denied.", error: false });
  } catch (error) {
    if (String(error) === "Request expired" || String(error) === "Outcome unrecorded") {
      removeGate(id);
      gateNotice.set({ message: String(error) === "Request expired" ? "Request expired. No action ran." : "The action was attempted but the audit update failed. Check the destination before retrying.", error: true });
      return;
    }
    if (String(error).includes("no such pending gate request")) removeGate(id);
    gateNotice.set({
      message: "Could not confirm the decision. Check the audit log before trying again.",
      error: true,
    });
  } finally {
    deciding.delete(id);
  }
}

export const approveGate = (id: string) => decide(id, true);
export const denyGate = (id: string) => decide(id, false);

export interface AuditRow {
  id: number;
  ts: number;
  user_prompt: string;
  context_sources: string[];
  model: string;
  model_output: string;
  tool_name: string | null;
  tool_target: string | null;
  gated: boolean;
  decision: string;
  result: string;
  tripwire: boolean;
  notes: string;
}

export function auditList(limit = 200): Promise<AuditRow[]> {
  return invoke<AuditRow[]>("audit_list", { limit });
}

export function auditExportJson(): Promise<string> {
  return invoke<string>("audit_export_json");
}

export interface VerifyResult {
  ok: boolean;
  broken_id: number | null;
  rows_checked: number;
}

/** Verify the append-only audit hash chain (tamper evidence). */
export function auditVerify(): Promise<VerifyResult> {
  return invoke<VerifyResult>("audit_verify");
}

/** The firewall outcome event for a completed turn (emitted from Zone 1). */
type FirewallEvent =
  | { kind: "answer"; text: string }
  | { kind: "gate_pending"; id: string; text: string };

type FirewallListener = (ev: FirewallEvent) => void;
let firewallListener: FirewallListener = () => {};
export function onFirewallEvent(fn: FirewallListener) {
  firewallListener = fn;
}

let initialized = false;
/** Register the firewall event listeners once, at app start. */
export async function initFirewall(): Promise<void> {
  if (initialized) return;
  initialized = true;
  await listen<GateRequest>("gate:request", (e) => addGate(e.payload));
  await listen<{ id: string; status: string }>("gate:resolved", (e) => {
    removeGate(e.payload.id);
    if (e.payload.status === "expired") gateNotice.set({ message: "Request expired after five minutes. No action ran.", error: false });
    if (e.payload.status === "audit_error") gateNotice.set({ message: "Audit update failed. Check the destination and audit log before retrying.", error: true });
  });
  await listen<FirewallEvent>("firewall:event", (e) =>
    firewallListener(e.payload),
  );
}
