import { Channel, invoke } from "@tauri-apps/api/core";
import { setChromeExpanded } from "./browser";
import { closePalette } from "./palette";
import { settingsStore } from "./settings";
import { createStore } from "./store";

/* The Research Agent panel. Drives the Rust `research_run` background agent and
 * streams its progress. On-device by default: it uses the local chat model. */

export interface ResearchSource {
  n: number;
  title: string;
  url: string;
  tripwire: boolean;
}

type ResearchEvent =
  | { type: "status"; stage: string; detail: string }
  | { type: "plan"; queries: string[]; round: number }
  | { type: "recall"; count: number }
  | { type: "source"; n: number; title: string; url: string; tripwire: boolean }
  | { type: "token"; text: string }
  | { type: "done"; saved_id: number | null }
  | { type: "error"; message: string };

export interface ResearchPlan {
  round: number;
  queries: string[];
}

interface ResearchState {
  open: boolean;
  running: boolean;
  prompt: string;
  stage: string;
  detail: string;
  plans: ResearchPlan[];
  recalled: number;
  sources: ResearchSource[];
  report: string;
  error: string | null;
}

const EMPTY: ResearchState = {
  open: false,
  running: false,
  prompt: "",
  stage: "",
  detail: "",
  plans: [],
  recalled: 0,
  sources: [],
  report: "",
  error: null,
};

export const researchStore = createStore<ResearchState>({ ...EMPTY });

export function openResearch() {
  closePalette();
  void setChromeExpanded(true);
  researchStore.set({ open: true });
}

export function closeResearch() {
  if (!researchStore.get().open) return;
  researchStore.set({ open: false });
  void setChromeExpanded(false);
}

/** Kick off a research run. Streams status → sources → report tokens → done. */
export async function runResearch(prompt: string) {
  const p = prompt.trim();
  if (!p || researchStore.get().running) return;
  // On-device by default: the local chat model (never a cloud id here).
  const model = settingsStore.get().model;

  researchStore.set({
    running: true,
    prompt: p,
    stage: "recalling",
    detail: "",
    plans: [],
    recalled: 0,
    sources: [],
    report: "",
    error: null,
  });

  const channel = new Channel<ResearchEvent>();
  channel.onmessage = (ev) => {
    switch (ev.type) {
      case "status":
        researchStore.set({ stage: ev.stage, detail: ev.detail });
        break;
      case "plan":
        researchStore.set((s) => ({
          plans: [...s.plans, { round: ev.round, queries: ev.queries }],
        }));
        break;
      case "recall":
        researchStore.set({ recalled: ev.count });
        break;
      case "source":
        researchStore.set((s) => ({
          sources: [
            ...s.sources,
            { n: ev.n, title: ev.title, url: ev.url, tripwire: ev.tripwire },
          ],
        }));
        break;
      case "token":
        researchStore.set((s) => ({
          report: s.report + ev.text,
          stage: "synthesizing",
        }));
        break;
      case "done":
        researchStore.set({ running: false, stage: "done" });
        break;
      case "error":
        researchStore.set({ running: false, error: ev.message, stage: "error" });
        break;
    }
  };

  try {
    await invoke("research_run", { prompt: p, model, onEvent: channel });
  } catch (e) {
    researchStore.set({ running: false, error: String(e), stage: "error" });
  }
}
