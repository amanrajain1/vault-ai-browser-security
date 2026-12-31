import { Channel, invoke } from "@tauri-apps/api/core";

export interface ChatMessage {
  role: "system" | "user" | "assistant";
  content: string;
}

type AiEvent =
  | { type: "token"; text: string }
  | { type: "tripwire"; reasons: string[] }
  | { type: "done" }
  | { type: "error"; message: string };

/** Firewall context sent to Zone 1 alongside the chat so the core can build a
 * complete audit record and scan the page text with the injection tripwire. */
export interface FirewallContext {
  user_prompt: string;
  context_sources: string[];
  source_url: string;
  page_text: string;
  /** Hidden-content markers for the tripwire — scanned, never sent to the model. */
  hidden_text: string;
}

export interface StreamHandlers {
  onToken: (text: string) => void;
  onTripwire?: (reasons: string[]) => void;
  onDone: () => void;
  onError: (message: string) => void;
}

/** Stream a chat completion from the Rust core (which talks to Ollama). The
 * firewall parses tool calls out of the completed stream in Zone 1; the outcome
 * (plain answer vs. a pending Gate card) arrives on the `firewall:event` app
 * event, wired up in the sidebar. */
export async function chatStream(
  model: string,
  messages: ChatMessage[],
  handlers: StreamHandlers,
  firewallContext?: FirewallContext,
): Promise<void> {
  const channel = new Channel<AiEvent>();
  channel.onmessage = (event) => {
    if (event.type === "token") handlers.onToken(event.text);
    else if (event.type === "tripwire") handlers.onTripwire?.(event.reasons);
    else if (event.type === "done") handlers.onDone();
    else if (event.type === "error") handlers.onError(event.message);
  };
  await invoke("ai_chat", { model, messages, firewallContext, onEvent: channel });
}

/** Locally installed Ollama models; empty if Ollama isn't running. */
export function listModels(): Promise<string[]> {
  return invoke<string[]>("ai_models");
}
