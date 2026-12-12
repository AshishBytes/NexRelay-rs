use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, bail};
use nexrelay_protocol::sanitize_local_filename;
use rusqlite::{Connection, OptionalExtension, params};

pub fn credential(name: &str) -> Result<keyring::Entry> {
    Ok(keyring::Entry::new("NexRelay", name)?)
}

pub fn read_credential<T: serde::de::DeserializeOwned>(name: &str) -> Result<Option<T>> {
    match credential(name)?.get_secret() {
        Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub fn save_credential(name: &str, value: &impl serde::Serialize) -> Result<()> {
    credential(name)?.set_secret(&serde_json::to_vec(value)?)?;
    Ok(())
}

pub fn delete_credential(name: &str) -> Result<()> {
    match credential(name)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ItemCategory {
    Screenshot,
    Photo,
    Link,
    Note,
    Clipboard,
    File,
}

impl ItemCategory {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Screenshot => "Screenshot",
            Self::Photo => "Photo",
            Self::Link => "Link",
            Self::Note => "Note",
            Self::Clipboard => "Clipboard",
            Self::File => "File",
        }
    }
}

#[derive(Clone, Debug)]
pub struct InboxItem {
    pub id: i64,
    pub title: String,
    pub sender: String,
    pub arrived: String,
    pub file: Option<PathBuf>,
    pub kind: String,
    pub direction: String,
    pub size_bytes: Option<i64>,
    pub receipt: String,
    pub receipt_detail: Option<String>,
}

impl InboxItem {
    pub fn category(&self) -> ItemCategory {
        if self.kind == "clipboard" {
            return ItemCategory::Clipboard;
        }
        if self.file.is_some() || self.kind == "file" {
            let lower = self.title.to_ascii_lowercase();
            let ext = Path::new(&lower)
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("");
            let is_image = matches!(
                ext,
                "png" | "jpg" | "jpeg" | "webp" | "gif" | "heic" | "bmp"
            );
            if is_image && lower.contains("screenshot") {
                ItemCategory::Screenshot
            } else if is_image {
                ItemCategory::Photo
            } else {
                ItemCategory::File
            }
        } else if self.kind == "download" || self.link_url().is_some() {
            ItemCategory::Link
        } else {
            ItemCategory::Note
        }
    }

    pub fn link_url(&self) -> Option<&str> {
        let trimmed = self.title.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("http://") || lower.starts_with("https://") {
            return Some(trimmed);
        }
        if self.kind == "download" && trimmed.ends_with(')') {
            for prefix in [" (https://", " (http://"] {
                if let Some(pos) = lower.rfind(prefix) {
                    let start = pos + 2;
                    let end = trimmed.len() - 1;
                    if start < end {
                        return Some(&trimmed[start..end]);
                    }
                }
            }
        }
        None
    }

    pub fn is_sending(&self) -> bool {
        matches!(self.receipt.as_str(), "sending" | "awaiting_confirmation")
    }

    pub fn is_awaiting_confirmation(&self) -> bool {
        self.receipt == "awaiting_confirmation"
    }

    pub fn is_failed(&self) -> bool {
        self.receipt == "failed"
    }

    pub fn delivery_status_label(&self) -> &'static str {
        match self.receipt.as_str() {
            "sending" => "Sending",
            "awaiting_confirmation" => "Waiting for receiver confirmation",
            "failed" => {
                if self
                    .receipt_detail
                    .as_deref()
                    .is_some_and(|d| d.to_ascii_lowercase().contains("cancel"))
                {
                    "Cancelled"
                } else {
                    "Connection lost"
                }
            }
            _ => "Delivered",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ClipboardEntry {
    pub direction: String,
    pub text: String,
    pub peer_name: String,
    pub created_at: String,
}

#[derive(Clone, Debug)]
pub struct SyncPair {
    pub id: i64,
    pub pc_folder: String,
    pub phone_folder_name: String,
    pub direction: String,
    pub paused: bool,
    pub conflict_policy: String,
}

#[derive(Clone, Debug)]
pub struct DownloadHandoffEntry {
    pub direction: String,
    pub url: String,
    pub filename: Option<String>,
    pub bytes_done: i64,
    pub total_bytes: Option<i64>,
    pub created_at: String,
}

/// Resolves the storage root for `inbox.sqlite3`, settings, and received files.
/// Uses `<exe_dir>/data` when `<exe_dir>/portable.txt` exists; otherwise `<local_app_data>/NexRelay`.
pub fn resolve_app_root(exe_dir: Option<&Path>, local_app_data: Option<&Path>) -> Result<PathBuf> {
    if let Some(dir) = exe_dir.filter(|dir| dir.join("portable.txt").is_file()) {
        return Ok(dir.join("data"));
    }
    let local = local_app_data.context("missing LOCALAPPDATA")?;
    Ok(local.join("NexRelay"))
}

pub fn app_root() -> Result<PathBuf> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));
    let local_app_data = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let root = resolve_app_root(exe_dir.as_deref(), local_app_data.as_deref())?;
    fs::create_dir_all(root.join("files"))?;
    Ok(root)
}

