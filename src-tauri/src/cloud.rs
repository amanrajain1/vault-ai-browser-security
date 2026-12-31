//! Zone 2 boundary, cloud arm: BYOK streaming clients for hosted LLM providers
//! (Anthropic / OpenAI / OpenRouter). Like the Ollama arm in `ai.rs`, all cloud
//! traffic goes through the trusted Rust core — never frontend `fetch` — so:
//!   - API keys live only in the OS credential store and are read HERE, never
//!     exposed to Zone-2 web content or the chrome frontend;
//!   - there is no CORS problem;
//!   - the firewall can later parse tool calls out of the stream at the same
//!     Zone-1 choke point regardless of which backend produced them.
//!
//! Keys are stored via the `keyring` crate (Windows Credential Manager on this
//! target). They are never logged, echoed, or returned to the frontend.

use futures_util::StreamExt;
use serde::Serialize;
use tauri::ipc::Channel;

use crate::ai::{AiEvent, ChatMessage};

/// The cloud providers we support. The model string sent from the frontend is
/// `"<provider>:<model-id>"` (e.g. `anthropic:claude-opus-4-8`); `local` models
/// carry no prefix and stay on the Ollama path.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Anthropic,
    OpenAi,
    OpenRouter,
}

impl Provider {
    /// Parse a provider tag ("anthropic" | "openai" | "openrouter").
    pub fn from_tag(tag: &str) -> Option<Self> {
        match tag {
            "anthropic" => Some(Provider::Anthropic),
            "openai" => Some(Provider::OpenAi),
            "openrouter" => Some(Provider::OpenRouter),
            _ => None,
        }
    }

    /// Stable identifier used as the keyring account name and settings value.
    pub fn tag(self) -> &'static str {
        match self {
            Provider::Anthropic => "anthropic",
            Provider::OpenAi => "openai",
            Provider::OpenRouter => "openrouter",
        }
    }
}

/// Split a model string into an optional cloud provider and the bare model id.
/// `"anthropic:claude-opus-4-8"` -> (Some(Anthropic), "claude-opus-4-8").
/// `"phi4-mini"` -> (None, "phi4-mini") — a local Ollama model.
pub fn route(model: &str) -> (Option<Provider>, String) {
    if let Some((tag, rest)) = model.split_once(':') {
        if let Some(p) = Provider::from_tag(tag) {
            return (Some(p), rest.to_string());
        }
    }
    (None, model.to_string())
}

const KEYRING_SERVICE: &str = "com.vyomops.vault.cloud";

/// Read a provider's API key from the OS credential store. Returns None if no
/// key was ever stored (not an error). The value never leaves the Rust core.
fn read_key(provider: Provider) -> Option<String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, provider.tag()).ok()?;
    match entry.get_password() {
        Ok(k) if !k.is_empty() => Some(k),
        _ => None,
    }
}

/// Store a provider's API key in the OS credential store (overwrites any prior
/// value). Called from the chrome-only `set_api_key` command.
pub fn store_key(provider: Provider, key: &str) -> Result<(), String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, provider.tag()).map_err(|e| e.to_string())?;
    if key.is_empty() {
        // Empty key means "clear it".
        let _ = entry.delete_credential();
        return Ok(());
    }
    entry.set_password(key).map_err(|e| e.to_string())
}

/// Whether a key is present for a provider (never returns the key itself).
pub fn has_key(provider: Provider) -> bool {
    read_key(provider).is_some()
}

