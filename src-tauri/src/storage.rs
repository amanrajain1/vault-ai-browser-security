//! Zone 1 (TRUSTED) persistent storage: history + settings, in SQLite.
//!
//! Per the security architecture, storage is owned entirely by the Rust core.
//! Web content (Zone 3) never reaches these APIs — the tab capability grants no
//! storage commands, and every command here goes through the chrome-only ACL.

use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection};
use serde::Serialize;
use tauri::Runtime;

use crate::tabs::require_chrome;

pub struct Db(pub Mutex<Connection>);

#[derive(Serialize)]
pub struct HistoryEntry {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub visited_at: i64,
}

/// Settings the user can change. Keys are a fixed allowlist so a bad key can't
/// bloat the table; unknown keys are rejected. Values are opaque strings the
/// frontend interprets (e.g. search_engine is an engine id).
const SETTING_KEYS: &[&str] = &[
    "search_engine",
    "model",
    "theme",
    // BYOK cloud model routing. `provider` is "local" (default) or a cloud tag
    // ("anthropic"/"openai"/"openrouter"); `cloud_model` is the provider-native
    // model id used when provider != "local". Keys themselves live in the OS
    // credential store, never here.
    "provider",
    "cloud_model",
    // Optional self-hosted SearXNG base URL for the research agent. Empty = use
    // the DuckDuckGo fallback.
    "searxng_url",
];