pub fn open_db(root: &Path) -> Result<Connection> {
    let db = Connection::open(root.join("inbox.sqlite3"))?;
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS inbox (
            id INTEGER PRIMARY KEY,
            title TEXT NOT NULL,
            sender TEXT NOT NULL,
            arrived TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            file TEXT,
            kind TEXT NOT NULL DEFAULT 'file',
            direction TEXT NOT NULL DEFAULT 'received',
            size_bytes INTEGER,
            receipt TEXT NOT NULL DEFAULT 'confirmed'
        );
        CREATE TABLE IF NOT EXISTS clipboard_history (
            id INTEGER PRIMARY KEY,
            direction TEXT NOT NULL,
            text TEXT NOT NULL,
            peer_name TEXT NOT NULL,
            created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );
        CREATE TABLE IF NOT EXISTS sync_pairs (
            id INTEGER PRIMARY KEY,
            pc_folder TEXT NOT NULL,
            phone_root_id TEXT NOT NULL,
            phone_folder_name TEXT NOT NULL,
            direction TEXT NOT NULL,
            paused INTEGER NOT NULL DEFAULT 0,
            conflict_policy TEXT NOT NULL DEFAULT 'keep_newer',
            created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );
        CREATE TABLE IF NOT EXISTS download_handoffs (
            id INTEGER PRIMARY KEY,
            direction TEXT NOT NULL,
            url TEXT NOT NULL,
            filename TEXT,
            bytes_done INTEGER NOT NULL DEFAULT 0,
            total_bytes INTEGER,
            resumable INTEGER NOT NULL DEFAULT 0,
            status TEXT NOT NULL DEFAULT 'handed_off',
            created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );
        CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );",
    )?;

    // Non-destructive column migration for pre-existing M3 inbox tables.
    let existing_cols = existing_columns(&db, "inbox")?;
    for (col, decl) in [
        ("kind", "TEXT NOT NULL DEFAULT 'file'"),
        ("direction", "TEXT NOT NULL DEFAULT 'received'"),
        ("size_bytes", "INTEGER"),
        ("receipt", "TEXT NOT NULL DEFAULT 'confirmed'"),
        ("receipt_detail", "TEXT"),
    ] {
        if !existing_cols.iter().any(|c| c == col) {
            db.execute(&format!("ALTER TABLE inbox ADD COLUMN {col} {decl}"), [])?;
        }
    }
    Ok(db)
}

fn existing_columns(db: &Connection, table: &str) -> Result<Vec<String>> {
    let mut stmt = db.prepare(&format!("PRAGMA table_info({table})"))?;
    let cols = stmt
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(cols)
}

