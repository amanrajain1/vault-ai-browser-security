//! Zone 1 (TRUSTED) password vault.
//!
//! A credential store the USER manages. Design constraints, per Vault's model:
//!  - The **secret never reaches the frontend**. The metadata index (origin +
//!    username) lives in SQLite; the password itself lives ONLY in the OS
//!    credential store (Windows Credential Manager, the same keyring the cloud
//!    API keys use). `list_credentials` returns origin/username only.
//!  - **No page autofill.** There is no path that injects a secret into a Zone-3
//!    tab. "Copy password" writes the secret to the OS clipboard *in Rust*
//!    (arboard) so it never passes through JS.
//!  - **Not AI-reachable.** No tool routes to any of these; all are chrome-only
//!    and absent from the tab capability. The AI layer never sees credentials.

use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime};

use crate::storage::Db;
use crate::tabs::require_chrome;

const KEYRING_SERVICE: &str = "com.vyomops.vault.credentials";

/// Keyring account name for a credential row. The secret is stored under this;
/// the SQLite row holds everything EXCEPT the secret.
fn account(id: i64) -> String {
    format!("cred-{id}")
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Public shape of a credential — deliberately WITHOUT the secret.
#[derive(Serialize)]
pub struct CredentialMeta {
    pub id: i64,
    pub origin: String,
    pub username: String,
    pub created_at: i64,
}

/// Save a credential. The secret goes straight to the OS keyring; only the
/// origin/username index is written to SQLite. If the keyring write fails the
/// index row is rolled back so we never show a credential with no password.
#[tauri::command]
pub fn add_credential<R: Runtime>(
    app: AppHandle<R>,
    webview: tauri::Webview<R>,
    origin: String,
    username: String,
    secret: String,
) -> Result<i64, String> {
    require_chrome(&webview)?;
    let origin = origin.trim().to_string();
    if origin.is_empty() {
        return Err("A site/origin is required.".into());
    }
    if secret.is_empty() {
        return Err("A password is required.".into());
    }
    let db = app.state::<Db>();
    let conn = db.0.lock().unwrap();
    conn.execute(
        "INSERT INTO credentials (origin, username, created_at) VALUES (?1, ?2, ?3)",
        rusqlite::params![origin, username.trim(), now_secs()],
    )
    .map_err(|e| e.to_string())?;
    let id = conn.last_insert_rowid();

    let entry = keyring::Entry::new(KEYRING_SERVICE, &account(id)).map_err(|e| e.to_string())?;
    match entry.set_password(&secret) {
        Ok(()) => Ok(id),
        Err(e) => {
            // Roll back the index so it never dangles without a secret.
            let _ = conn.execute("DELETE FROM credentials WHERE id = ?1", rusqlite::params![id]);
            Err(e.to_string())
        }
    }
}

/// List stored credentials — origin + username only. The secret is NEVER
/// returned; the frontend has no way to read it.
#[tauri::command]
pub fn list_credentials<R: Runtime>(
    app: AppHandle<R>,
    webview: tauri::Webview<R>,
) -> Result<serde_json::Value, String> {
    require_chrome(&webview)?;
    let db = app.state::<Db>();
    let conn = db.0.lock().unwrap();
    let mut stmt = conn
        .prepare(
            "SELECT id, origin, username, created_at FROM credentials
             ORDER BY origin, username",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(CredentialMeta {
                id: r.get(0)?,
                origin: r.get(1)?,
                username: r.get(2)?,
                created_at: r.get(3)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let out: Vec<CredentialMeta> = rows.filter_map(|r| r.ok()).collect();
    serde_json::to_value(out).map_err(|e| e.to_string())
}

/// Delete a credential: remove the secret from the keyring and the index row.
#[tauri::command]
pub fn delete_credential<R: Runtime>(
    app: AppHandle<R>,
    webview: tauri::Webview<R>,
    id: i64,
) -> Result<(), String> {
    require_chrome(&webview)?;
    if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, &account(id)) {
        let _ = entry.delete_credential();
    }
    let db = app.state::<Db>();
    let conn = db.0.lock().unwrap();
    conn.execute("DELETE FROM credentials WHERE id = ?1", rusqlite::params![id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Copy a credential's password to the OS clipboard — entirely in the trusted
/// core. The plaintext is read from the keyring and handed to the clipboard
/// here; it never crosses the IPC boundary to the frontend.
#[tauri::command]
pub fn copy_credential<R: Runtime>(
    webview: tauri::Webview<R>,
    id: i64,
) -> Result<(), String> {
    require_chrome(&webview)?;
    let entry = keyring::Entry::new(KEYRING_SERVICE, &account(id)).map_err(|e| e.to_string())?;
    let secret = entry
        .get_password()
        .map_err(|_| "No stored password for this entry.".to_string())?;
    let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    clipboard.set_text(secret).map_err(|e| e.to_string())?;
    Ok(())
}
