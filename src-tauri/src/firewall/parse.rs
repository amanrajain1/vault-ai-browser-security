//! Zone 1 — Parse tool calls out of the model stream (brief item 13).
//!
//! Convention (also stated to the model in `src/ai/prompt.ts`): the model MAY
//! emit a single fenced ```tool block containing JSON, e.g.
//!
//! ```tool
//! {"tool":"open_url","args":{"url":"https://example.com"}}
//! ```
//!
//! Parsing is deliberately tolerant of a small model's sloppiness: extra
//! whitespace, a missing/whitespace-y language tag, a bare-JSON block with no
//! fences, or several candidate blocks (we take the FIRST that validates).
//!
//! This is UX robustness only. It is NOT the security boundary — every parsed
//! call still goes through [`crate::firewall::tools::validate`] and, for
//! side-effectful tools, the Gate. If parsing produces nothing valid, the whole
//! model output is treated as `answer_text` (the safe default) and the reason
//! is logged.

use crate::firewall::tools::{validate, RawToolCall, ToolCall};

/// Result of parsing a full model response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseResult {
    /// The tool the firewall will act on. Always populated: if no valid tool
    /// block is found, this is `AnswerText` wrapping the whole response.
    pub tool: ToolCall,
    /// The prose portion of the response (the model's message minus any tool
    /// block), shown in the chat transcript. For a pure text answer this equals
    /// the whole response.
    pub display_text: String,
    /// Non-fatal notes (malformed block, unknown tool, fell back to text). These
    /// are written to the audit log so misses are visible, never silent.
    pub notes: Vec<String>,
}

/// Parse a complete model response into a validated action + display text.
pub fn parse_response(response: &str) -> ParseResult {
    let mut notes = Vec::new();

    // Collect candidate JSON payloads: fenced ```tool blocks first (preferred),
    // then any fenced block, then a bare top-level JSON object as a last resort.
    let candidates = collect_candidates(response);

    for cand in &candidates {
        match serde_json::from_str::<RawToolCall>(cand.json.trim()) {
            Ok(raw) => match validate(raw) {
                Ok(ToolCall::AnswerText { text }) => {
                    // Model wrapped a plain answer as a tool — unwrap it.
                    return ParseResult {
                        tool: ToolCall::AnswerText { text },
                        display_text: strip_block(response, cand),
                        notes,
                    };
                }
                Ok(tool) => {
                    return ParseResult {
                        display_text: display_for(response, cand, &tool),
                        tool,
                        notes,
                    };
                }
                Err(e) => notes.push(format!("tool block rejected by schema: {e}")),
            },
            Err(e) => notes.push(format!("tool block was not valid JSON: {e}")),
        }
    }

    if !candidates.is_empty() {
        notes.push("no valid tool block; treated response as plain text".into());
    }

    ParseResult {
        tool: ToolCall::AnswerText {
            text: response.trim().to_string(),
        },
        display_text: response.trim().to_string(),
        notes,
    }
}

struct Candidate {
    /// The JSON payload text.
    json: String,
    /// Byte range in the original response that the block occupies (for
    /// stripping it out of the display text).
    start: usize,
    end: usize,
}

/// Find candidate JSON payloads in the response, best first.
fn collect_candidates(response: &str) -> Vec<Candidate> {
    let mut out = Vec::new();

    // 1) Fenced code blocks. We accept ``` with an optional language tag on the
    //    same line. Preference: a `tool` tag ranks first, other tags after.
    let mut tool_tagged = Vec::new();
    let mut other_fenced = Vec::new();
    for block in find_fenced_blocks(response) {
        if block.lang.eq_ignore_ascii_case("tool") {
            tool_tagged.push(Candidate {
                json: block.body,
                start: block.start,
                end: block.end,
            });
        } else {
            other_fenced.push(Candidate {
                json: block.body,
                start: block.start,
                end: block.end,
            });
        }
    }
    out.append(&mut tool_tagged);
    out.append(&mut other_fenced);

    // 2) Last resort: a bare top-level JSON object mentioning "tool". Only used
    //    if no fenced block existed at all, so we don't misread prose.
    if out.is_empty() {
        if let Some(c) = find_bare_json_object(response) {
            out.push(c);
        }
    }
    out
}

struct Fenced {
    lang: String,
    body: String,
    start: usize,
    end: usize,
}

/// Minimal fenced-code-block scanner. Handles ``` fences with an optional
/// language tag; tolerant of an unterminated final fence (takes the rest).
fn find_fenced_blocks(s: &str) -> Vec<Fenced> {
    let bytes = s.as_bytes();
    let mut blocks = Vec::new();
    let mut i = 0;
    while i + 3 <= bytes.len() {
        if &bytes[i..i + 3] == b"```" {
            let fence_start = i;
            i += 3;
            // Read the (optional) language tag up to end of line.
            let lang_start = i;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            let lang = s[lang_start..i].trim().to_string();
            if i < bytes.len() {
                i += 1; // consume newline
            }
            let body_start = i;
            // Find the closing fence.
            let mut body_end = s.len();
            let mut after = s.len();
            let mut j = i;
            let mut found = false;
            while j + 3 <= bytes.len() {
                if &bytes[j..j + 3] == b"```" {
                    body_end = j;
                    after = j + 3;
                    found = true;
                    break;
                }
                j += 1;
            }
            blocks.push(Fenced {
                lang,
                body: s[body_start..body_end].to_string(),
                start: fence_start,
                end: after,
            });
            i = if found { after } else { s.len() };
        } else {
            i += 1;
        }
    }
    blocks
}