/// Stream a chat completion from a cloud provider, emitting the same AiEvent
/// stream (Token / Done / Error) the Ollama path uses so the sidebar handles
/// both identically. Missing keys and HTTP errors are delivered as Error events.
/// Stream a cloud completion, returning the FULL accumulated model output on
/// success (so `ai_chat` can hand it to the firewall exactly like the local
/// path — cloud output must not bypass the gate), or `None` if an error was
/// already emitted. The `Done` event is sent by the caller AFTER the firewall
/// runs, so these streamers must NOT send it themselves.
pub async fn chat_stream(
    provider: Provider,
    model: String,
    messages: Vec<ChatMessage>,
    on_event: &Channel<AiEvent>,
) -> Option<String> {
    let Some(key) = read_key(provider) else {
        let _ = on_event.send(AiEvent::Error {
            message: format!(
                "No API key set for {}. Add one in Settings.",
                provider.tag()
            ),
        });
        return None;
    };

    match provider {
        Provider::Anthropic => stream_anthropic(&key, &model, &messages, on_event).await,
        Provider::OpenAi => {
            stream_openai_compatible(
                "https://api.openai.com/v1/chat/completions",
                &key,
                None,
                &model,
                &messages,
                on_event,
            )
            .await
        }
        Provider::OpenRouter => {
            stream_openai_compatible(
                "https://openrouter.ai/api/v1/chat/completions",
                &key,
                // OpenRouter recommends identifying the app; harmless if absent.
                Some(("HTTP-Referer", "https://vault.vyomops.com")),
                &model,
                &messages,
                on_event,
            )
            .await
        }
    }
}

/// Default max output tokens for cloud requests (Anthropic requires it; the
/// OpenAI-compatible arm passes it too). Streaming keeps this from timing out.
const MAX_TOKENS: u32 = 4096;

// ---- Anthropic (Messages API, SSE) ---------------------------------------

#[derive(Serialize)]
struct AnthropicMsg<'a> {
    role: &'a str,
    content: &'a str,
}

/// Anthropic's Messages API takes the system prompt as a top-level field and
/// only user/assistant turns in `messages`. We split our flat history into the
/// two shapes it expects. Adaptive thinking is on (recommended for Opus 4.x);
/// the raw stream is parsed for `content_block_delta` text deltas.
async fn stream_anthropic(
    key: &str,
    model: &str,
    messages: &[ChatMessage],
    on_event: &Channel<AiEvent>,
) -> Option<String> {
    // Concatenate any system turns into the top-level system field; keep the
    // rest as user/assistant turns (Anthropic rejects role:"system" in messages).
    let system: String = messages
        .iter()
        .filter(|m| m.role() == "system")
        .map(|m| m.content())
        .collect::<Vec<_>>()
        .join("\n\n");
    let turns: Vec<AnthropicMsg> = messages
        .iter()
        .filter(|m| m.role() != "system")
        .map(|m| AnthropicMsg {
            role: m.role(),
            content: m.content(),
        })
        .collect();

    let mut payload = serde_json::json!({
        "model": model,
        "max_tokens": MAX_TOKENS,
        "stream": true,
        "messages": turns,
    });
    if !system.is_empty() {
        payload["system"] = serde_json::Value::String(system);
    }

    let client = reqwest::Client::new();
    let resp = client
        .post("https://api.anthropic.com/v1/messages")
        .header("x-api-key", key)
        .header("anthropic-version", "2023-06-01")
        .header("content-type", "application/json")
        .json(&payload)
        .send()
        .await;

    let resp = match resp {
        Ok(r) => r,
        Err(e) => {
            let _ = on_event.send(AiEvent::Error {
                message: format!("Couldn't reach Anthropic: {e}"),
            });
            return None;
        }
    };
    if !resp.status().is_success() {
        emit_http_error("Anthropic", resp, on_event).await;
        return None;
    }

    // SSE: lines of `data: {json}`. We only need `content_block_delta` events
    // whose delta is a `text_delta`, plus `message_stop`.
    let mut stream = resp.bytes_stream();
    let mut buf = String::new();
    let mut full = String::new();
    while let Some(chunk) = stream.next().await {
        let bytes = match chunk {
            Ok(b) => b,
            Err(e) => {
                let _ = on_event.send(AiEvent::Error { message: e.to_string() });
                return None;
            }
        };
        buf.push_str(&String::from_utf8_lossy(&bytes));
        while let Some(nl) = buf.find('\n') {
            let line: String = buf.drain(..=nl).collect();
            let line = line.trim();
            let Some(data) = line.strip_prefix("data:") else {
                continue;
            };
            let data = data.trim();
            if data.is_empty() {
                continue;
            }
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(data) {
                match v["type"].as_str() {
                    Some("content_block_delta") => {
                        if let Some(t) = v["delta"]["text"].as_str() {
                            if !t.is_empty() {
                                full.push_str(t);
                                let _ = on_event.send(AiEvent::Token { text: t.to_string() });
                            }
                        }
                    }
                    Some("message_stop") => return Some(full),
                    Some("error") => {
                        let msg = v["error"]["message"].as_str().unwrap_or("stream error");
                        let _ = on_event.send(AiEvent::Error { message: msg.to_string() });
                        return None;
                    }
                    _ => {}
                }
            }
        }
    }
    Some(full)
}

