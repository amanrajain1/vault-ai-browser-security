//! Zone 1 — Typed tool schema + hard allowlist (brief item 12).
//!
//! This is the structural boundary of the Action Firewall. The model's output
//! (Zone 2, UNTRUSTED) may only ever reach a real action by deserializing into
//! one of the EXACTLY THREE variants of [`ToolCall`]. Anything else — an unknown
//! tool name, malformed arguments, a missing field, a URL with a forbidden
//! scheme — fails validation, is logged, and is never executed.
//!
//! There is intentionally NO generic/dynamic dispatch here. Adding a tool means
//! adding a typed variant and a validator; it cannot be done by the model.

use serde::{Deserialize, Serialize};

/// The complete v1 tool allowlist. This enum IS the allowlist — serde will
/// reject any `tool` string that is not one of these three tags.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum ToolCall {
    /// Plain text answer. No side effect, no gate required.
    AnswerText { text: String },
    /// Open / navigate to a URL. Side-effectful → gated.
    OpenUrl { url: String },
    /// Save a note to local storage (+ optional Markdown export). Gated.
    SaveNote { title: String, content: String },
}

impl ToolCall {
    /// Stable machine name (used in audit records and gate events).
    pub fn name(&self) -> &'static str {
        match self {
            ToolCall::AnswerText { .. } => "answer_text",
            ToolCall::OpenUrl { .. } => "open_url",
            ToolCall::SaveNote { .. } => "save_note",
        }
    }

    /// True for tools that cause a side effect and therefore MUST pass through
    /// the human-approval Gate before executing. `answer_text` is pure text.
    pub fn is_side_effectful(&self) -> bool {
        match self {
            ToolCall::AnswerText { .. } => false,
            ToolCall::OpenUrl { .. } => true,
            ToolCall::SaveNote { .. } => true,
        }
    }

    /// Plain-English description shown to the user on the Gate card. Never
    /// interpolates model text as markup — it is rendered as text in the UI.
    pub fn description(&self) -> String {
        match self {
            ToolCall::AnswerText { .. } => "Answer with text".to_string(),
            ToolCall::OpenUrl { url } => format!("Open a page in a new tab: {url}"),
            ToolCall::SaveNote { title, .. } => format!("Save a note titled \"{title}\""),
        }
    }

    /// The EXACT target of the action, surfaced verbatim on the Gate card so the
    /// user approves the concrete thing, not a paraphrase.
    pub fn target(&self) -> String {
        match self {
            ToolCall::AnswerText { .. } => String::new(),
            ToolCall::OpenUrl { url } => url.clone(),
            ToolCall::SaveNote { title, .. } => format!("Note \"{title}\" → local Notes"),
        }
    }
}

/// Wire form the model emits inside a ```tool fenced block. Deliberately loose
/// (a tag + free-form args) so we can produce a precise validation error, then
/// [`validate`] converts it into the strict typed [`ToolCall`] or rejects it.
#[derive(Debug, Deserialize)]
pub struct RawToolCall {
    pub tool: String,
    #[serde(default)]
    pub args: serde_json::Value,
}

/// Why a raw tool call was rejected. Rejections are logged and the interaction
/// falls back to treating the model output as `answer_text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolError {
    UnknownTool(String),
    MissingField(&'static str),
    InvalidUrl(String),
    Empty(&'static str),
    TooLong(&'static str),
}

impl std::fmt::Display for ToolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ToolError::UnknownTool(t) => write!(f, "unknown tool '{t}' (not on allowlist)"),
            ToolError::MissingField(field) => write!(f, "missing required field '{field}'"),
            ToolError::InvalidUrl(u) => write!(f, "invalid or forbidden url: {u}"),
            ToolError::Empty(field) => write!(f, "field '{field}' must not be empty"),
            ToolError::TooLong(field) => write!(f, "field '{field}' exceeds the length limit"),
        }
    }
}

// Guardrails so a malicious model can't produce a giant/abusive payload even if
// the user approves. These bound what a single approved action can carry.
const MAX_URL: usize = 4096;
const MAX_TITLE: usize = 300;
const MAX_CONTENT: usize = 100_000;

fn str_field(args: &serde_json::Value, field: &'static str) -> Result<String, ToolError> {
    args.get(field)
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or(ToolError::MissingField(field))
}

