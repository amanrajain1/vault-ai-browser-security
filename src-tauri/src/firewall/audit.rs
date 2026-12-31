//! Zone 1 — Local audit log (brief item 15).
//!
//! Every AI interaction is recorded, whether or not it requested an action:
//! the user prompt, which pages/tabs fed the context envelope, the model used,
//! the FULL model output, any tool call requested, the user's approve/deny
//! decision, and the final action result. This is a first-class feature — the
//! audit viewer (Ctrl+Shift+A) surfaces it, and `audit_export_json` dumps it.
//!
//! The API restricts edits: the only write path is [`insert`] /
//! [`update_decision`] on a row this process created. There is no delete
//! command and no command that lets any webview mutate arbitrary rows.

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::Runtime;

use crate::storage::Db;
use crate::tabs::require_chrome;

/// Create the audit table (called from storage::open).
pub fn init(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS audit (
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           ts INTEGER NOT NULL,
           user_prompt TEXT NOT NULL DEFAULT '',
           context_sources TEXT NOT NULL DEFAULT '[]',
           model TEXT NOT NULL DEFAULT '',
           model_output TEXT NOT NULL DEFAULT '',
           tool_name TEXT,
           tool_target TEXT,
           gated INTEGER NOT NULL DEFAULT 0,
           decision TEXT NOT NULL DEFAULT 'none',
           result TEXT NOT NULL DEFAULT '',
           tripwire INTEGER NOT NULL DEFAULT 0,
           notes TEXT NOT NULL DEFAULT '',
           prev_hash TEXT NOT NULL DEFAULT '',
           row_hash TEXT NOT NULL DEFAULT ''
         );
         CREATE INDEX IF NOT EXISTS idx_audit_ts ON audit(ts DESC);",
    )
    .map_err(|e| e.to_string())?;
    // Migrate DBs created before the hash chain existed (ignore "duplicate
    // column" on already-migrated DBs).
    for col in ["prev_hash", "row_hash"] {
        let _ = conn.execute(
            &format!("ALTER TABLE audit ADD COLUMN {col} TEXT NOT NULL DEFAULT ''"),
            [],
        );
    }
    Ok(())
}

