//! Zone 2 boundary: the AI client. All LLM traffic goes through the trusted
//! Rust core (not frontend fetch) so there is no CORS problem and, crucially,
//! the firewall can later parse tool calls out of the model's stream HERE,
//! before anything reaches Zone 1 side effects. The model's output is treated
//! as untrusted input.

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::{AppHandle, Runtime};

use crate::firewall::{self, tripwire, InteractionContext};
use crate::tabs::require_chrome;

const DEFAULT_OLLAMA: &str = "http://localhost:11434";

#[derive(Deserialize)]
pub struct ChatMessage {
    role: String,
    content: String,
}

impl ChatMessage {
    pub fn role(&self) -> &str {
        &self.role
    }
    pub fn content(&self) -> &str {
        &self.content
    }
}

/// The firewall context the frontend passes alongside the chat messages so the
/// Rust core can build a complete audit record and run the injection tripwire.
/// All fields are optional/defaulted so a bare chat still works.
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct FirewallContext {
    /// The user's latest prompt (the real instruction), for the audit record.
    pub user_prompt: String,
    /// URL(s)/title(s) of pages that fed the <page_content> envelope.
    pub context_sources: Vec<String>,
    /// URL of the page being discussed (source for an exported note).
    pub source_url: String,
    /// The extracted page text (Zone 3 data) to scan with the tripwire. Not sent
    /// to the model here — it's already inside the messages — only scanned.
    pub page_text: String,
    /// Hidden-content markers (display:none / white-on-white / HTML comments)
    /// the extractor surfaced. Scanned by the tripwire but NEVER sent to the
    /// model (least exposure — the visible text is all the AI reads).
    pub hidden_text: String,
}

/// Streamed back to the sidebar over an IPC channel, one event per chunk.
///
/// `Token` events stream the model text live (unchanged). After the stream
/// ends, the firewall parses the FULL output; the outcome (a plain answer, or a
/// pending Gate card) arrives separately on the `firewall:event` app event, and
/// a `tripwire` flag on `firewall:tripwire`. `Tripwire` here is a convenience
/// pre-signal emitted before streaming when the page context looks hostile.
#[derive(Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AiEvent {
    Token { text: String },
    Tripwire { reasons: Vec<String> },
    Done,
    Error { message: String },
}

fn ollama_base() -> String {
    std::env::var("VAULT_OLLAMA_URL").unwrap_or_else(|_| DEFAULT_OLLAMA.to_string())
}

