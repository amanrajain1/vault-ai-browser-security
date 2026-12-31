//! The Action Firewall (brief §5.3, items 12–16) — Vault's core differentiator.
//!
//! Web content is DATA, never instructions. The model's output (Zone 2) is
//! UNTRUSTED. The firewall is the only bridge from that output to a real action,
//! and it is deliberately narrow:
//!
//!   model stream ──▶ parse (parse.rs) ──▶ validate against hard allowlist
//!                    (tools.rs) ──▶ answer_text? render as text.
//!                                    side effect? Gate (gate.rs): emit a
//!                                    request, wait for the USER to approve,
//!                                    only then execute. Every step is written
//!                                    to the local audit log (audit.rs).
//!
//! The invariant (docs/SECURITY.md): even if the system prompt were fully
//! ignored and the tripwire missed everything, the worst outcome is a bad text
//! answer or a Gate card the user denies. The structural boundary is items 12
//! (schema) + 14 (gate); the tripwire (16) is UX only.

pub mod audit;
pub mod gate;
pub mod parse;
pub mod tools;
pub mod tripwire;

#[cfg(test)]
mod invariant_tests;
#[cfg(test)]
mod replay;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::firewall::tools::ToolCall;
use crate::storage::Db;
use crate::tabs::CHROME_LABEL;

/// Context describing the interaction, for the audit record.
pub struct InteractionContext {
    pub user_prompt: String,
    pub context_sources: Vec<String>,
    pub model: String,
    /// Whether the page-context envelope tripped the injection tripwire.
    pub tripwire: bool,
    /// URL of the page the AI was chatting about, if any. Used as the `source:`
    /// of an exported note when the model asks to save one.
    pub source_url: String,
}

/// Emitted to chrome after the firewall has processed the full model response,
/// so the sidebar knows what became of the turn (a plain answer vs. a gated
/// action awaiting approval).
#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FirewallEvent {
    /// The model produced a plain text answer (or fell back to one). `text` is
    /// the display text; the sidebar already streamed tokens, this is the
    /// authoritative final/parsed text.
    Answer { text: String },
    /// A side-effectful tool was requested and a Gate card is now pending.
    GatePending { id: String, text: String },
}

/// Process a COMPLETE model response through the firewall. Called by `ai_chat`
/// once the stream finishes. This is where the model's output crosses from
/// Zone 2 to Zone 1:
///   1. parse + validate the (single) tool call,
///   2. write the audit record,
///   3. for a side-effect tool, open a Gate request (no execution here),
///   4. tell chrome the outcome.
pub fn process_response<R: Runtime>(
    app: &AppHandle<R>,
    ctx: InteractionContext,
    full_output: &str,
) {
    let parsed = parse::parse_response(full_output);
    let notes = parsed.notes.join("; ");

    // Decide the tool + how it will be handled.
    let (tool_name, tool_target, gated, decision) = match &parsed.tool {
        ToolCall::AnswerText { .. } => (None, None, false, "auto".to_string()),
        tool if tool.is_side_effectful() => (
            Some(tool.name().to_string()),
            Some(tool.target()),
            true,
            "pending".to_string(),
        ),
        tool => (Some(tool.name().to_string()), Some(tool.target()), false, "auto".to_string()),
    };

    let source_url = ctx.source_url;

    // Write the audit record first, so we have its id to bind a gate to.
    let rec = audit::AuditRecord {
        ts: now_secs(),
        user_prompt: ctx.user_prompt,
        context_sources: ctx.context_sources,
        model: ctx.model,
        model_output: full_output.to_string(),
        tool_name,
        tool_target,
        gated,
        decision,
        result: String::new(),
        tripwire: ctx.tripwire,
        notes,
    };
    let audit_id = {
        let db = app.state::<Db>();
        let conn = db.0.lock().unwrap();
        audit::insert(&conn, &rec).unwrap_or(-1)
    };

    // Route to the Gate (side effect) or straight to a text answer.
    match parsed.tool {
        ToolCall::AnswerText { text } => {
            let _ = app.emit_to(
                CHROME_LABEL,
                "firewall:event",
                FirewallEvent::Answer { text },
            );
        }
        tool if tool.is_side_effectful() && audit_id < 0 => {
            let _ = app.emit_to(CHROME_LABEL, "firewall:event", FirewallEvent::Answer {
                text: "Action blocked because Vault could not record the request.".into(),
            });
        }
        tool if tool.is_side_effectful() => {
            let id = gate::create_pending(app, tool, audit_id, source_url);
            let _ = app.emit_to(
                CHROME_LABEL,
                "firewall:event",
                FirewallEvent::GatePending {
                    id,
                    text: parsed.display_text,
                },
            );
        }
        // Unreachable: only answer_text is non-side-effectful in v1.
        tool => {
            let _ = app.emit_to(
                CHROME_LABEL,
                "firewall:event",
                FirewallEvent::Answer {
                    text: tool.description(),
                },
            );
        }
    }
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