fn default_setting(key: &str) -> &'static str {
    match key {
        "search_engine" => "duckduckgo",
        // Must fit the founder's 4GB VRAM budget (brief section 4).
        "model" => "phi4-mini",
        "theme" => "dark",
        // Local is the default — privacy is the pitch (brief item 11).
        "provider" => "local",
        "cloud_model" => "",
        "searxng_url" => "",
        _ => "",
    }
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn open(path: &std::path::Path) -> Result<Connection, String> {
    let conn = Connection::open(path).map_err(|e| e.to_string())?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         CREATE TABLE IF NOT EXISTS history (
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           url TEXT NOT NULL,
           title TEXT NOT NULL DEFAULT '',
           visited_at INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS idx_history_visited ON history(visited_at DESC);
         CREATE TABLE IF NOT EXISTS settings (
           key TEXT PRIMARY KEY,
           value TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS notes (
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           title TEXT NOT NULL,
           content TEXT NOT NULL,
           source_url TEXT NOT NULL DEFAULT '',
           created_at INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS workspaces (
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           name TEXT NOT NULL,
           urls TEXT NOT NULL DEFAULT '[]',
           created_at INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS site_policy (
           origin TEXT PRIMARY KEY,
           allowed INTEGER NOT NULL DEFAULT 1
         );
         CREATE TABLE IF NOT EXISTS bookmarks (
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           url TEXT NOT NULL UNIQUE,
           title TEXT NOT NULL DEFAULT '',
           favicon TEXT NOT NULL DEFAULT '',
           folder TEXT NOT NULL DEFAULT '',
           created_at INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS research_runs (
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           prompt TEXT NOT NULL,
           report TEXT NOT NULL,
           sources TEXT NOT NULL DEFAULT '[]',
           created_at INTEGER NOT NULL,
           embedding BLOB
         );
         CREATE TABLE IF NOT EXISTS credentials (
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           origin TEXT NOT NULL,
           username TEXT NOT NULL DEFAULT '',
           created_at INTEGER NOT NULL
         );",
    )
    .map_err(|e| e.to_string())?;
    // Semantic-search embedding column (brief §5.1 #4). Migrate older DBs.
    let _ = conn.execute("ALTER TABLE history ADD COLUMN embedding BLOB", []);
    // The audit log lives in the same DB; its schema is owned by the firewall.
    crate::firewall::audit::init(&conn)?;
    backfill_embeddings(&conn);
    Ok(conn)
}

/// Compute the embedding text for a visit: title + url (the two signals we have
/// without re-fetching the page).
fn embed_text(title: &str, url: &str) -> Vec<u8> {
    crate::embed::to_blob(&crate::embed::embed(&format!("{title} {url}")))
}

/// One-time (idempotent) pass to embed any history rows created before the
/// column existed, so semantic search covers the whole log.
fn backfill_embeddings(conn: &Connection) {
    let rows: Vec<(i64, String, String)> = {
        let Ok(mut stmt) = conn.prepare(
            "SELECT id, title, url FROM history WHERE embedding IS NULL LIMIT 5000",
        ) else {
            return;
        };
        let Ok(mapped) = stmt.query_map([], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
        }) else {
            return;
        };
        mapped.filter_map(|r| r.ok()).collect()
    };
    for (id, title, url) in rows {
        let _ = conn.execute(
            "UPDATE history SET embedding = ?1 WHERE id = ?2",
            params![embed_text(&title, &url), id],
        );
    }
}

/// Persist a note created via the firewall Gate (an approved `save_note`).
/// Returns the new row id. Zone-1 only — reachable solely from the Gate after
/// user approval, never directly from a webview command.
pub fn insert_note(
    conn: &Connection,
    title: &str,
    content: &str,
    source_url: &str,
) -> Result<i64, String> {
    conn.execute(
        "INSERT INTO notes (title, content, source_url, created_at) VALUES (?1,?2,?3,?4)",
        params![title, content, source_url, now_secs()],
    )
    .map_err(|e| e.to_string())?;
    Ok(conn.last_insert_rowid())
}

/// Record a completed page visit. Only http/https is stored (no about:blank or
/// error pages). Reloads and the title-arrives-late case collapse into the most
/// recent row for the same URL within a short window instead of duplicating.
pub fn record_visit(conn: &Connection, url: &str, title: &str) {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return;
    }
    let now = now_secs();
    let recent: Option<(i64, i64)> = conn
        .query_row(
            "SELECT id, visited_at FROM history WHERE url = ?1 ORDER BY id DESC LIMIT 1",
            params![url],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok();

    let emb = embed_text(title, url);
    match recent {
        // Same URL seen within 5s: treat as the same visit (reload / late title).
        Some((id, visited_at)) if now - visited_at <= 5 => {
            let _ = conn.execute(
                "UPDATE history SET title = ?1, visited_at = ?2, embedding = ?3 WHERE id = ?4",
                params![title, now, emb, id],
            );
        }
        _ => {
            let _ = conn.execute(
                "INSERT INTO history (url, title, visited_at, embedding) VALUES (?1, ?2, ?3, ?4)",
                params![url, title, now, emb],
            );
        }
    }
}

/// Update the title of the most recent visit to `url` (report_page_meta fires
/// after the page load completes, once the real <title> is known). Recomputes
/// the embedding from the settled title so semantic search uses the real title.
pub fn update_latest_title(conn: &Connection, url: &str, title: &str) {
    if title.is_empty() {
        return;
    }
    let emb = embed_text(title, url);
    let _ = conn.execute(
        "UPDATE history SET title = ?1, embedding = ?2
         WHERE id = (SELECT id FROM history WHERE url = ?3 ORDER BY id DESC LIMIT 1)",
        params![title, emb, url],
    );
}

fn like_escape(input: &str) -> String {
    input
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// Substring history search, most recent first. (Semantic/embedding search over
/// this table lands in Week 2 with the transformers.js + HNSW pipeline.)
pub fn query_history(
    conn: &Connection,
    query: &str,
    limit: i64,
) -> Result<Vec<HistoryEntry>, String> {
    let limit = limit.clamp(1, 200);
    let mut stmt;
    let rows_iter = if query.trim().is_empty() {
        stmt = conn
            .prepare(
                "SELECT id, url, title, visited_at FROM history
                 ORDER BY visited_at DESC LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        stmt.query(params![limit])
    } else {
        let pat = format!("%{}%", like_escape(query.trim()));
        stmt = conn
            .prepare(
                "SELECT id, url, title, visited_at FROM history
                 WHERE title LIKE ?1 ESCAPE '\\' OR url LIKE ?1 ESCAPE '\\'
                 ORDER BY visited_at DESC LIMIT ?2",
            )
            .map_err(|e| e.to_string())?;
        stmt.query(params![pat, limit])
    };

    let mut rows = rows_iter.map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    while let Some(row) = rows.next().map_err(|e| e.to_string())? {
        out.push(HistoryEntry {
            id: row.get(0).map_err(|e| e.to_string())?,
            url: row.get(1).map_err(|e| e.to_string())?,
            title: row.get(2).map_err(|e| e.to_string())?,
            visited_at: row.get(3).map_err(|e| e.to_string())?,
        });
    }
    Ok(out)
}

pub fn read_settings(conn: &Connection) -> Result<serde_json::Value, String> {
    let mut map = serde_json::Map::new();
    for key in SETTING_KEYS {
        let value: String = conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |r| r.get(0),
            )
            .unwrap_or_else(|_| default_setting(key).to_string());
        map.insert((*key).to_string(), serde_json::Value::String(value));
    }
    Ok(serde_json::Value::Object(map))
}

pub fn write_setting(conn: &Connection, key: &str, value: &str) -> Result<(), String> {
    if !SETTING_KEYS.contains(&key) {
        return Err(format!("unknown setting key: {key}"));
    }
    if value.len() > 200 {
        return Err("setting value too long".into());
    }
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

// ---- Tauri commands (chrome-only) ----------------------------------------

#[tauri::command]
pub fn search_history<R: Runtime>(
    webview: tauri::Webview<R>,
    db: tauri::State<'_, Db>,
    query: String,
    limit: Option<i64>,
) -> Result<serde_json::Value, String> {
    require_chrome(&webview)?;
    let conn = db.0.lock().unwrap();
    let entries = query_history(&conn, &query, limit.unwrap_or(50))?;
    serde_json::to_value(entries).map_err(|e| e.to_string())
}

/// Semantic (vector) history search — ranks by meaning/relevance rather than
/// substring. Fully on-device (see embed.rs). Falls back to nothing when the
/// query is empty; the palette also keeps substring search for exact matches.
#[tauri::command]
pub fn search_history_semantic<R: Runtime>(
    webview: tauri::Webview<R>,
    db: tauri::State<'_, Db>,
    query: String,
    limit: Option<i64>,
) -> Result<serde_json::Value, String> {
    require_chrome(&webview)?;
    let conn = db.0.lock().unwrap();
    let hits = crate::embed::search(&conn, &query, limit.unwrap_or(8))?;
    serde_json::to_value(hits).map_err(|e| e.to_string())
}

/// Full history listing for the Library page — most-recent first, paginated.
/// (The palette uses the smaller `search_history`; this is the whole log so the
/// page can group it by day.) A blank query returns everything up to `limit`.
#[tauri::command]
pub fn list_history<R: Runtime>(
    webview: tauri::Webview<R>,
    db: tauri::State<'_, Db>,
    query: String,
    limit: Option<i64>,
) -> Result<serde_json::Value, String> {
    require_chrome(&webview)?;
    let conn = db.0.lock().unwrap();
    let entries = query_history(&conn, &query, limit.unwrap_or(500))?;
    serde_json::to_value(entries).map_err(|e| e.to_string())
}

/// Delete a single history row (and its embedding, which lives on the same row).
#[tauri::command]
pub fn delete_history_entry<R: Runtime>(
    webview: tauri::Webview<R>,
    db: tauri::State<'_, Db>,
    id: i64,
) -> Result<(), String> {
    require_chrome(&webview)?;
    let conn = db.0.lock().unwrap();
    conn.execute("DELETE FROM history WHERE id = ?1", params![id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Clear browsing history. `since` is a Unix-seconds cutoff: rows with
/// `visited_at >= since` are removed (so "last hour" / "today" pass a cutoff,
/// and "everything" passes 0). Privacy-first: deletion is first-class here.
#[tauri::command]
pub fn clear_history<R: Runtime>(
    webview: tauri::Webview<R>,
    db: tauri::State<'_, Db>,
    since: Option<i64>,
) -> Result<usize, String> {
    require_chrome(&webview)?;
    let conn = db.0.lock().unwrap();
    let n = conn
        .execute("DELETE FROM history WHERE visited_at >= ?1", params![since.unwrap_or(0)])
        .map_err(|e| e.to_string())?;
    Ok(n)
}

// ---- Bookmarks -----------------------------------------------------------

#[derive(Serialize)]
pub struct Bookmark {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub favicon: String,
    pub folder: String,
    pub created_at: i64,
}

/// Bookmark a page (upsert on URL — re-bookmarking updates the title/favicon
/// rather than duplicating). Ordinary user data owned by the trusted core;
/// opening a bookmark later is a normal navigation, never an AI action.
#[tauri::command]
pub fn add_bookmark<R: Runtime>(
    webview: tauri::Webview<R>,
    db: tauri::State<'_, Db>,
    url: String,
    title: String,
    favicon: Option<String>,
    folder: Option<String>,
) -> Result<(), String> {
    require_chrome(&webview)?;
    if url.trim().is_empty() || url == "about:blank" {
        return Err("nothing to bookmark".into());
    }
    let conn = db.0.lock().unwrap();
    conn.execute(
        "INSERT INTO bookmarks (url, title, favicon, folder, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(url) DO UPDATE SET title = excluded.title, favicon = excluded.favicon",
        params![
            url,
            title,
            favicon.unwrap_or_default(),
            folder.unwrap_or_default(),
            now_secs()
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Remove a bookmark by URL (matches the address-bar star toggle).
#[tauri::command]
pub fn remove_bookmark<R: Runtime>(
    webview: tauri::Webview<R>,
    db: tauri::State<'_, Db>,
    url: String,
) -> Result<(), String> {
    require_chrome(&webview)?;
    let conn = db.0.lock().unwrap();
    conn.execute("DELETE FROM bookmarks WHERE url = ?1", params![url])
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn list_bookmarks<R: Runtime>(
    webview: tauri::Webview<R>,
    db: tauri::State<'_, Db>,
) -> Result<serde_json::Value, String> {
    require_chrome(&webview)?;
    let conn = db.0.lock().unwrap();
    let mut stmt = conn
        .prepare(
            "SELECT id, url, title, favicon, folder, created_at
             FROM bookmarks ORDER BY created_at DESC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Bookmark {
                id: r.get(0)?,
                url: r.get(1)?,
                title: r.get(2)?,
                favicon: r.get(3)?,
                folder: r.get(4)?,
                created_at: r.get(5)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let out: Vec<Bookmark> = rows.filter_map(|r| r.ok()).collect();
    serde_json::to_value(out).map_err(|e| e.to_string())
}

/// Whether a URL is bookmarked — drives the filled/empty state of the star.
#[tauri::command]
pub fn is_bookmarked<R: Runtime>(
    webview: tauri::Webview<R>,
    db: tauri::State<'_, Db>,
    url: String,
) -> Result<bool, String> {
    require_chrome(&webview)?;
    let conn = db.0.lock().unwrap();
    let n: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM bookmarks WHERE url = ?1",
            params![url],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    Ok(n > 0)
}

#[tauri::command]
pub fn get_settings<R: Runtime>(
    webview: tauri::Webview<R>,
    db: tauri::State<'_, Db>,
) -> Result<serde_json::Value, String> {
    require_chrome(&webview)?;
    let conn = db.0.lock().unwrap();
    read_settings(&conn)
}

#[tauri::command]
pub fn set_setting<R: Runtime>(
    webview: tauri::Webview<R>,
    db: tauri::State<'_, Db>,
    key: String,
    value: String,
) -> Result<(), String> {
    require_chrome(&webview)?;
    let conn = db.0.lock().unwrap();
    write_setting(&conn, &key, &value)
}

// ---- Workspaces (brief §5.4 #19) -----------------------------------------

#[derive(Serialize)]
pub struct Workspace {
    pub id: i64,
    pub name: String,
    pub urls: Vec<String>,
    pub created_at: i64,
}

/// Save a named set of tab URLs. Overwrites a workspace of the same name so
/// re-saving updates it rather than piling up duplicates.
#[tauri::command]
pub fn save_workspace<R: Runtime>(
    webview: tauri::Webview<R>,
    db: tauri::State<'_, Db>,
    name: String,
    urls: Vec<String>,
) -> Result<i64, String> {
    require_chrome(&webview)?;
    let name = name.trim();
    if name.is_empty() {
        return Err("workspace name is required".into());
    }
    let name: String = name.chars().take(120).collect();
    // Only keep real navigable urls (guard against about:blank/empties).
    let urls: Vec<String> = urls
        .into_iter()
        .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
        .take(200)
        .collect();
    let urls_json = serde_json::to_string(&urls).unwrap_or_else(|_| "[]".into());
    let conn = db.0.lock().unwrap();
    conn.execute("DELETE FROM workspaces WHERE name = ?1", params![name])
        .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO workspaces (name, urls, created_at) VALUES (?1, ?2, ?3)",
        params![name, urls_json, now_secs()],
    )
    .map_err(|e| e.to_string())?;
    Ok(conn.last_insert_rowid())
}

#[tauri::command]
pub fn list_workspaces<R: Runtime>(
    webview: tauri::Webview<R>,
    db: tauri::State<'_, Db>,
) -> Result<serde_json::Value, String> {
    require_chrome(&webview)?;
    let conn = db.0.lock().unwrap();
    let mut stmt = conn
        .prepare("SELECT id, name, urls, created_at FROM workspaces ORDER BY name ASC")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            let urls_json: String = r.get(2)?;
            Ok(Workspace {
                id: r.get(0)?,
                name: r.get(1)?,
                urls: serde_json::from_str(&urls_json).unwrap_or_default(),
                created_at: r.get(3)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    serde_json::to_value(out).map_err(|e| e.to_string())
}

/// Return the URLs of a workspace so the frontend can open them as tabs. (The
/// frontend opens tabs via create_tab — storage doesn't drive the UI.)
#[tauri::command]
pub fn restore_workspace<R: Runtime>(
    webview: tauri::Webview<R>,
    db: tauri::State<'_, Db>,
    id: i64,
) -> Result<Vec<String>, String> {
    require_chrome(&webview)?;
    let conn = db.0.lock().unwrap();
    let urls_json: String = conn
        .query_row("SELECT urls FROM workspaces WHERE id = ?1", params![id], |r| {
            r.get(0)
        })
        .map_err(|e| e.to_string())?;
    Ok(serde_json::from_str(&urls_json).unwrap_or_default())
}

#[tauri::command]
pub fn delete_workspace<R: Runtime>(
    webview: tauri::Webview<R>,
    db: tauri::State<'_, Db>,
    id: i64,
) -> Result<(), String> {
    require_chrome(&webview)?;
    let conn = db.0.lock().unwrap();
    conn.execute("DELETE FROM workspaces WHERE id = ?1", params![id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

// ---- Per-site AI policy (item 18) ----------------------------------------

/// The scheme+host+port of a URL (its origin). Policy is keyed by origin so a
/// decision covers a whole site, not one page.
pub fn origin_of(url: &str) -> Option<String> {
    let parsed = tauri::Url::parse(url).ok()?;
    let host = parsed.host_str()?;
    Some(match parsed.port() {
        Some(p) => format!("{}://{}:{}", parsed.scheme(), host, p),
        None => format!("{}://{}", parsed.scheme(), host),
    })
}

/// Whether a site's page text may be sent to the AI. Default: allowed (true).
/// Called from the extraction path (Zone 1) to enforce the user's choice — a
/// blocked site never feeds the AI envelope, even if chat-with-page is on.
pub fn site_allowed(conn: &Connection, origin: &str) -> bool {
    conn.query_row(
        "SELECT allowed FROM site_policy WHERE origin = ?1",
        params![origin],
        |r| r.get::<_, i64>(0),
    )
    .map(|v| v != 0)
    .unwrap_or(true)
}

/// Read the policy for a URL's origin (for the sidebar toggle).
#[tauri::command]
pub fn get_site_policy<R: Runtime>(
    webview: tauri::Webview<R>,
    db: tauri::State<'_, Db>,
    url: String,
) -> Result<bool, String> {
    require_chrome(&webview)?;
    let Some(origin) = origin_of(&url) else {
        return Ok(true);
    };
    let conn = db.0.lock().unwrap();
    Ok(site_allowed(&conn, &origin))
}

/// Set whether a URL's origin may be sent to the AI.
#[tauri::command]
pub fn set_site_policy<R: Runtime>(
    webview: tauri::Webview<R>,
    db: tauri::State<'_, Db>,
    url: String,
    allowed: bool,
) -> Result<(), String> {
    require_chrome(&webview)?;
    let origin = origin_of(&url).ok_or("not a site origin")?;
    let conn = db.0.lock().unwrap();
    conn.execute(
        "INSERT INTO site_policy (origin, allowed) VALUES (?1, ?2)
         ON CONFLICT(origin) DO UPDATE SET allowed = excluded.allowed",
        params![origin, allowed as i64],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}
