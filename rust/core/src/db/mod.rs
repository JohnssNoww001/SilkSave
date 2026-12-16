use std::sync::Mutex;
use rusqlite::{params, Connection, OptionalExtension};
use chrono::{DateTime, Utc};
use crate::models::*;

/// SQLite database for download history and vault entries.
pub struct Database {
    conn: Mutex<Connection>,
}

impl Database {
    /// Open (or create) the database at `path` and run migrations.
    pub fn new(path: &str) -> Result<Self> {
        let conn = Connection::open(path)?;
        let db = Self { conn: Mutex::new(conn) };
        db.run_migrations()?;
        Ok(db)
    }

    /// Create an in-memory database (useful for tests).
    #[allow(dead_code)]
    pub fn in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let db = Self { conn: Mutex::new(conn) };
        db.run_migrations()?;
        Ok(db)
    }

    fn run_migrations(&self) -> Result<()> {
        let conn = self.conn.lock().map_err(|e| SnapSaveError::Database(e.to_string()))?;
        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS downloads (
                id              TEXT PRIMARY KEY,
                url             TEXT NOT NULL,
                title           TEXT NOT NULL,
                platform        TEXT NOT NULL,
                media_type      TEXT NOT NULL,
                quality         TEXT NOT NULL,
                file_path       TEXT,
                file_size       INTEGER,
                downloaded_bytes INTEGER NOT NULL DEFAULT 0,
                status          TEXT NOT NULL DEFAULT 'Queued',
                thumbnail       TEXT,
                created_at      TEXT NOT NULL,
                completed_at    TEXT,
                is_vault        INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS vault_entries (
                id              TEXT PRIMARY KEY,
                original_name   TEXT NOT NULL,
                encrypted_path  TEXT NOT NULL,
                media_type      TEXT NOT NULL,
                file_size       INTEGER NOT NULL,
                thumbnail       TEXT,
                added_at        TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS transfer_queue (
                id              TEXT PRIMARY KEY,
                payload_json    TEXT NOT NULL,
                updated_at      TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS watchlist (
                id              TEXT PRIMARY KEY,
                url             TEXT NOT NULL UNIQUE,
                title           TEXT NOT NULL,
                quality         TEXT NOT NULL,
                is_audio        INTEGER NOT NULL DEFAULT 0,
                last_synced_at  TEXT,
                seen_urls_json  TEXT NOT NULL DEFAULT '[]',
                created_at      TEXT NOT NULL
            );
            "
        )?;
        Ok(())
    }

    // ── Download CRUD ──────────────────────────────────────────────

    pub fn insert_download(&self, record: &DownloadRecord) -> Result<()> {
        let conn = self.conn.lock().map_err(|e| SnapSaveError::Database(e.to_string()))?;
        conn.execute(
            "INSERT INTO downloads
                (id, url, title, platform, media_type, quality, file_path,
                 file_size, downloaded_bytes, status, thumbnail, created_at,
                 completed_at, is_vault)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
            params![
                record.id,
                record.url,
                record.title,
                platform_to_str(record.platform),
                media_type_to_str(record.media_type),
                record.quality,
                record.file_path,
                record.file_size.map(|s| s as i64),
                record.downloaded_bytes as i64,
                status_to_str(record.status),
                record.thumbnail,
                record.created_at.to_rfc3339(),
                record.completed_at.map(|d| d.to_rfc3339()),
                record.is_vault as i32,
            ],
        )?;
        Ok(())
    }

    pub fn update_download_status(
        &self,
        id: &str,
        status: DownloadStatus,
        completed_at: Option<DateTime<Utc>>,
    ) -> Result<()> {
        let conn = self.conn.lock().map_err(|e| SnapSaveError::Database(e.to_string()))?;
        conn.execute(
            "UPDATE downloads SET status = ?1, completed_at = ?2 WHERE id = ?3",
            params![
                status_to_str(status),
                completed_at.map(|d| d.to_rfc3339()),
                id,
            ],
        )?;
        Ok(())
    }

    pub fn update_download_progress(
        &self,
        id: &str,
        downloaded_bytes: u64,
        file_size: Option<u64>,
    ) -> Result<()> {
        let conn = self.conn.lock().map_err(|e| SnapSaveError::Database(e.to_string()))?;
        conn.execute(
            "UPDATE downloads SET downloaded_bytes = ?1, file_size = ?2 WHERE id = ?3",
            params![downloaded_bytes as i64, file_size.map(|s| s as i64), id],
        )?;
        Ok(())
    }

    pub fn update_download_metadata(
        &self,
        id: &str,
        file_path: Option<&str>,
        thumbnail: Option<&str>,
        is_vault: bool,
    ) -> Result<()> {
        let conn = self.conn.lock().map_err(|e| SnapSaveError::Database(e.to_string()))?;
        conn.execute(
            "UPDATE downloads SET file_path = COALESCE(?1, file_path), thumbnail = COALESCE(?2, thumbnail), is_vault = ?3 WHERE id = ?4",
            params![file_path, thumbnail, is_vault as i32, id],
        )?;
        Ok(())
    }

    pub fn find_completed_by_url(&self, url: &str) -> Result<Option<DownloadRecord>> {
        let conn = self.conn.lock().map_err(|e| SnapSaveError::Database(e.to_string()))?;
        let record = conn
            .query_row(
                "SELECT id, url, title, platform, media_type, quality, file_path,
                        file_size, downloaded_bytes, status, thumbnail, created_at,
                        completed_at, is_vault
                 FROM downloads
                 WHERE url = ?1 AND status = 'Completed'
                 ORDER BY completed_at DESC
                 LIMIT 1",
                params![url],
                |row| row_to_download_record(row),
            )
            .optional()?;
        Ok(record)
    }

    pub fn clear_downloads(&self) -> Result<()> {
        let conn = self.conn.lock().map_err(|e| SnapSaveError::Database(e.to_string()))?;
        conn.execute("DELETE FROM downloads", [])?;
        Ok(())
    }

    pub fn mark_vaulted_by_file_path(&self, old_path: &str, vault_path: &str) -> Result<usize> {
        let conn = self.conn.lock().map_err(|e| SnapSaveError::Database(e.to_string()))?;
        let n = conn.execute(
            "UPDATE downloads SET is_vault = 1, file_path = ?2 WHERE LOWER(file_path) = LOWER(?1)",
            params![old_path, vault_path],
        )?;
        Ok(n)
    }

    pub fn get_download(&self, id: &str) -> Result<Option<DownloadRecord>> {
        let conn = self.conn.lock().map_err(|e| SnapSaveError::Database(e.to_string()))?;
        let record = conn
            .query_row(
                "SELECT id, url, title, platform, media_type, quality, file_path,
                        file_size, downloaded_bytes, status, thumbnail, created_at,
                        completed_at, is_vault
                 FROM downloads WHERE id = ?1",
                params![id],
                |row| row_to_download_record(row),
            )
            .optional()?;
        Ok(record)
    }

    pub fn list_downloads(
        &self,
        filter: Option<MediaType>,
    ) -> Result<Vec<DownloadRecord>> {
        let conn = self.conn.lock().map_err(|e| SnapSaveError::Database(e.to_string()))?;
        let mut records = Vec::new();

        match filter {
            Some(mt) => {
                let mut stmt = conn.prepare(
                    "SELECT id, url, title, platform, media_type, quality, file_path,
                            file_size, downloaded_bytes, status, thumbnail, created_at,
                            completed_at, is_vault
                     FROM downloads WHERE media_type = ?1
                     ORDER BY created_at DESC",
                )?;
                let rows = stmt.query_map(params![media_type_to_str(mt)], |row| {
                    row_to_download_record(row)
                })?;
                for row in rows {
                    records.push(row?);
                }
            }
            None => {
                let mut stmt = conn.prepare(
                    "SELECT id, url, title, platform, media_type, quality, file_path,
                            file_size, downloaded_bytes, status, thumbnail, created_at,
                            completed_at, is_vault
                     FROM downloads
                     ORDER BY created_at DESC",
                )?;
                let rows =
                    stmt.query_map([], |row| row_to_download_record(row))?;
                for row in rows {
                    records.push(row?);
                }
            }
        }

        Ok(records)
    }

    pub fn delete_download(&self, id: &str) -> Result<()> {
        let conn = self.conn.lock().map_err(|e| SnapSaveError::Database(e.to_string()))?;
        conn.execute("DELETE FROM downloads WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Mark rows left mid-flight by a previous run as failed.
    ///
    /// Without this, a crash or a killed process leaves history entries stuck on
    /// "Downloading" forever, which then confuses duplicate detection and retry.
    pub fn reconcile_interrupted(&self) -> Result<usize> {
        let conn = self.conn.lock().map_err(|e| SnapSaveError::Database(e.to_string()))?;
        let n = conn.execute(
            "UPDATE downloads SET status = 'Failed' WHERE status IN ('Queued', 'Downloading')",
            [],
        )?;
        Ok(n)
    }

    // ── Vault CRUD ─────────────────────────────────────────────────

    pub fn insert_vault_entry(&self, entry: &VaultEntry) -> Result<()> {
        let conn = self.conn.lock().map_err(|e| SnapSaveError::Database(e.to_string()))?;
        conn.execute(
            "INSERT INTO vault_entries
                (id, original_name, encrypted_path, media_type, file_size,
                 thumbnail, added_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![
                entry.id,
                entry.original_name,
                entry.encrypted_path,
                media_type_to_str(entry.media_type),
                entry.file_size as i64,
                entry.thumbnail,
                entry.added_at.to_rfc3339(),
            ],
        )?;
        Ok(())
    }

    pub fn list_vault_entries(&self) -> Result<Vec<VaultEntry>> {
        let conn = self.conn.lock().map_err(|e| SnapSaveError::Database(e.to_string()))?;
        let mut stmt = conn.prepare(
            "SELECT id, original_name, encrypted_path, media_type, file_size,
                    thumbnail, added_at
             FROM vault_entries ORDER BY added_at DESC",
        )?;
        let rows = stmt.query_map([], |row| row_to_vault_entry(row))?;
        let mut entries = Vec::new();
        for row in rows {
            entries.push(row?);
        }
        Ok(entries)
    }

    pub fn get_vault_entry(&self, id: &str) -> Result<Option<VaultEntry>> {
        let conn = self.conn.lock().map_err(|e| SnapSaveError::Database(e.to_string()))?;
        let entry = conn
            .query_row(
                "SELECT id, original_name, encrypted_path, media_type, file_size,
                        thumbnail, added_at
                 FROM vault_entries WHERE id = ?1",
                params![id],
                |row| row_to_vault_entry(row),
            )
            .optional()?;
        Ok(entry)
    }

    pub fn delete_vault_entry(&self, id: &str) -> Result<()> {
        let conn = self.conn.lock().map_err(|e| SnapSaveError::Database(e.to_string()))?;
        conn.execute("DELETE FROM vault_entries WHERE id = ?1", params![id])?;
        Ok(())
    }
}

// ── Row mappers ────────────────────────────────────────────────────

fn row_to_download_record(row: &rusqlite::Row) -> rusqlite::Result<DownloadRecord> {
    let platform_str: String = row.get(3)?;
    let media_type_str: String = row.get(4)?;
    let status_str: String = row.get(9)?;
    let created_str: String = row.get(11)?;
    let completed_str: Option<String> = row.get(12)?;

    let created_at = DateTime::parse_from_rfc3339(&created_str)
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now());

    let completed_at = completed_str.and_then(|s| {
        DateTime::parse_from_rfc3339(&s)
            .map(|d| d.with_timezone(&Utc))
            .ok()
    });

    let is_vault_int: i32 = row.get(13)?;

    Ok(DownloadRecord {
        id: row.get(0)?,
        url: row.get(1)?,
        title: row.get(2)?,
        platform: str_to_platform(&platform_str),
        media_type: str_to_media_type(&media_type_str),
        quality: row.get(5)?,
        file_path: row.get(6)?,
        file_size: row.get::<_, Option<i64>>(7)?.map(|s| s as u64),
        downloaded_bytes: row.get::<_, i64>(8)? as u64,
        status: str_to_status(&status_str),
        thumbnail: row.get(10)?,
        created_at,
        completed_at,
        is_vault: is_vault_int != 0,
    })
}

fn row_to_vault_entry(row: &rusqlite::Row) -> rusqlite::Result<VaultEntry> {
    let media_type_str: String = row.get(3)?;
    let added_str: String = row.get(6)?;

    let added_at = DateTime::parse_from_rfc3339(&added_str)
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now());

    Ok(VaultEntry {
        id: row.get(0)?,
        original_name: row.get(1)?,
        encrypted_path: row.get(2)?,
        media_type: str_to_media_type(&media_type_str),
        file_size: row.get::<_, i64>(4)? as u64,
        thumbnail: row.get(5)?,
        added_at,
    })
}

// ── Enum ↔ string helpers ──────────────────────────────────────────

fn platform_to_str(p: Platform) -> &'static str {
    match p {
        Platform::TikTok => "TikTok",
        Platform::Instagram => "Instagram",
        Platform::Facebook => "Facebook",
        Platform::Twitter => "Twitter",
        Platform::Pinterest => "Pinterest",
        Platform::Reddit => "Reddit",
        Platform::YouTube => "YouTube",
        Platform::Snapchat => "Snapchat",
        Platform::Likee => "Likee",
        Platform::Unknown => "Unknown",
    }
}

fn str_to_platform(s: &str) -> Platform {
    match s {
        "TikTok" => Platform::TikTok,
        "Instagram" => Platform::Instagram,
        "Facebook" => Platform::Facebook,
        "Twitter" => Platform::Twitter,
        "Pinterest" => Platform::Pinterest,
        "Reddit" => Platform::Reddit,
        "YouTube" => Platform::YouTube,
        "Snapchat" => Platform::Snapchat,
        "Likee" => Platform::Likee,
        _ => Platform::Unknown,
    }
}

fn media_type_to_str(m: MediaType) -> &'static str {
    match m {
        MediaType::Video => "Video",
        MediaType::Audio => "Audio",
        MediaType::Photo => "Photo",
    }
}

