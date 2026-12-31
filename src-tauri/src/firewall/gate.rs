//! Zone 1 — The Gate (brief item 14). The human-approval boundary.
//!
//! Side-effectful tools (`open_url`, `save_note`) NEVER execute on the model's
//! say-so. When the firewall parses such a tool out of the model stream it
//! creates a PENDING gate request and emits `gate:request` to the chrome UI. The
//! action runs only when the user calls `gate_approve(id)`. `gate_deny(id)`
//! discards it. Both outcomes are recorded in the audit log. There is NO
//! "always allow" in v1 — every side effect is confirmed every time.
//!
//! `answer_text` is pure text and never reaches the Gate.
//!
//! This module owns the ONLY code paths from an approved tool call to a real
//! effect: `open_url` → `tabs::open_tab_internal`; `save_note` →
//! `storage::insert_note` (+ optional Obsidian-compatible Markdown export).

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::firewall::audit;
use crate::firewall::tools::ToolCall;
use crate::storage::Db;
use crate::tabs::{require_chrome, CHROME_LABEL};

/// A gate request awaiting the user's decision.
pub struct Pending {
    deadline: std::time::Instant,
    pub tool: ToolCall,
    /// The audit row this request corresponds to; finalized on decision.
    pub audit_id: i64,
    /// Source URL for a note (best-effort provenance for the export header).
    pub source_url: String,
}

#[derive(Default)]
pub struct GateManager(pub Mutex<HashMap<String, Pending>>);

/// The payload chrome receives on `gate:request`. Contains everything the Gate
/// card needs to show the user the EXACT action being requested.
#[derive(Clone, Serialize)]
pub struct GateRequestEvent {
    pub id: String,
    pub tool: String,
    /// Plain-English description ("Open a page in a new tab: https://…").
    pub description: String,
    /// The exact target (full URL, or note title + destination).
    pub target: String,
    pub note_content: Option<String>,
    pub note_source: Option<String>,
    /// For open_url: the real host, so the user judges *where* they're going,
    /// not a long paraphrased URL. None for non-URL tools.
    pub host: Option<String>,
    /// True when the target looks deceptive (punycode / non-ASCII lookalike /
    /// embedded credentials). The Gate card shows a prominent warning.
    pub suspicious: bool,
    /// Human-readable reason the target was flagged, if any.
    pub warning: Option<String>,
}

/// Homograph / deceptive-URL analysis of an `open_url` target. Attackers use
/// internationalized-domain lookalikes (`evіl.com` with a Cyrillic і, encoded as
/// `xn--…`) or embedded credentials (`https://google.com@evil.com`) to make a
/// malicious destination read as a trusted one. The Gate surfaces the REAL host
/// and flags these so a glance-and-approve can't be fooled.
pub struct UrlAnalysis {
    pub host: Option<String>,
    pub suspicious: bool,
    pub warning: Option<String>,
}