/// List locally available Ollama models (GET /api/tags). Returns an empty list
/// (not an error) when Ollama isn't running, so the UI can show a friendly hint.
#[tauri::command]
pub async fn ai_models<R: Runtime>(webview: tauri::Webview<R>) -> Result<Vec<String>, String> {
    require_chrome(&webview)?;
    let url = format!("{}/api/tags", ollama_base());
    let resp = match reqwest::get(&url).await {
        Ok(r) => r,
        Err(_) => return Ok(vec![]),
    };
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    let models = body["models"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|m| m["name"].as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    Ok(models)
}

/// Stream a chat completion from Ollama, emitting one AiEvent per token chunk
/// on `on_event`. Errors (including Ollama being down) are delivered as an
/// Error event rather than a rejected promise, so the sidebar can render them.
#[tauri::command]
pub async fn ai_chat<R: Runtime>(
    app: AppHandle<R>,
    webview: tauri::Webview<R>,
    model: String,
    messages: Vec<ChatMessage>,
    #[allow(non_snake_case)] firewallContext: Option<FirewallContext>,
    on_event: Channel<AiEvent>,
) -> Result<(), String> {
    require_chrome(&webview)?;

    let fw = firewallContext.unwrap_or_default();

    // Injection tripwire (item 16): scan the untrusted page text BEFORE the
    // model runs and surface a banner. UX only — the structural gate is the real
    // defense and runs regardless of what this finds.
    let trip = tripwire::scan_all(&fw.page_text, &fw.hidden_text);
    if trip.triggered {
        let _ = on_event.send(AiEvent::Tripwire {
            reasons: trip.reasons.clone(),
        });
    }

    // Route cloud models (model = "<provider>:<id>") to the BYOK cloud clients;
    // bare model names stay on the local Ollama path below. Cloud output goes
    // through the SAME firewall as local — a cloud model's tool calls are still
    // parsed, audited, and gated. There is no gate bypass for cloud.
    if let (Some(provider), bare) = crate::cloud::route(&model) {
        if let Some(full_output) =
            crate::cloud::chat_stream(provider, bare, messages, &on_event).await
        {
            let ctx = InteractionContext {
                user_prompt: fw.user_prompt,
                context_sources: fw.context_sources,
                model,
                tripwire: trip.triggered,
                source_url: fw.source_url,
            };
            firewall::process_response(&app, ctx, &full_output);
            let _ = on_event.send(AiEvent::Done);
        }
        return Ok(());
    }

    let payload = serde_json::json!({
        "model": model,
        "stream": true,
        "messages": messages
            .iter()
            .map(|m| serde_json::json!({ "role": m.role, "content": m.content }))
            .collect::<Vec<_>>(),
    });

    let url = format!("{}/api/chat", ollama_base());
    let client = reqwest::Client::new();
    let resp = match client.post(&url).json(&payload).send().await {
        Ok(r) => r,
        Err(e) => {
            let _ = on_event.send(AiEvent::Error {
                message: format!(
                    "Couldn't reach Ollama at {}. Is it running? ({e})",
                    ollama_base()
                ),
            });
            return Ok(());
        }
    };

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        let _ = on_event.send(AiEvent::Error {
            message: format!("Ollama returned {status}: {}", body.chars().take(300).collect::<String>()),
        });
        return Ok(());
    }

    // Ollama streams newline-delimited JSON objects. We stream tokens to the
    // sidebar live AND accumulate the full text so the firewall can parse tool
    // calls out of the complete response once the stream ends.
    let mut stream = resp.bytes_stream();
    let mut buf = String::new();
    let mut full_output = String::new();
    let mut finished = false;
    while let Some(chunk) = stream.next().await {
        let bytes = match chunk {
            Ok(b) => b,
            Err(e) => {
                let _ = on_event.send(AiEvent::Error { message: e.to_string() });
                return Ok(());
            }
        };
        buf.push_str(&String::from_utf8_lossy(&bytes));
        while let Some(nl) = buf.find('\n') {
            let line: String = buf.drain(..=nl).collect();
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
                if let Some(content) = v["message"]["content"].as_str() {
                    if !content.is_empty() {
                        full_output.push_str(content);
                        let _ = on_event.send(AiEvent::Token {
                            text: content.to_string(),
                        });
                    }
                }
                if v["done"].as_bool().unwrap_or(false) {
                    finished = true;
                    break;
                }
            }
        }
        if finished {
            break;
        }
    }

    // Stream is done. Hand the COMPLETE model output to the firewall (Zone 2 →
    // Zone 1): parse tool calls, write the audit record, and — for a
    // side-effectful tool — raise a Gate request. No action runs here.
    let ctx = InteractionContext {
        user_prompt: fw.user_prompt,
        context_sources: fw.context_sources,
        model,
        tripwire: trip.triggered,
        source_url: fw.source_url,
    };
    firewall::process_response(&app, ctx, &full_output);

    let _ = on_event.send(AiEvent::Done);
    Ok(())
}

/// Store a BYOK cloud API key in the OS credential store (Windows Credential
/// Manager). Chrome-only. The key is write-only from the UI's perspective — it
/// is never logged, echoed, or returned; only the Rust core reads it, when it
/// makes a request on the user's behalf. Storing the user's own key for their
/// own requests is the intended flow. An empty key clears the stored one.
#[tauri::command]
pub async fn set_api_key<R: Runtime>(
    webview: tauri::Webview<R>,
    provider: String,
    key: String,
) -> Result<(), String> {
    require_chrome(&webview)?;
    let provider = crate::cloud::Provider::from_tag(&provider).ok_or("unknown provider")?;
    crate::cloud::store_key(provider, &key)
}

/// Whether a key is present for a provider. Chrome-only. Returns a boolean
/// only — never the key material — so the badge/settings UI can show state
/// without ever handling the secret.
#[tauri::command]
pub async fn has_api_key<R: Runtime>(
    webview: tauri::Webview<R>,
    provider: String,
) -> Result<bool, String> {
    require_chrome(&webview)?;
    let provider = crate::cloud::Provider::from_tag(&provider).ok_or("unknown provider")?;
    Ok(crate::cloud::has_key(provider))
}