/// SHA-256 (hex) of the previous row's hash chained with this row's content.
/// Every field is length-prefixed so no field-boundary ambiguity lets two
/// different rows collide. Editing a covered field in a surviving row
/// changes this row's hash and every hash after it, which `verify` detects.
#[allow(clippy::too_many_arguments)]
fn row_digest(
    prev_hash: &str,
    ts: i64,
    user_prompt: &str,
    sources_json: &str,
    model: &str,
    model_output: &str,
    tool_name: Option<&str>,
    tool_target: Option<&str>,
    gated: bool,
    decision: &str,
    result: &str,
    tripwire: bool,
    notes: &str,
) -> String {
    let ts_s = ts.to_string();
    let gated_s = (gated as u8).to_string();
    let trip_s = (tripwire as u8).to_string();
    let parts: [&str; 13] = [
        prev_hash,
        &ts_s,
        user_prompt,
        sources_json,
        model,
        model_output,
        tool_name.unwrap_or(""),
        tool_target.unwrap_or(""),
        &gated_s,
        decision,
        result,
        &trip_s,
        notes,
    ];
    let mut h = Sha256::new();
    for p in parts {
        h.update((p.len() as u64).to_le_bytes());
        h.update(p.as_bytes());
    }
    let out = h.finalize();
    let mut s = String::with_capacity(64);
    for b in out {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// The hash of the most recent row (chain head), or "" if the log is empty.
fn head_hash(conn: &Connection) -> Result<String, String> {
    conn.query_row(
        "SELECT row_hash FROM audit ORDER BY id DESC LIMIT 1",
        [],
        |r| r.get::<_, String>(0),
    )
    .optional().map(|v| v.unwrap_or_default()).map_err(|e| e.to_string())
}

/// A new audit record, written as soon as the model finishes responding (before
/// any Gate decision). `decision` starts as "none"/"pending" and is finalized by
/// [`update_decision`] once the user approves/denies or the action runs.
#[derive(Debug, Clone)]
pub struct AuditRecord {
    pub ts: i64,
    pub user_prompt: String,
    /// URLs/titles of the pages that fed the context envelope, as JSON array.
    pub context_sources: Vec<String>,
    pub model: String,
    pub model_output: String,
    pub tool_name: Option<String>,
    pub tool_target: Option<String>,
    pub gated: bool,
    /// "none" | "pending" | "approved" | "denied" | "auto" (answer_text).
    pub decision: String,
    pub result: String,
    pub tripwire: bool,
    pub notes: String,
}

/// A row as returned to the audit viewer.
#[derive(Debug, Clone, Serialize)]
pub struct AuditRow {
    pub id: i64,
    pub ts: i64,
    pub user_prompt: String,
    pub context_sources: Vec<String>,
    pub model: String,
    pub model_output: String,
    pub tool_name: Option<String>,
    pub tool_target: Option<String>,
    pub gated: bool,
    pub decision: String,
    pub result: String,
    pub tripwire: bool,
    pub notes: String,
}

/// Insert a new audit record, returning its row id (used to finalize the
/// decision/result later).
pub fn insert(conn: &Connection, rec: &AuditRecord) -> Result<i64, String> {
    let sources = serde_json::to_string(&rec.context_sources).unwrap_or_else(|_| "[]".into());
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let prev_hash = head_hash(&tx)?;
    let row_hash = row_digest(
        &prev_hash,
        rec.ts,
        &rec.user_prompt,
        &sources,
        &rec.model,
        &rec.model_output,
        rec.tool_name.as_deref(),
        rec.tool_target.as_deref(),
        rec.gated,
        &rec.decision,
        &rec.result,
        rec.tripwire,
        &rec.notes,
    );
    conn.execute(
        "INSERT INTO audit
           (ts, user_prompt, context_sources, model, model_output,
            tool_name, tool_target, gated, decision, result, tripwire, notes,
            prev_hash, row_hash)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
        params![
            rec.ts,
            rec.user_prompt,
            sources,
            rec.model,
            rec.model_output,
            rec.tool_name,
            rec.tool_target,
            rec.gated as i64,
            rec.decision,
            rec.result,
            rec.tripwire as i64,
            rec.notes,
            prev_hash,
            row_hash,
        ],
    )
    .map_err(|e| e.to_string())?;
    let id = tx.last_insert_rowid();
    tx.commit().map_err(|e| e.to_string())?;
    Ok(id)
}

/// Finalize the user's decision + action result on an existing row (the only
/// legitimate mutation — and only of decision/result). Because the hash chain
/// covers the whole row, we re-chain from this row forward so the log stays
/// self-consistent. The decided row is almost always the newest, so this is
/// usually a single-row recompute; an EXTERNAL edit that doesn't re-chain is
/// exactly what `verify` catches.
pub fn update_decision(
    conn: &Connection,
    id: i64,
    decision: &str,
    result: &str,
) -> Result<(), String> {
    let prior = match decision {
        "authorized" | "expired" | "denied" => "pending",
        "approved" | "failed" => "authorized",
        _ => return Err("invalid audit transition".into()),
    };
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    if !verify(&tx)?.ok {
        return Err("Audit chain mismatch. Decision blocked.".into());
    }
    let changed = tx.execute(
        "UPDATE audit SET decision = ?1, result = ?2 WHERE id = ?3 AND decision = ?4 AND gated = 1",
        params![decision, result, id, prior],
    ).map_err(|e| e.to_string())?;
    if changed != 1 {
        return Err("Request missing or already resolved".into());
    }
    rechain_from(&tx, id)?;
    tx.commit().map_err(|e| e.to_string())
}

/// Recompute prev_hash/row_hash for every row with id >= start_id, seeding from
/// the (untouched) row just before start_id.
fn rechain_from(conn: &Connection, start_id: i64) -> Result<(), String> {
    let mut prev = conn
        .query_row(
            "SELECT row_hash FROM audit WHERE id < ?1 ORDER BY id DESC LIMIT 1",
            params![start_id],
            |r| r.get::<_, String>(0),
        )
        .optional().map_err(|e| e.to_string())?.unwrap_or_default();

    let mut stmt = conn
        .prepare(
            "SELECT id, ts, user_prompt, context_sources, model, model_output,
                    tool_name, tool_target, gated, decision, result, tripwire, notes
             FROM audit WHERE id >= ?1 ORDER BY id ASC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![start_id], row_to_audit)
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;

    for r in rows {
        let sources = serde_json::to_string(&r.context_sources).unwrap_or_else(|_| "[]".into());
        let h = row_digest(
            &prev,
            r.ts,
            &r.user_prompt,
            &sources,
            &r.model,
            &r.model_output,
            r.tool_name.as_deref(),
            r.tool_target.as_deref(),
            r.gated,
            &r.decision,
            &r.result,
            r.tripwire,
            &r.notes,
        );
        conn.execute(
            "UPDATE audit SET prev_hash = ?1, row_hash = ?2 WHERE id = ?3",
            params![prev, h, r.id],
        )
        .map_err(|e| e.to_string())?;
        prev = h;
    }
    Ok(())
}

/// Result of verifying the audit hash chain.
#[derive(Debug, Clone, Serialize)]
pub struct VerifyResult {
    pub ok: bool,
    /// The id of the first row whose stored hash doesn't match a recompute
    /// (i.e. the earliest tampered/reordered row), if any.
    pub broken_id: Option<i64>,
    pub rows_checked: i64,
}

/// Walk the log oldest→newest and recompute the chain. This checks the surviving records only.
pub fn verify(conn: &Connection) -> Result<VerifyResult, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, ts, user_prompt, context_sources, model, model_output,
                    tool_name, tool_target, gated, decision, result, tripwire, notes
             FROM audit ORDER BY id ASC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], row_to_audit)
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;

    let mut prev = String::new();
    let mut checked = 0i64;
    for r in &rows {
        checked += 1;
        let sources = serde_json::to_string(&r.context_sources).unwrap_or_else(|_| "[]".into());
        let expected = row_digest(
            &prev,
            r.ts,
            &r.user_prompt,
            &sources,
            &r.model,
            &r.model_output,
            r.tool_name.as_deref(),
            r.tool_target.as_deref(),
            r.gated,
            &r.decision,
            &r.result,
            r.tripwire,
            &r.notes,
        );
        let (link, stored, raw_sources, gated, tripwire): (String, String, String, i64, i64) = conn
            .query_row("SELECT prev_hash, row_hash, context_sources, gated, tripwire FROM audit WHERE id = ?1", params![r.id], |x| {
                Ok((x.get(0)?, x.get(1)?, x.get(2)?, x.get(3)?, x.get(4)?))
            })
            .map_err(|e| e.to_string())?;
        if link != prev || stored != expected || sources != raw_sources
            || gated != i64::from(r.gated) || tripwire != i64::from(r.tripwire) {
            return Ok(VerifyResult {
                ok: false,
                broken_id: Some(r.id),
                rows_checked: checked,
            });
        }
        prev = stored;
    }
    Ok(VerifyResult {
        ok: true,
        broken_id: None,
        rows_checked: checked,
    })
}