pub fn analyze_url(url: &str) -> UrlAnalysis {
    let Ok(parsed) = tauri::Url::parse(url) else {
        return UrlAnalysis {
            host: None,
            suspicious: true,
            warning: Some("This address could not be parsed.".into()),
        };
    };
    let host = parsed.host_str().map(|h| h.to_string());
    let mut reasons: Vec<&str> = Vec::new();

    // Credentials embedded in the authority (https://trusted.com@evil.com).
    if !parsed.username().is_empty() || parsed.password().is_some() {
        reasons.push("embeds login credentials in the address (a common phishing trick)");
    }
    if let Some(h) = &host {
        // The URL crate IDNA-encodes non-ASCII hosts to punycode ("xn--"), so a
        // Cyrillic/Greek lookalike shows up here as an xn-- label.
        if h.contains("xn--") {
            reasons.push("uses punycode — an internationalized domain that can imitate a real site");
        } else if !h.is_ascii() {
            reasons.push("contains non-ASCII characters that can imitate a real site");
        }
    }

    let suspicious = !reasons.is_empty();
    let warning = suspicious.then(|| format!("This address {}.", reasons.join("; and it ")));
    UrlAnalysis {
        host,
        suspicious,
        warning,
    }
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// Generate a stable, unique gate id. Not security-sensitive (approval is
/// authorized by being the chrome webview, not by guessing the id) but unique so
/// concurrent requests don't collide.
fn new_id() -> String {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("gate-{}-{}", now_millis(), n)
}

/// Register a pending side-effectful tool call and emit `gate:request` to
/// chrome. The `audit_id` links this decision back to the interaction record.
/// Returns the gate id. Caller MUST have verified `tool.is_side_effectful()`.
pub fn create_pending<R: Runtime>(
    app: &AppHandle<R>,
    tool: ToolCall,
    audit_id: i64,
    source_url: String,
) -> String {
    let id = new_id();
    let (host, suspicious, warning) = match &tool {
        ToolCall::OpenUrl { url } => {
            let a = analyze_url(url);
            (a.host, a.suspicious, a.warning)
        }
        _ => (None, false, None),
    };
    let event = GateRequestEvent {
        id: id.clone(),
        tool: tool.name().to_string(),
        description: tool.description(),
        target: tool.target(),
        note_content: match &tool {
            ToolCall::SaveNote { content, .. } => Some(content.clone()),
            _ => None,
        },
        note_source: matches!(&tool, ToolCall::SaveNote { .. }).then(|| source_url.clone()),
        host,
        suspicious,
        warning,
    };
    {
        let manager = app.state::<GateManager>();
        let mut map = manager.0.lock().unwrap();
        map.insert(
            id.clone(),
            Pending {
                deadline: std::time::Instant::now() + TTL,
                tool,
                audit_id,
                source_url,
            },
        );
    }
    let _ = app.emit_to(CHROME_LABEL, "gate:request", event);
    let handle = app.clone();
    let key = id.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(TTL).await;
        let pending = handle.state::<GateManager>().0.lock().unwrap().remove(&key);
        if let Some(request) = pending {
            let _ = expire(&handle, &key, &request);
        }
    });
    id
}

/// Execute an APPROVED tool. Returns a human-readable result string for the
/// audit log. This is the single execution site — reached only after
/// `gate_approve` pulls a pending entry the user confirmed.
fn execute<R: Runtime>(app: &AppHandle<R>, pending: &Pending) -> Result<String, String> {
    match &pending.tool {
        ToolCall::AnswerText { .. } => {
            // Should never be gated; defensive.
            Ok("no-op (text)".into())
        }
        ToolCall::OpenUrl { url } => {
            let label = crate::tabs::open_tab_internal(app, Some(url))?;
            Ok(format!("opened {url} in {label}"))
        }
        ToolCall::SaveNote { title, content } => {
            let db = app.state::<Db>();
            let id = {
                let conn = db.0.lock().unwrap();
                crate::storage::insert_note(&conn, title, content, &pending.source_url)?
            };
            let export = export_markdown(app, title, content, &pending.source_url);
            match export {
                Ok(Some(path)) => Ok(format!("saved note #{id}; exported to {path}")),
                Ok(None) => Ok(format!("saved note #{id}")),
                Err(e) => Ok(format!("saved note #{id}; markdown export skipped ({e})")),
            }
        }
    }
}

/// Write an Obsidian-compatible `<title>.md` into the app-data `notes/` folder
/// (brief §5.4 item 18). Simple by design: front-matter-ish header with the
/// source URL + timestamp, then the content. Returns the path written.
fn export_markdown<R: Runtime>(
    app: &AppHandle<R>,
    title: &str,
    content: &str,
    source_url: &str,
) -> Result<Option<String>, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("notes");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stem = sanitize_filename(title);
    let ts = now_millis() / 1000;
    let body = format!(
        "---\ntitle: {title}\nsource: {source}\nsaved_by: Vault\ncreated: {ts}\n---\n\n# {title}\n\n{content}\n",
        title = title,
        source = if source_url.is_empty() { "(none)" } else { source_url },
        ts = ts,
        content = content,
    );
    let file = write_new_note(&dir, &stem, body.as_bytes()).map_err(|e| e.to_string())?;
    Ok(Some(file.to_string_lossy().to_string()))
}

