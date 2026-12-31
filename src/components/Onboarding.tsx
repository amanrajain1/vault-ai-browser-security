import { useEffect, type ReactNode } from "react";
import { useStore } from "../lib/store";
import {
  finishTour,
  nextStep,
  onboardingStore,
  prevStep,
} from "../lib/onboarding";

interface Step {
  tag: string;
  title: string;
  body: string;
  icon: ReactNode;
}

const STEPS: Step[] = [
  {
    tag: "Welcome",
    title: "A browser where the web can't give orders",
    body: "Vault treats every page as untrusted data — never as instructions. The AI can read what you're looking at, but it can't act on your behalf without your explicit approval.",
    icon: (
      <path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z" />
    ),
  },
  {
    tag: "Assistant",
    title: "An on-device assistant",
    body: "Open it with the chat button in the toolbar or press Ctrl + / . It runs locally through Ollama, so your prompts and page text never leave your machine. (Install Ollama and pull a model to enable it — Vault auto-selects one.)",
    icon: (
      <path d="M21 11.5a8.38 8.38 0 0 1-.9 3.8 8.5 8.5 0 0 1-7.6 4.7 8.38 8.38 0 0 1-3.8-.9L3 21l1.9-5.7a8.38 8.38 0 0 1-.9-3.8 8.5 8.5 0 0 1 4.7-7.6 8.38 8.38 0 0 1 3.8-.9h.5a8.48 8.48 0 0 1 8 8v.5z" />
    ),
  },
  {
    tag: "The Action Firewall",
    title: "You approve every real action",
    body: "When the AI wants to open a link or save a note, Vault shows a confirmation card with the exact destination — and does nothing until you approve it. A hostile page can't command the assistant into acting.",
    icon: (
      <>
        <path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z" />
        <path d="M9 12l2 2 4-4" />
      </>
    ),
  },
  {
    tag: "Command palette",
    title: "Everything is one shortcut away",
    body: "Press Ctrl + K to search tabs and history, switch on reader mode, save or restore workspaces, open settings, or send feedback — all from one place.",
    icon: (
      <>
        <rect x="3" y="4" width="18" height="16" rx="2" />
        <path d="M7 9l3 3-3 3M13 15h4" />
      </>
    ),
  },
  {
    tag: "Audit log",
    title: "Nothing happens off the record",
    body: "Press Ctrl + Shift + A to open a tamper-evident, hash-chained log of every AI interaction — what it saw, what it asked to do, and what you approved. Exportable any time.",
    icon: (
      <>
        <path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z" />
        <path d="M14 2v6h6M9 13l2 2 4-4" />
      </>
    ),
  },
];

export default function Onboarding() {
  const { open, step } = useStore(onboardingStore);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        finishTour();
      } else if (e.key === "ArrowRight" || e.key === "Enter") {
        e.preventDefault();
        if (onboardingStore.get().step >= STEPS.length - 1) finishTour();
        else nextStep();
      } else if (e.key === "ArrowLeft") {
        e.preventDefault();
        prevStep();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [open]);

  if (!open) return null;

  const s = STEPS[Math.min(step, STEPS.length - 1)];
  const last = step >= STEPS.length - 1;

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-bg/95 p-6">
      <div className="w-full max-w-md rounded-2xl border border-border bg-surface p-8 shadow-2xl">
        <div className="mb-5 flex size-12 items-center justify-center rounded-xl border border-border bg-surface-2 text-accent">
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.8"
            strokeLinecap="round"
            strokeLinejoin="round"
            className="size-6"
          >
            {s.icon}
          </svg>
        </div>

        <div className="mb-1 text-xs font-medium uppercase tracking-wider text-accent">
          {s.tag}
        </div>
        <h2 className="mb-2.5 text-xl font-semibold text-text">{s.title}</h2>
        <p className="text-sm leading-relaxed text-text-dim">{s.body}</p>

        <div className="mt-7 flex items-center justify-between">
          <div className="flex gap-1.5">
            {STEPS.map((_, i) => (
              <span
                key={i}
                className={`h-1.5 rounded-full transition-all ${
                  i === step ? "w-5 bg-accent" : "w-1.5 bg-border"
                }`}
              />
            ))}
          </div>
          <div className="flex items-center gap-2">
            {step > 0 && (
              <button
                onClick={() => prevStep()}
                className="rounded-md px-3 py-1.5 text-sm text-text-dim hover:text-text"
              >
                Back
              </button>
            )}
            <button
              onClick={() => (last ? finishTour() : nextStep())}
              className="rounded-md bg-accent px-4 py-1.5 text-sm font-semibold text-[#06110f] hover:brightness-110"
            >
              {last ? "Start browsing" : "Next"}
            </button>
          </div>
        </div>

        {!last && (
          <button
            onClick={() => finishTour()}
            className="mt-4 w-full text-center text-xs text-text-dim hover:text-text"
          >
            Skip tour
          </button>
        )}
      </div>
    </div>
  );
}