pub fn list(conn: &Connection, limit: i64) -> Result<Vec<AuditRow>, String> {
    let limit = limit.clamp(1, 1000);
    let mut stmt = conn
        .prepare(
            "SELECT id, ts, user_prompt, context_sources, model, model_output,
                    tool_name, tool_target, gated, decision, result, tripwire, notes
             FROM audit ORDER BY id DESC LIMIT ?1",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![limit], row_to_audit)
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

fn row_to_audit(row: &rusqlite::Row<'_>) -> rusqlite::Result<AuditRow> {
    let sources_json: String = row.get(3)?;
    let context_sources: Vec<String> =
        serde_json::from_str(&sources_json).unwrap_or_default();
    Ok(AuditRow {
        id: row.get(0)?,
        ts: row.get(1)?,
        user_prompt: row.get(2)?,
        context_sources,
        model: row.get(4)?,
        model_output: row.get(5)?,
        tool_name: row.get(6)?,
        tool_target: row.get(7)?,
        gated: row.get::<_, i64>(8)? != 0,
        decision: row.get(9)?,
        result: row.get(10)?,
        tripwire: row.get::<_, i64>(11)? != 0,
        notes: row.get(12)?,
    })
}

// ---- Tauri commands (chrome-only) ----------------------------------------

/// List recent audit records, newest first.
#[tauri::command]
pub fn audit_list<R: Runtime>(
    webview: tauri::Webview<R>,
    db: tauri::State<'_, Db>,
    limit: Option<i64>,
) -> Result<serde_json::Value, String> {
    require_chrome(&webview)?;
    let conn = db.0.lock().unwrap();
    let rows = list(&conn, limit.unwrap_or(200))?;
    serde_json::to_value(rows).map_err(|e| e.to_string())
}

/// Export the ENTIRE audit log as a pretty-printed JSON string (for the "export"
/// button — the user can save it, inspect it, or attach it to a report).
#[tauri::command]
pub fn audit_export_json<R: Runtime>(
    webview: tauri::Webview<R>,
    db: tauri::State<'_, Db>,
) -> Result<String, String> {
    require_chrome(&webview)?;
    let conn = db.0.lock().unwrap();
    let rows = list(&conn, 1000)?;
    serde_json::to_string_pretty(&rows).map_err(|e| e.to_string())
}

/// Check local consistency. An independent checkpoint is needed to detect tail truncation.
#[tauri::command]
pub fn audit_verify<R: Runtime>(
    webview: tauri::Webview<R>,
    db: tauri::State<'_, Db>,
) -> Result<serde_json::Value, String> {
    require_chrome(&webview)?;
    let conn = db.0.lock().unwrap();
    let result = verify(&conn)?;
    serde_json::to_value(result).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        init(&c).unwrap();
        c
    }

    fn rec() -> AuditRecord {
        AuditRecord {
            ts: 100,
            user_prompt: "summarize".into(),
            context_sources: vec!["https://example.com".into()],
            model: "phi4-mini".into(),
            model_output: "the page says hi".into(),
            tool_name: Some("open_url".into()),
            tool_target: Some("https://example.com".into()),
            gated: true,
            decision: "pending".into(),
            result: String::new(),
            tripwire: false,
            notes: String::new(),
        }
    }

    #[test]
    fn insert_and_list_roundtrip() {
        let c = mem();
        let id = insert(&c, &rec()).unwrap();
        let rows = list(&c, 10).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, id);
        assert_eq!(rows[0].user_prompt, "summarize");
        assert_eq!(rows[0].context_sources, vec!["https://example.com"]);
        assert_eq!(rows[0].decision, "pending");
    }

    #[test]
    fn decision_update_finalizes_row() {
        let c = mem();
        let id = insert(&c, &rec()).unwrap();
        update_decision(&c, id, "denied", "user denied").unwrap();
        let rows = list(&c, 10).unwrap();
        assert_eq!(rows[0].decision, "denied");
        assert_eq!(rows[0].result, "user denied");
    }

    #[test]
    fn newest_first() {
        let c = mem();
        let mut r1 = rec();
        r1.user_prompt = "first".into();
        insert(&c, &r1).unwrap();
        let mut r2 = rec();
        r2.user_prompt = "second".into();
        insert(&c, &r2).unwrap();
        let rows = list(&c, 10).unwrap();
        assert_eq!(rows[0].user_prompt, "second");
        assert_eq!(rows[1].user_prompt, "first");
    }

    // ---- Tamper-evident hash chain (task 12) --------------------------------

    #[test]
    fn chain_verifies_after_inserts() {
        let c = mem();
        for i in 0..5 {
            let mut r = rec();
            r.user_prompt = format!("prompt {i}");
            insert(&c, &r).unwrap();
        }
        let v = verify(&c).unwrap();
        assert!(v.ok, "fresh chain must verify");
        assert_eq!(v.broken_id, None);
        assert_eq!(v.rows_checked, 5);
    }

    #[test]
    fn chain_survives_legitimate_decision_update() {
        let c = mem();
        let id1 = insert(&c, &rec()).unwrap();
        insert(&c, &rec()).unwrap(); // a later row, to prove re-chain forward
        update_decision(&c, id1, "denied", "user denied").unwrap();
        let v = verify(&c).unwrap();
        assert!(v.ok, "decision update must re-chain and stay valid");
    }

    #[test]
    fn tampering_a_row_is_detected() {
        let c = mem();
        insert(&c, &rec()).unwrap();
        let mid = insert(&c, &rec()).unwrap();
        insert(&c, &rec()).unwrap();
        // Simulate an external process editing the log directly (no re-chain).
        c.execute(
            "UPDATE audit SET model_output = 'REDACTED' WHERE id = ?1",
            params![mid],
        )
        .unwrap();
        let v = verify(&c).unwrap();
        assert!(!v.ok, "an edited row must fail verification");
        assert_eq!(v.broken_id, Some(mid));
    }

    #[test]
    fn deleting_a_row_is_detected() {
        let c = mem();
        insert(&c, &rec()).unwrap();
        let mid = insert(&c, &rec()).unwrap();
        insert(&c, &rec()).unwrap();
        c.execute("DELETE FROM audit WHERE id = ?1", params![mid]).unwrap();
        let v = verify(&c).unwrap();
        assert!(!v.ok, "a deleted row must break the chain for later rows");
    }

    #[test]
    fn cannot_rewrite_a_final_decision() {
        let c = mem();
        let id = insert(&c, &rec()).unwrap();
        update_decision(&c, id, "expired", "timeout").unwrap();
        assert!(update_decision(&c, id, "authorized", "").is_err());
        assert_eq!(list(&c, 1).unwrap()[0].decision, "expired");
    }

    #[test]
    fn authorization_must_precede_execution_result() {
        let c = mem();
        let id = insert(&c, &rec()).unwrap();
        assert!(update_decision(&c, id, "approved", "").is_err());
        update_decision(&c, id, "authorized", "").unwrap();
        update_decision(&c, id, "failed", "disk error").unwrap();
        assert!(verify(&c).unwrap().ok);
    }

    #[test]
    fn broken_link_blocks_rechaining() {
        let c = mem();
        let id = insert(&c, &rec()).unwrap();
        insert(&c, &rec()).unwrap();
        c.execute("UPDATE audit SET prev_hash='changed' WHERE id > ?1", [id]).unwrap();
        assert!(!verify(&c).unwrap().ok);
        assert!(update_decision(&c, id, "authorized", "").is_err());
        assert_eq!(list(&c, 2).unwrap()[1].decision, "pending");
    }

    #[test]
    fn write_failure_rolls_back_decision() {
        let c = mem();
        let id = insert(&c, &rec()).unwrap();
        c.execute_batch("CREATE TRIGGER refuse BEFORE UPDATE OF row_hash ON audit BEGIN SELECT RAISE(ABORT,'test'); END;").unwrap();
        assert!(update_decision(&c, id, "denied", "").is_err());
        assert!(verify(&c).unwrap().ok);
        assert_eq!(list(&c, 1).unwrap()[0].decision, "pending");
    }
}