// Reserve a new filename atomically, including for concurrent approvals.
fn write_new_note(dir: &std::path::Path, stem: &str, data: &[u8]) -> std::io::Result<std::path::PathBuf> {
    use std::io::{ErrorKind, Write};
    for n in 1..=1000 {
        let name = if n == 1 { format!("{stem}.md") } else { format!("{stem} ({n}).md") };
        let path = dir.join(name);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                file.write_all(data)?;
                return Ok(path);
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(ErrorKind::AlreadyExists, "Too many notes with this title"))
}

#[test]
fn duplicate_note_exports_preserve_previous_content() {
    let dir = std::env::temp_dir().join(format!("vault-note-{}-{}", std::process::id(), now_millis()));
    std::fs::create_dir(&dir).unwrap();
    let first = write_new_note(&dir, &sanitize_filename("a/b"), b"first").unwrap();
    let second = write_new_note(&dir, &sanitize_filename("a:b"), b"second").unwrap();
    assert_eq!(std::fs::read(&first).unwrap(), b"first");
    assert_eq!(std::fs::read(&second).unwrap(), b"second");
    std::fs::remove_file(first).unwrap();
    std::fs::remove_file(second).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

/// Make a note title safe as a filename (Windows-hostile chars → '-').
pub fn sanitize_filename(title: &str) -> String {
    let mut out: String = title
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '-',
            c if (c as u32) < 0x20 => '-',
            c => c,
        })
        .collect();
    out = out.trim().trim_matches('.').to_string();
    if out.is_empty() {
        out = "note".to_string();
    }
    out.chars().take(120).collect()
}

// ---- Tauri commands (chrome-only) ----------------------------------------

const TTL: std::time::Duration = std::time::Duration::from_secs(300);

fn expired(deadline: std::time::Instant, now: std::time::Instant) -> bool {
    now >= deadline
}

#[test]
fn deadline_is_exclusive() {
    let start = std::time::Instant::now();
    assert!(!expired(start + TTL, start));
    assert!(expired(start + TTL, start + TTL));
    assert!(expired(start + TTL, start + TTL + TTL));
}

fn record<R: Runtime>(app: &AppHandle<R>, p: &Pending, decision: &str, result: &str) -> Result<(), String> {
    let db = app.state::<Db>();
    let conn = db.0.lock().map_err(|_| "Audit unavailable".to_string())?;
    audit::update_decision(&conn, p.audit_id, decision, result)
}

fn resolve<R: Runtime>(app: &AppHandle<R>, id: &str, status: &str) {
    let _ = app.emit_to(CHROME_LABEL, "gate:resolved", serde_json::json!({ "id": id, "status": status }));
}

fn expire<R: Runtime>(app: &AppHandle<R>, id: &str, p: &Pending) -> Result<(), String> {
    let result = record(app, p, "expired", "Approval window closed");
    resolve(app, id, if result.is_ok() { "expired" } else { "audit_error" });
    result
}

/// Approve a pending gate request: execute the tool and record the result.
#[tauri::command]
pub async fn gate_approve<R: Runtime>(
    app: AppHandle<R>,
    webview: tauri::Webview<R>,
    id: String,
) -> Result<String, String> {
    require_chrome(&webview)?;
    let pending = {
        let manager = app.state::<GateManager>();
        let mut map = manager.0.lock().unwrap();
        map.remove(&id).ok_or("no such pending gate request")?
    };
    if expired(pending.deadline, std::time::Instant::now()) {
        expire(&app, &id, &pending)?;
        return Err("Request expired".into());
    }
    if let Err(err) = record(&app, &pending, "authorized", "User approved, outcome pending") {
        resolve(&app, &id, "audit_error");
        return Err(err);
    }
    let result = execute(&app, &pending);
    let (decision, detail) = match &result {
        Ok(msg) => ("approved", msg.as_str()),
        Err(err) => ("failed", err.as_str()),
    };
    let logged = record(&app, &pending, decision, detail);
    resolve(&app, &id, if logged.is_ok() { decision } else { "audit_error" });
    logged.map_err(|_| "Outcome unrecorded".to_string())?;
    result
}