// ---- OpenAI / OpenRouter (chat completions, SSE) -------------------------

/// Both OpenAI and OpenRouter speak the same `/chat/completions` streaming
/// shape: SSE `data:` lines carrying `choices[].delta.content`, terminated by
/// `data: [DONE]`. `extra_header` lets OpenRouter add its app-identifying header.
async fn stream_openai_compatible(
    url: &str,
    key: &str,
    extra_header: Option<(&str, &str)>,
    model: &str,
    messages: &[ChatMessage],
    on_event: &Channel<AiEvent>,
) -> Option<String> {
    let payload = serde_json::json!({
        "model": model,
        "stream": true,
        "max_tokens": MAX_TOKENS,
        "messages": messages
            .iter()
            .map(|m| serde_json::json!({ "role": m.role(), "content": m.content() }))
            .collect::<Vec<_>>(),
    });

    let client = reqwest::Client::new();
    let mut req = client
        .post(url)
        .bearer_auth(key)
        .header("content-type", "application/json");
    if let Some((name, value)) = extra_header {
        req = req.header(name, value);
    }

    let resp = match req.json(&payload).send().await {
        Ok(r) => r,
        Err(e) => {
            let _ = on_event.send(AiEvent::Error {
                message: format!("Couldn't reach the provider: {e}"),
            });
            return None;
        }
    };
    if !resp.status().is_success() {
        emit_http_error("Provider", resp, on_event).await;
        return None;
    }

    let mut stream = resp.bytes_stream();
    let mut buf = String::new();
    let mut full = String::new();
    while let Some(chunk) = stream.next().await {
        let bytes = match chunk {
            Ok(b) => b,
            Err(e) => {
                let _ = on_event.send(AiEvent::Error { message: e.to_string() });
                return None;
            }
        };
        buf.push_str(&String::from_utf8_lossy(&bytes));
        while let Some(nl) = buf.find('\n') {
            let line: String = buf.drain(..=nl).collect();
            let line = line.trim();
            let Some(data) = line.strip_prefix("data:") else {
                continue;
            };
            let data = data.trim();
            if data.is_empty() {
                continue;
            }
            if data == "[DONE]" {
                return Some(full);
            }
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(data) {
                if let Some(t) = v["choices"][0]["delta"]["content"].as_str() {
                    if !t.is_empty() {
                        full.push_str(t);
                        let _ = on_event.send(AiEvent::Token { text: t.to_string() });
                    }
                }
                if v["choices"][0]["finish_reason"].is_string() {
                    // Some servers omit [DONE]; a finish_reason is authoritative.
                    return Some(full);
                }
            }
        }
    }
    Some(full)
}

/// Render a non-2xx response into an Error event, capping the body so a large
/// error page can't flood the sidebar. Never includes request headers (no key).
async fn emit_http_error(who: &str, resp: reqwest::Response, on_event: &Channel<AiEvent>) {
    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    let snippet: String = body.chars().take(300).collect();
    let _ = on_event.send(AiEvent::Error {
        message: format!("{who} returned {status}: {snippet}"),
    });
}