pub fn get_setting(db: &Connection, key: &str) -> Result<Option<String>> {
    Ok(db
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            params![key],
            |row| row.get(0),
        )
        .optional()?)
}

pub fn set_setting(db: &Connection, key: &str, value: &str) -> Result<()> {
    db.execute(
        "INSERT INTO settings(key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn insert_inbox_item(
    db: &Connection,
    title: &str,
    sender: &str,
    file: Option<&Path>,
    kind: &str,
    direction: &str,
    size_bytes: Option<i64>,
    receipt: &str,
) -> Result<i64> {
    db.execute(
        "INSERT INTO inbox(title, sender, file, kind, direction, size_bytes, receipt)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            title,
            sender,
            file.map(|p| p.to_string_lossy().into_owned()),
            kind,
            direction,
            size_bytes,
            receipt
        ],
    )?;
    Ok(db.last_insert_rowid())
}

pub fn update_inbox_receipt(
    db: &Connection,
    id: i64,
    receipt: &str,
    detail: Option<&str>,
) -> Result<()> {
    db.execute(
        "UPDATE inbox SET receipt = ?1, receipt_detail = ?2 WHERE id = ?3",
        params![receipt, detail, id],
    )?;
    Ok(())
}

pub fn fail_stale_sending_items(db: &Connection) -> Result<()> {
    db.execute(
        "UPDATE inbox
         SET receipt = 'failed',
             receipt_detail = COALESCE(receipt_detail, 'Transfer interrupted before completion.')
         WHERE receipt IN ('sending', 'awaiting_confirmation')",
        [],
    )?;
    Ok(())
}