fn str_to_media_type(s: &str) -> MediaType {
    match s {
        "Audio" => MediaType::Audio,
        "Photo" => MediaType::Photo,
        _ => MediaType::Video,
    }
}

fn status_to_str(s: DownloadStatus) -> &'static str {
    match s {
        DownloadStatus::Queued => "Queued",
        DownloadStatus::Downloading => "Downloading",
        DownloadStatus::Paused => "Paused",
        DownloadStatus::Completed => "Completed",
        DownloadStatus::Failed => "Failed",
        DownloadStatus::Cancelled => "Cancelled",
    }
}

fn str_to_status(s: &str) -> DownloadStatus {
    match s {
        "Downloading" => DownloadStatus::Downloading,
        "Paused" => DownloadStatus::Paused,
        "Completed" => DownloadStatus::Completed,
        "Failed" => DownloadStatus::Failed,
        "Cancelled" => DownloadStatus::Cancelled,
        _ => DownloadStatus::Queued,
    }
}

/// Persistent watchlist subscription for channels/playlists.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct WatchlistEntry {
    pub id: String,
    pub url: String,
    pub title: String,
    pub quality: String,
    pub is_audio: bool,
    pub last_synced_at: Option<String>,
    pub seen_urls: Vec<String>,
    pub created_at: String,
}