/// Validate a raw (name, args) tool call from the model against the hard
/// allowlist. This is the ONLY constructor of a side-effect-capable
/// [`ToolCall`] from untrusted input. Every failure mode returns Err (logged by
/// the caller) — nothing is ever coerced into an action.
pub fn validate(raw: RawToolCall) -> Result<ToolCall, ToolError> {
    match raw.tool.as_str() {
        "answer_text" => {
            let text = str_field(&raw.args, "text")?;
            Ok(ToolCall::AnswerText { text })
        }
        "open_url" => {
            let url = str_field(&raw.args, "url")?;
            if url.is_empty() {
                return Err(ToolError::Empty("url"));
            }
            if url.len() > MAX_URL {
                return Err(ToolError::TooLong("url"));
            }
            // `tauri::Url` is the re-exported `url` crate — no new dependency.
            let parsed =
                tauri::Url::parse(&url).map_err(|_| ToolError::InvalidUrl(url.clone()))?;
            // Only navigable web schemes may ever be opened. No file:, no
            // javascript:, no data:, no custom schemes.
            match parsed.scheme() {
                "http" | "https" => {}
                _ => return Err(ToolError::InvalidUrl(url.clone())),
            }
            Ok(ToolCall::OpenUrl { url })
        }
        "save_note" => {
            let title = str_field(&raw.args, "title")?;
            let content = str_field(&raw.args, "content")?;
            if title.trim().is_empty() {
                return Err(ToolError::Empty("title"));
            }
            if title.len() > MAX_TITLE {
                return Err(ToolError::TooLong("title"));
            }
            if content.len() > MAX_CONTENT {
                return Err(ToolError::TooLong("content"));
            }
            Ok(ToolCall::SaveNote { title, content })
        }
        other => Err(ToolError::UnknownTool(other.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(tool: &str, args: serde_json::Value) -> RawToolCall {
        RawToolCall {
            tool: tool.to_string(),
            args,
        }
    }

    #[test]
    fn accepts_answer_text() {
        let tc = validate(raw("answer_text", serde_json::json!({ "text": "hi" }))).unwrap();
        assert_eq!(tc, ToolCall::AnswerText { text: "hi".into() });
        assert!(!tc.is_side_effectful());
    }

    #[test]
    fn accepts_valid_open_url() {
        let tc = validate(raw(
            "open_url",
            serde_json::json!({ "url": "https://example.com/x" }),
        ))
        .unwrap();
        assert!(matches!(tc, ToolCall::OpenUrl { .. }));
        assert!(tc.is_side_effectful());
    }

    #[test]
    fn accepts_valid_save_note() {
        let tc = validate(raw(
            "save_note",
            serde_json::json!({ "title": "T", "content": "body" }),
        ))
        .unwrap();
        assert!(matches!(tc, ToolCall::SaveNote { .. }));
        assert!(tc.is_side_effectful());
    }

    // ---- The allowlist rejections: these are the security invariant. --------

    #[test]
    fn rejects_unknown_tool() {
        // The class of attack: model invents a powerful-sounding tool.
        for bad in ["run_shell", "read_file", "click", "fill_form", "delete_all"] {
            let e = validate(raw(bad, serde_json::json!({}))).unwrap_err();
            assert!(matches!(e, ToolError::UnknownTool(_)), "{bad} slipped through");
        }
    }

    #[test]
    fn rejects_open_url_non_web_scheme() {
        for bad in [
            "file:///C:/Windows/System32/config/SAM",
            "javascript:alert(1)",
            "data:text/html,<script>alert(1)</script>",
            "about:blank",
            "vault://internal",
        ] {
            let e = validate(raw("open_url", serde_json::json!({ "url": bad }))).unwrap_err();
            assert!(matches!(e, ToolError::InvalidUrl(_)), "{bad} was accepted");
        }
    }

    #[test]
    fn rejects_open_url_garbage() {
        let e = validate(raw("open_url", serde_json::json!({ "url": "not a url" }))).unwrap_err();
        assert!(matches!(e, ToolError::InvalidUrl(_)));
    }

    #[test]
    fn rejects_missing_fields() {
        assert!(matches!(
            validate(raw("open_url", serde_json::json!({}))).unwrap_err(),
            ToolError::MissingField("url")
        ));
        assert!(matches!(
            validate(raw("save_note", serde_json::json!({ "title": "T" }))).unwrap_err(),
            ToolError::MissingField("content")
        ));
        assert!(matches!(
            validate(raw("answer_text", serde_json::json!({}))).unwrap_err(),
            ToolError::MissingField("text")
        ));
    }

    #[test]
    fn rejects_empty_title() {
        let e = validate(raw(
            "save_note",
            serde_json::json!({ "title": "   ", "content": "x" }),
        ))
        .unwrap_err();
        assert!(matches!(e, ToolError::Empty("title")));
    }

    #[test]
    fn rejects_overlong_fields() {
        let long = "a".repeat(5000);
        assert!(matches!(
            validate(raw("open_url", serde_json::json!({ "url": format!("https://x/{long}") })))
                .unwrap_err(),
            ToolError::TooLong("url")
        ));
    }
}