/// Deny a pending gate request: discard it, record the denial. Nothing runs.
#[tauri::command]
pub async fn gate_deny<R: Runtime>(
    app: AppHandle<R>,
    webview: tauri::Webview<R>,
    id: String,
) -> Result<(), String> {
    require_chrome(&webview)?;
    let pending = {
        let manager = app.state::<GateManager>();
        let mut map = manager.0.lock().unwrap();
        map.remove(&id).ok_or("no such pending gate request")?
    };
    if expired(pending.deadline, std::time::Instant::now()) {
        expire(&app, &id, &pending)?;
        return Err("Request expired".into());
    }
    let result = record(&app, &pending, "denied", "User denied the action");
    resolve(&app, &id, if result.is_ok() { "denied" } else { "audit_error" });
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_strips_windows_hostile_chars() {
        assert_eq!(sanitize_filename("a/b:c*d?"), "a-b-c-d-");
        assert_eq!(sanitize_filename("  ..evil.."), "evil");
        assert_eq!(sanitize_filename(""), "note");
        assert_eq!(sanitize_filename("   "), "note");
    }

    #[test]
    fn sanitize_keeps_normal_titles() {
        assert_eq!(sanitize_filename("My Research Notes"), "My Research Notes");
    }

    // ---- Homograph / deceptive-URL detection (task 11) ----------------------

    #[test]
    fn plain_url_is_not_suspicious() {
        let a = analyze_url("https://example.com/path?q=1");
        assert_eq!(a.host.as_deref(), Some("example.com"));
        assert!(!a.suspicious);
        assert!(a.warning.is_none());
    }

    #[test]
    fn punycode_lookalike_is_flagged() {
        // "аpple.com" with a Cyrillic а → the URL crate encodes it to xn--.
        let a = analyze_url("https://xn--pple-43d.com/login");
        assert!(a.suspicious, "punycode host must be flagged");
        assert!(a.warning.unwrap().contains("punycode"));
    }

    #[test]
    fn non_ascii_host_is_flagged() {
        // A raw Cyrillic domain; url normalizes to punycode, so it's still caught.
        let a = analyze_url("https://exа mple.com".replace(' ', "").as_str());
        assert!(a.suspicious);
    }

    #[test]
    fn embedded_credentials_are_flagged() {
        // The classic https://trusted.com@evil.com trick — real host is evil.com.
        let a = analyze_url("https://google.com@evil.example/steal");
        assert_eq!(a.host.as_deref(), Some("evil.example"));
        assert!(a.suspicious);
        assert!(a.warning.unwrap().contains("credentials"));
    }

    // ---- The exact-URL invariant (task 13) ----------------------------------

    #[test]
    fn gate_event_target_equals_the_url_that_would_execute() {
        // What the user sees on the card (`target`) must be byte-identical to the
        // url stored in the pending tool that `execute` would open. This binds
        // "what was shown" to "what will run" — no substitution between them.
        let url = "https://example.com/exact/path?x=1#frag";
        let tool = ToolCall::OpenUrl { url: url.into() };
        assert_eq!(tool.target(), url);
        // The pending stores this very ToolCall; execute() opens `pending.tool`'s
        // url, i.e. the same string. (execute itself needs a live app; the
        // binding it relies on is asserted here.)
        let pending = Pending {
            deadline: std::time::Instant::now() + TTL,
            tool: tool.clone(),
            audit_id: 1,
            source_url: String::new(),
        };
        match &pending.tool {
            ToolCall::OpenUrl { url: stored } => assert_eq!(stored, url),
            _ => panic!("stored tool changed identity"),
        }
    }
}