impl Database {
    // ── Persistent Transfer Queue ──────────────────────────────────

    pub fn upsert_queue_item(&self, id: &str, payload_json: &str) -> Result<()> {
        let conn = self.conn.lock().map_err(|e| SnapSaveError::Database(e.to_string()))?;
        conn.execute(
            "INSERT INTO transfer_queue (id, payload_json, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET payload_json = excluded.payload_json, updated_at = excluded.updated_at",
            params![id, payload_json, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn remove_queue_item(&self, id: &str) -> Result<()> {
        let conn = self.conn.lock().map_err(|e| SnapSaveError::Database(e.to_string()))?;
        conn.execute("DELETE FROM transfer_queue WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn clear_queue_items(&self) -> Result<()> {
        let conn = self.conn.lock().map_err(|e| SnapSaveError::Database(e.to_string()))?;
        conn.execute("DELETE FROM transfer_queue", [])?;
        Ok(())
    }

    pub fn list_queue_items(&self) -> Result<Vec<(String, String)>> {
        let conn = self.conn.lock().map_err(|e| SnapSaveError::Database(e.to_string()))?;
        let mut stmt = conn.prepare("SELECT id, payload_json FROM transfer_queue ORDER BY updated_at ASC")?;
        let rows = stmt
            .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    // ── Channel / Playlist Watchlist ───────────────────────────────

    pub fn upsert_watchlist(&self, entry: &WatchlistEntry) -> Result<()> {
        let conn = self.conn.lock().map_err(|e| SnapSaveError::Database(e.to_string()))?;
        let seen_json = serde_json::to_string(&entry.seen_urls).unwrap_or_else(|_| "[]".into());
        conn.execute(
            "INSERT INTO watchlist (id, url, title, quality, is_audio, last_synced_at, seen_urls_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(url) DO UPDATE SET
               title = excluded.title,
               quality = excluded.quality,
               is_audio = excluded.is_audio,
               last_synced_at = excluded.last_synced_at,
               seen_urls_json = excluded.seen_urls_json",
            params![
                entry.id,
                entry.url,
                entry.title,
                entry.quality,
                entry.is_audio as i32,
                entry.last_synced_at,
                seen_json,
                entry.created_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_watchlist(&self) -> Result<Vec<WatchlistEntry>> {
        let conn = self.conn.lock().map_err(|e| SnapSaveError::Database(e.to_string()))?;
        let mut stmt = conn.prepare(
            "SELECT id, url, title, quality, is_audio, last_synced_at, seen_urls_json, created_at
             FROM watchlist ORDER BY created_at DESC",
        )?;
        let rows = stmt
            .query_map([], |row| {
                let seen_json: String = row.get(6)?;
                let seen_urls: Vec<String> = serde_json::from_str(&seen_json).unwrap_or_default();
                Ok(WatchlistEntry {
                    id: row.get(0)?,
                    url: row.get(1)?,
                    title: row.get(2)?,
                    quality: row.get(3)?,
                    is_audio: row.get::<_, i32>(4)? != 0,
                    last_synced_at: row.get(5)?,
                    seen_urls,
                    created_at: row.get(7)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn delete_watchlist(&self, id: &str) -> Result<()> {
        let conn = self.conn.lock().map_err(|e| SnapSaveError::Database(e.to_string()))?;
        conn.execute("DELETE FROM watchlist WHERE id = ?1", params![id])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_queue_and_watchlist_roundtrip() {
        let db = Database::in_memory().unwrap();
        db.upsert_queue_item("t1", r#"{"url":"https://example.com"}"#).unwrap();
        let q = db.list_queue_items().unwrap();
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].0, "t1");
        db.remove_queue_item("t1").unwrap();
        assert!(db.list_queue_items().unwrap().is_empty());

        let w = WatchlistEntry {
            id: "w1".into(),
            url: "https://youtube.com/@test".into(),
            title: "Test Channel".into(),
            quality: "1080p".into(),
            is_audio: false,
            last_synced_at: None,
            seen_urls: vec!["https://youtube.com/watch?v=1".into()],
            created_at: Utc::now().to_rfc3339(),
        };
        db.upsert_watchlist(&w).unwrap();
        let list = db.list_watchlist().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].seen_urls.len(), 1);
        db.delete_watchlist("w1").unwrap();
        assert!(db.list_watchlist().unwrap().is_empty());
    }
}