pub fn list_inbox(db: &Connection) -> Result<Vec<InboxItem>> {
    let mut stmt = db.prepare(
        "SELECT id, title, sender, datetime(arrived, 'localtime'), file, kind, direction, size_bytes, receipt, receipt_detail
         FROM inbox ORDER BY id DESC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(InboxItem {
            id: row.get(0)?,
            title: row.get(1)?,
            sender: row.get(2)?,
            arrived: row.get(3)?,
            file: row.get::<_, Option<String>>(4)?.map(PathBuf::from),
            kind: row.get(5)?,
            direction: row.get(6)?,
            size_bytes: row.get(7)?,
            receipt: row.get(8)?,
            receipt_detail: row.get(9)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn insert_clipboard(
    db: &Connection,
    direction: &str,
    text: &str,
    peer_name: &str,
) -> Result<()> {
    db.execute(
        "INSERT INTO clipboard_history(direction, text, peer_name) VALUES (?1, ?2, ?3)",
        params![direction, text, peer_name],
    )?;
    Ok(())
}

pub fn list_clipboard(db: &Connection) -> Result<Vec<ClipboardEntry>> {
    let mut stmt = db.prepare(
        "SELECT direction, text, peer_name, datetime(created_at, 'localtime')
         FROM clipboard_history ORDER BY id DESC LIMIT 100",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(ClipboardEntry {
            direction: row.get(0)?,
            text: row.get(1)?,
            peer_name: row.get(2)?,
            created_at: row.get(3)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn insert_sync_pair(
    db: &Connection,
    pc_folder: &str,
    phone_root_id: &str,
    phone_folder_name: &str,
    direction: &str,
    conflict_policy: &str,
) -> Result<()> {
    db.execute(
        "INSERT INTO sync_pairs(pc_folder, phone_root_id, phone_folder_name, direction, conflict_policy)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            pc_folder,
            phone_root_id,
            phone_folder_name,
            direction,
            conflict_policy
        ],
    )?;
    Ok(())
}

pub fn list_sync_pairs(db: &Connection) -> Result<Vec<SyncPair>> {
    let mut stmt = db.prepare(
        "SELECT id, pc_folder, phone_folder_name, direction, paused, conflict_policy
         FROM sync_pairs ORDER BY id DESC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(SyncPair {
            id: row.get(0)?,
            pc_folder: row.get(1)?,
            phone_folder_name: row.get(2)?,
            direction: row.get(3)?,
            paused: row.get::<_, i64>(4)? != 0,
            conflict_policy: row.get(5)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn set_sync_pair_paused(db: &Connection, id: i64, paused: bool) -> Result<()> {
    db.execute(
        "UPDATE sync_pairs SET paused = ?1 WHERE id = ?2",
        params![i64::from(paused), id],
    )?;
    Ok(())
}

pub fn delete_sync_pair(db: &Connection, id: i64) -> Result<()> {
    db.execute("DELETE FROM sync_pairs WHERE id = ?1", params![id])?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn insert_download_handoff(
    db: &Connection,
    direction: &str,
    url: &str,
    filename: Option<&str>,
    bytes_done: i64,
    total_bytes: Option<i64>,
    resumable: bool,
    status: &str,
) -> Result<()> {
    db.execute(
        "INSERT INTO download_handoffs(direction, url, filename, bytes_done, total_bytes, resumable, status)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            direction,
            url,
            filename,
            bytes_done,
            total_bytes,
            i64::from(resumable),
            status
        ],
    )?;
    Ok(())
}

pub fn list_download_handoffs(db: &Connection) -> Result<Vec<DownloadHandoffEntry>> {
    let mut stmt = db.prepare(
        "SELECT direction, url, filename, bytes_done, total_bytes, datetime(created_at, 'localtime')
         FROM download_handoffs ORDER BY id DESC LIMIT 100",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(DownloadHandoffEntry {
            direction: row.get(0)?,
            url: row.get(1)?,
            filename: row.get(2)?,
            bytes_done: row.get(3)?,
            total_bytes: row.get(4)?,
            created_at: row.get(5)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn unique_file_destination(
    base_dir: &Path,
    raw_name: &str,
) -> Result<(tempfile::TempDir, PathBuf)> {
    fs::create_dir_all(base_dir)?;
    let dir = tempfile::tempdir_in(base_dir)?;
    let safe = sanitize_local_filename(raw_name);
    let path = dir.path().join(safe);
    Ok((dir, path))
}

pub fn open_local_file(path: &Path) -> Result<()> {
    Command::new("explorer.exe")
        .arg(path)
        .spawn()
        .context("launch explorer")?;
    Ok(())
}

pub fn reveal_local_file(path: &Path) -> Result<()> {
    let arg = format!("/select,{}", path.display());
    Command::new("explorer.exe")
        .arg(arg)
        .spawn()
        .context("reveal in explorer")?;
    Ok(())
}

pub fn open_validated_url(url: &str) -> Result<()> {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://"))
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        bail!("only http:// or https:// links can be opened");
    }
    Command::new("rundll32.exe")
        .args(["url.dll,FileProtocolHandler", trimmed])
        .spawn()
        .context("open URL in browser")?;
    Ok(())
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_item(title: &str, kind: &str, file: Option<&str>, receipt: &str) -> InboxItem {
        InboxItem {
            id: 1,
            title: title.to_string(),
            sender: "Pixel 8".to_string(),
            arrived: "2026-12-10 00:00:00".to_string(),
            file: file.map(PathBuf::from),
            kind: kind.to_string(),
            direction: "sent".to_string(),
            size_bytes: None,
            receipt: receipt.to_string(),
            receipt_detail: None,
        }
    }

    #[test]
    fn categorizes_timeline_items_correctly() {
        assert_eq!(
            sample_item("Screenshot_2026.png", "file", Some("a.png"), "delivered").category(),
            ItemCategory::Screenshot
        );
        assert_eq!(
            sample_item("IMG_1234.jpg", "file", Some("b.jpg"), "delivered").category(),
            ItemCategory::Photo
        );
        assert_eq!(
            sample_item("report.pdf", "file", Some("c.pdf"), "delivered").category(),
            ItemCategory::File
        );
        assert_eq!(
            sample_item("https://example.com/docs", "text", None, "delivered").category(),
            ItemCategory::Link
        );
        assert_eq!(
            sample_item("Buy groceries", "text", None, "delivered").category(),
            ItemCategory::Note
        );
        assert_eq!(
            sample_item("https://example.com", "clipboard", None, "delivered").category(),
            ItemCategory::Clipboard
        );
        let dl = sample_item(
            "Download: archive.zip (https://example.com/archive.zip)",
            "download",
            None,
            "delivered",
        );
        assert_eq!(dl.category(), ItemCategory::Link);
        assert_eq!(dl.link_url(), Some("https://example.com/archive.zip"));
    }

    #[test]
    fn receipt_transitions_and_stale_recovery_work() {
        let dir = tempfile::tempdir().unwrap();
        let db = open_db(dir.path()).unwrap();
        let id1 = insert_inbox_item(
            &db,
            "note.txt",
            "Pixel 8",
            None,
            "file",
            "sent",
            Some(12),
            "sending",
        )
        .unwrap();
        let id2 = insert_inbox_item(
            &db,
            "hello",
            "Pixel 8",
            None,
            "text",
            "sent",
            Some(5),
            "sending",
        )
        .unwrap();

        update_inbox_receipt(&db, id1, "awaiting_confirmation", None).unwrap();
        let items_mid = list_inbox(&db).unwrap();
        let first_mid = items_mid.iter().find(|i| i.id == id1).unwrap();
        assert_eq!(
            first_mid.delivery_status_label(),
            "Waiting for receiver confirmation"
        );
        update_inbox_receipt(&db, id1, "delivered", None).unwrap();
        let items = list_inbox(&db).unwrap();
        assert_eq!(items.len(), 2);
        let first = items.iter().find(|i| i.id == id1).unwrap();
        assert_eq!(first.delivery_status_label(), "Delivered");
        let second = items.iter().find(|i| i.id == id2).unwrap();
        assert_eq!(second.delivery_status_label(), "Sending");

        fail_stale_sending_items(&db).unwrap();
        let items_after = list_inbox(&db).unwrap();
        let second_after = items_after.iter().find(|i| i.id == id2).unwrap();
        assert_eq!(second_after.delivery_status_label(), "Connection lost");
        assert!(second_after.receipt_detail.is_some());
    }

    #[test]
    fn resolve_app_root_respects_portable_marker() {
        let exe_dir = tempfile::tempdir().unwrap();
        let local_app_data = tempfile::tempdir().unwrap();

        // Standard mode uses LOCALAPPDATA\NexRelay when portable.txt is absent.
        assert_eq!(
            resolve_app_root(Some(exe_dir.path()), Some(local_app_data.path())).unwrap(),
            local_app_data.path().join("NexRelay")
        );

        // A directory named portable.txt must not trigger portable mode.
        fs::create_dir(exe_dir.path().join("portable.txt")).unwrap();
        assert_eq!(
            resolve_app_root(Some(exe_dir.path()), Some(local_app_data.path())).unwrap(),
            local_app_data.path().join("NexRelay")
        );
        fs::remove_dir(exe_dir.path().join("portable.txt")).unwrap();

        // When portable.txt is a file beside the executable, store data under ./data.
        fs::write(exe_dir.path().join("portable.txt"), "portable\n").unwrap();
        assert_eq!(
            resolve_app_root(Some(exe_dir.path()), Some(local_app_data.path())).unwrap(),
            exe_dir.path().join("data")
        );
        assert_eq!(
            resolve_app_root(Some(exe_dir.path()), None).unwrap(),
            exe_dir.path().join("data")
        );

        // Without portable.txt and without LOCALAPPDATA, resolution fails cleanly.
        assert!(resolve_app_root(None, None).is_err());
    }
}