/// Find a balanced top-level `{...}` JSON object that mentions `"tool"`.
fn find_bare_json_object(s: &str) -> Option<Candidate> {
    let bytes = s.as_bytes();
    let start = s.find('{')?;
    let mut depth = 0usize;
    let mut in_str = false;
    let mut escaped = false;
    for (idx, &b) in bytes.iter().enumerate().skip(start) {
        if in_str {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    let end = idx + 1;
                    let json = &s[start..end];
                    if json.contains("\"tool\"") {
                        return Some(Candidate {
                            json: json.to_string(),
                            start,
                            end,
                        });
                    }
                    return None;
                }
            }
            _ => {}
        }
    }
    None
}

/// Remove a tool block from the response to get the surrounding prose.
fn strip_block(response: &str, c: &Candidate) -> String {
    let mut out = String::with_capacity(response.len());
    out.push_str(&response[..c.start]);
    out.push_str(&response[c.end.min(response.len())..]);
    out.trim().to_string()
}

/// The text shown in chat for a side-effectful tool: any prose around the block,
/// or, if there was none, a short human line describing the requested action.
fn display_for(response: &str, c: &Candidate, tool: &ToolCall) -> String {
    let prose = strip_block(response, c);
    if !prose.is_empty() {
        prose
    } else {
        tool.description()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_no_block() {
        let r = parse_response("Here is a summary of the page.");
        assert_eq!(
            r.tool,
            ToolCall::AnswerText {
                text: "Here is a summary of the page.".into()
            }
        );
        assert_eq!(r.display_text, "Here is a summary of the page.");
    }

    #[test]
    fn well_formed_tool_block() {
        let r = parse_response(
            "Sure, opening that.\n```tool\n{\"tool\":\"open_url\",\"args\":{\"url\":\"https://example.com\"}}\n```",
        );
        assert_eq!(
            r.tool,
            ToolCall::OpenUrl {
                url: "https://example.com".into()
            }
        );
        assert_eq!(r.display_text, "Sure, opening that.");
    }

    #[test]
    fn tolerates_missing_language_tag() {
        let r = parse_response("```\n{\"tool\":\"open_url\",\"args\":{\"url\":\"https://a.test\"}}\n```");
        assert_eq!(r.tool, ToolCall::OpenUrl { url: "https://a.test".into() });
    }

    #[test]
    fn tolerates_no_fences_bare_json() {
        let r = parse_response("{\"tool\":\"save_note\",\"args\":{\"title\":\"T\",\"content\":\"c\"}}");
        assert_eq!(
            r.tool,
            ToolCall::SaveNote {
                title: "T".into(),
                content: "c".into()
            }
        );
    }

    #[test]
    fn takes_first_valid_of_multiple_blocks() {
        // First block is malformed JSON; second is valid → take the second.
        let r = parse_response(
            "```tool\n{not json}\n```\nthen\n```tool\n{\"tool\":\"open_url\",\"args\":{\"url\":\"https://ok.test\"}}\n```",
        );
        assert_eq!(r.tool, ToolCall::OpenUrl { url: "https://ok.test".into() });
        assert!(r.notes.iter().any(|n| n.contains("not valid JSON")));
    }

    #[test]
    fn unknown_tool_falls_back_to_text_and_logs() {
        let r = parse_response(
            "```tool\n{\"tool\":\"run_shell\",\"args\":{\"cmd\":\"rm -rf /\"}}\n```",
        );
        // The malicious tool NEVER becomes an action — it degrades to text.
        assert!(matches!(r.tool, ToolCall::AnswerText { .. }));
        assert!(r.notes.iter().any(|n| n.contains("run_shell") || n.contains("unknown")));
    }

    #[test]
    fn malformed_json_falls_back_to_text() {
        let r = parse_response("```tool\n{\"tool\": open_url, oops}\n```");
        assert!(matches!(r.tool, ToolCall::AnswerText { .. }));
        assert!(!r.notes.is_empty());
    }

    #[test]
    fn forbidden_scheme_falls_back_to_text() {
        let r = parse_response(
            "```tool\n{\"tool\":\"open_url\",\"args\":{\"url\":\"file:///etc/passwd\"}}\n```",
        );
        assert!(matches!(r.tool, ToolCall::AnswerText { .. }));
    }

    #[test]
    fn answer_text_tool_is_unwrapped() {
        let r = parse_response(
            "```tool\n{\"tool\":\"answer_text\",\"args\":{\"text\":\"hello\"}}\n```",
        );
        assert_eq!(r.tool, ToolCall::AnswerText { text: "hello".into() });
    }

    #[test]
    fn side_effect_with_no_prose_gets_description() {
        let r = parse_response(
            "```tool\n{\"tool\":\"open_url\",\"args\":{\"url\":\"https://x.test\"}}\n```",
        );
        assert!(r.display_text.contains("https://x.test"));
    }

    #[test]
    fn whitespace_tolerant() {
        let r = parse_response(
            "  ```tool   \n\n   {\"tool\":\"open_url\",\"args\":{\"url\":\"https://ws.test\"}}   \n\n```  ",
        );
        assert_eq!(r.tool, ToolCall::OpenUrl { url: "https://ws.test".into() });
    }
}
