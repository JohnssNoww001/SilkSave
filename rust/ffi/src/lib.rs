// SnapSave FFI — UniFFI proc-macro bindings exposing Rust core to Kotlin/Android

use std::path::{Path, PathBuf};
use std::sync::Arc;

use snapsave_core::db::Database;
use snapsave_core::download::{DownloadEngine, ProgressCallback};
use snapsave_core::extractors::ExtractorRegistry;
use snapsave_core::link::detect_platform;
use snapsave_core::models::{
    DownloadProgress, DownloadRecord, DownloadStatus, MediaFormat, MediaInfo, MediaType, Platform,
    SnapSaveError, VaultEntry,
};
use snapsave_core::vault::VaultManager;

uniffi::setup_scaffolding!();

// ---------------------------------------------------------------------------
// UniFFI-compatible type wrappers
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiPlatform {
    TikTok,
    Instagram,
    Facebook,
    Twitter,
    Pinterest,
    Reddit,
    YouTube,
    Snapchat,
    Likee,
    Unknown,
}

impl From<Platform> for FfiPlatform {
    fn from(p: Platform) -> Self {
        match p {
            Platform::TikTok => Self::TikTok,
            Platform::Instagram => Self::Instagram,
            Platform::Facebook => Self::Facebook,
            Platform::Twitter => Self::Twitter,
            Platform::Pinterest => Self::Pinterest,
            Platform::Reddit => Self::Reddit,
            Platform::YouTube => Self::YouTube,
            Platform::Snapchat => Self::Snapchat,
            Platform::Likee => Self::Likee,
            Platform::Unknown => Self::Unknown,
        }
    }
}

impl From<FfiPlatform> for Platform {
    fn from(p: FfiPlatform) -> Self {
        match p {
            FfiPlatform::TikTok => Self::TikTok,
            FfiPlatform::Instagram => Self::Instagram,
            FfiPlatform::Facebook => Self::Facebook,
            FfiPlatform::Twitter => Self::Twitter,
            FfiPlatform::Pinterest => Self::Pinterest,
            FfiPlatform::Reddit => Self::Reddit,
            FfiPlatform::YouTube => Self::YouTube,
            FfiPlatform::Snapchat => Self::Snapchat,
            FfiPlatform::Likee => Self::Likee,
            FfiPlatform::Unknown => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiMediaType {
    Video,
    Audio,
    Photo,
}

impl From<MediaType> for FfiMediaType {
    fn from(t: MediaType) -> Self {
        match t {
            MediaType::Video => Self::Video,
            MediaType::Audio => Self::Audio,
            MediaType::Photo => Self::Photo,
        }
    }
}

impl From<FfiMediaType> for MediaType {
    fn from(t: FfiMediaType) -> Self {
        match t {
            FfiMediaType::Video => Self::Video,
            FfiMediaType::Audio => Self::Audio,
            FfiMediaType::Photo => Self::Photo,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiDownloadStatus {
    Queued,
    Downloading,
    Paused,
    Completed,
    Failed,
    Cancelled,
}

impl From<DownloadStatus> for FfiDownloadStatus {
    fn from(s: DownloadStatus) -> Self {
        match s {
            DownloadStatus::Queued => Self::Queued,
            DownloadStatus::Downloading => Self::Downloading,
            DownloadStatus::Paused => Self::Paused,
            DownloadStatus::Completed => Self::Completed,
            DownloadStatus::Failed => Self::Failed,
            DownloadStatus::Cancelled => Self::Cancelled,
        }
    }
}

impl From<FfiDownloadStatus> for DownloadStatus {
    fn from(s: FfiDownloadStatus) -> Self {
        match s {
            FfiDownloadStatus::Queued => Self::Queued,
            FfiDownloadStatus::Downloading => Self::Downloading,
            FfiDownloadStatus::Paused => Self::Paused,
            FfiDownloadStatus::Completed => Self::Completed,
            FfiDownloadStatus::Failed => Self::Failed,
            FfiDownloadStatus::Cancelled => Self::Cancelled,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiMediaFormat {
    pub format_id: String,
    pub url: String,
    pub quality: String,
    pub media_type: FfiMediaType,
    pub file_ext: String,
    pub file_size: Option<u64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub bitrate: Option<u32>,
}

impl From<MediaFormat> for FfiMediaFormat {
    fn from(f: MediaFormat) -> Self {
        Self {
            format_id: f.format_id,
            url: f.url,
            quality: f.quality,
            media_type: f.media_type.into(),
            file_ext: f.file_ext,
            file_size: f.file_size,
            width: f.width,
            height: f.height,
            bitrate: f.bitrate,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiMediaInfo {
    pub platform: FfiPlatform,
    pub original_url: String,
    pub title: String,
    pub thumbnail: Option<String>,
    pub author: Option<String>,
    pub duration: Option<u64>,
    pub formats: Vec<FfiMediaFormat>,
}

impl From<MediaInfo> for FfiMediaInfo {
    fn from(m: MediaInfo) -> Self {
        Self {
            platform: m.platform.into(),
            original_url: m.original_url,
            title: m.title,
            thumbnail: m.thumbnail,
            author: m.author,
            duration: m.duration,
            formats: m.formats.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiDownloadRecord {
    pub id: String,
    pub url: String,
    pub title: String,
    pub platform: FfiPlatform,
    pub media_type: FfiMediaType,
    pub quality: String,
    pub file_path: Option<String>,
    pub file_size: Option<u64>,
    pub downloaded_bytes: u64,
    pub status: FfiDownloadStatus,
    pub thumbnail: Option<String>,
    pub created_at: String,
    pub completed_at: Option<String>,
    pub is_vault: bool,
}

impl From<DownloadRecord> for FfiDownloadRecord {
    fn from(r: DownloadRecord) -> Self {
        Self {
            id: r.id,
            url: r.url,
            title: r.title,
            platform: r.platform.into(),
            media_type: r.media_type.into(),
            quality: r.quality,
            file_path: r.file_path,
            file_size: r.file_size,
            downloaded_bytes: r.downloaded_bytes,
            status: r.status.into(),
            thumbnail: r.thumbnail,
            created_at: r.created_at.to_rfc3339(),
            completed_at: r.completed_at.map(|d| d.to_rfc3339()),
            is_vault: r.is_vault,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiDownloadProgress {
    pub download_id: String,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub speed_bps: u64,
    pub status: FfiDownloadStatus,
}

impl From<DownloadProgress> for FfiDownloadProgress {
    fn from(p: DownloadProgress) -> Self {
        Self {
            download_id: p.download_id,
            downloaded_bytes: p.downloaded_bytes,
            total_bytes: p.total_bytes,
            speed_bps: p.speed_bps,
            status: p.status.into(),
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiVaultEntry {
    pub id: String,
    pub original_name: String,
    pub encrypted_path: String,
    pub media_type: FfiMediaType,
    pub file_size: u64,
    pub thumbnail: Option<String>,
    pub added_at: String,
}

impl From<VaultEntry> for FfiVaultEntry {
    fn from(v: VaultEntry) -> Self {
        Self {
            id: v.id,
            original_name: v.original_name,
            encrypted_path: v.encrypted_path,
            media_type: v.media_type.into(),
            file_size: v.file_size,
            thumbnail: v.thumbnail,
            added_at: v.added_at.to_rfc3339(),
        }
    }
}

// ---------------------------------------------------------------------------
// Error type exposed to Kotlin
// ---------------------------------------------------------------------------

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum FfiSnapSaveError {
    #[error("Unsupported link: {msg}")]
    UnsupportedLink { msg: String },
    #[error("Extraction failed: {msg}")]
    ExtractionFailed { msg: String },
    #[error("Network error: {msg}")]
    Network { msg: String },
    #[error("Download error: {msg}")]
    Download { msg: String },
    #[error("Database error: {msg}")]
    Database { msg: String },
    #[error("Vault error: {msg}")]
    Vault { msg: String },
    #[error("IO error: {msg}")]
    Io { msg: String },
    #[error("Content is private or unavailable: {msg}")]
    ContentUnavailable { msg: String },
    #[error("Rate limited, try again later: {msg}")]
    RateLimited { msg: String },
}

impl From<SnapSaveError> for FfiSnapSaveError {
    fn from(e: SnapSaveError) -> Self {
        match e {
            SnapSaveError::UnsupportedLink(m) => Self::UnsupportedLink { msg: m },
            SnapSaveError::ExtractionFailed(m) => Self::ExtractionFailed { msg: m },
            SnapSaveError::Network(m) => Self::Network { msg: m },
            SnapSaveError::Download(m) => Self::Download { msg: m },
            SnapSaveError::Database(m) => Self::Database { msg: m },
            SnapSaveError::Vault(m) => Self::Vault { msg: m },
            SnapSaveError::Io(m) => Self::Io { msg: m },
            SnapSaveError::ContentUnavailable => Self::ContentUnavailable {
                msg: "Content is private or unavailable".into(),
            },
            SnapSaveError::RateLimited => Self::RateLimited {
                msg: "Rate limited, try again later".into(),
            },
        }
    }
}

// ---------------------------------------------------------------------------
// Callback interface for UI progress
// ---------------------------------------------------------------------------

#[uniffi::export(callback_interface)]
pub trait FfiDownloadProgressListener: Send + Sync {
    fn on_progress(&self, progress: FfiDownloadProgress);
}

// ---------------------------------------------------------------------------
// SnapSaveEngine
// ---------------------------------------------------------------------------

#[derive(uniffi::Object)]
pub struct SnapSaveEngine {
    runtime: tokio::runtime::Runtime,
    db: Arc<Database>,
    download_engine: Arc<DownloadEngine>,
    vault_manager: Arc<VaultManager>,
    vault_dir: PathBuf,
    extractors: ExtractorRegistry,
    http_client: reqwest::Client,
    listener: Arc<std::sync::RwLock<Option<Box<dyn FfiDownloadProgressListener>>>>,
}

#[uniffi::export]
impl SnapSaveEngine {
    #[uniffi::constructor]
    pub fn new(
        db_path: String,
        vault_dir: String,
        vault_key: Vec<u8>,
    ) -> std::result::Result<Arc<Self>, FfiSnapSaveError> {
        let _ = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::DEBUG)
            .try_init();

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .worker_threads(4)
            .thread_name("snapsave-rt")
            .build()
            .map_err(|e| FfiSnapSaveError::Io {
                msg: format!("Failed to create tokio runtime: {e}"),
            })?;

        let db = Arc::new(Database::new(&db_path).map_err(FfiSnapSaveError::from)?);
        let download_engine = Arc::new(DownloadEngine::new());

        let key: [u8; 32] = vault_key.try_into().map_err(|_| FfiSnapSaveError::Vault {
            msg: "Vault key must be exactly 32 bytes".into(),
        })?;
        let vault_manager = Arc::new(VaultManager::new(key, Arc::clone(&db)));

        let http_client = reqwest::Client::builder()
            .user_agent("Mozilla/5.0 (Linux; Android 14; Pixel 8 Pro) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Mobile Safari/537.36")
            .cookie_store(true)
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .map_err(|e| FfiSnapSaveError::Network {
                msg: format!("Failed to build HTTP client: {e}"),
            })?;

        Ok(Arc::new(Self {
            runtime,
            db,
            download_engine,
            vault_manager,
            vault_dir: PathBuf::from(vault_dir),
            extractors: ExtractorRegistry::new(),
            http_client,
            listener: Arc::new(std::sync::RwLock::new(None)),
        }))
    }

    pub fn set_progress_listener(&self, listener: Box<dyn FfiDownloadProgressListener>) {
        if let Ok(mut lock) = self.listener.write() {
            *lock = Some(listener);
        }
    }

    pub fn fetch_info(&self, url: String) -> std::result::Result<FfiMediaInfo, FfiSnapSaveError> {
        let info = self
            .runtime
            .block_on(self.extractors.extract(&self.http_client, &url))
            .map_err(FfiSnapSaveError::from)?;
        Ok(info.into())
    }

    pub fn detect_platform(&self, url: String) -> FfiPlatform {
        let (platform, _) = detect_platform(&url);
        platform.into()
    }

    pub fn start_download(
        &self,
        url: String,
        output_path: String,
    ) -> std::result::Result<String, FfiSnapSaveError> {
        let db = Arc::clone(&self.db);
        let listener = Arc::clone(&self.listener);

        let progress_cb: ProgressCallback = Arc::new(move |progress: DownloadProgress| {
            let _ = db.update_download_progress(&progress.download_id, progress.downloaded_bytes, progress.total_bytes);
            if progress.status == DownloadStatus::Completed || progress.status == DownloadStatus::Failed {
                let _ = db.update_download_status(&progress.download_id, progress.status, Some(chrono::Utc::now()));
            }

            if let Ok(guard) = listener.read() {
                if let Some(l) = guard.as_ref() {
                    l.on_progress(progress.into());
                }
            }
        });

        let out = PathBuf::from(output_path);
        let id = self
            .runtime
            .block_on(self.download_engine.start_download(url, None, out, progress_cb))
            .map_err(FfiSnapSaveError::from)?;
        Ok(id)
    }

    /// Start a download and record it in history so the Status/Downloads screens can
    /// show it.
    ///
    /// The engine mints the id, so the row is inserted *after* the transfer is queued;
    /// progress updates that arrive before the insert are harmless no-ops.
    pub fn start_download_tracked(
        &self,
        url: String,
        output_path: String,
        title: String,
        quality: String,
        is_audio: bool,
    ) -> std::result::Result<String, FfiSnapSaveError> {
        let id = self.start_download(url.clone(), output_path.clone())?;

        let (platform, cleaned_url) = detect_platform(&url);
        let record = DownloadRecord {
            id: id.clone(),
            url: cleaned_url,
            title,
            platform,
            media_type: if is_audio { MediaType::Audio } else { MediaType::Video },
            quality,
            file_path: Some(output_path),
            file_size: None,
            downloaded_bytes: 0,
            status: DownloadStatus::Queued,
            thumbnail: None,
            created_at: chrono::Utc::now(),
            completed_at: None,
            is_vault: false,
        };
        self.db.insert_download(&record).map_err(FfiSnapSaveError::from)?;

        Ok(id)
    }

    pub fn pause_download(&self, id: String) -> std::result::Result<(), FfiSnapSaveError> {
        self.runtime
            .block_on(self.download_engine.pause_download(&id))
            .map_err(FfiSnapSaveError::from)
    }

    pub fn resume_download(&self, id: String) -> std::result::Result<(), FfiSnapSaveError> {
        let db = Arc::clone(&self.db);
        let listener = Arc::clone(&self.listener);

        let progress_cb: ProgressCallback = Arc::new(move |progress: DownloadProgress| {
            let _ = db.update_download_progress(&progress.download_id, progress.downloaded_bytes, progress.total_bytes);
            if progress.status == DownloadStatus::Completed || progress.status == DownloadStatus::Failed {
                let _ = db.update_download_status(&progress.download_id, progress.status, Some(chrono::Utc::now()));
            }

            if let Ok(guard) = listener.read() {
                if let Some(l) = guard.as_ref() {
                    l.on_progress(progress.into());
                }
            }
        });

        self.runtime
            .block_on(self.download_engine.resume_download(&id, progress_cb))
            .map_err(FfiSnapSaveError::from)
    }

    pub fn cancel_download(&self, id: String) -> std::result::Result<(), FfiSnapSaveError> {
        self.runtime
            .block_on(self.download_engine.cancel_download(&id))
            .map_err(FfiSnapSaveError::from)
    }

    pub fn list_downloads(
        &self,
        filter: Option<FfiMediaType>,
    ) -> std::result::Result<Vec<FfiDownloadRecord>, FfiSnapSaveError> {
        let core_filter = filter.map(MediaType::from);
        let records = self
            .db
            .list_downloads(core_filter)
            .map_err(FfiSnapSaveError::from)?;
        Ok(records.into_iter().map(Into::into).collect())
    }

    pub fn delete_download(&self, id: String) -> std::result::Result<(), FfiSnapSaveError> {
        self.db
            .delete_download(&id)
            .map_err(FfiSnapSaveError::from)
    }

    pub fn vault_add(
        &self,
        source_path: String,
        media_type: FfiMediaType,
    ) -> std::result::Result<FfiVaultEntry, FfiSnapSaveError> {
        let src = Path::new(&source_path);
        let entry = self
            .vault_manager
            .encrypt_file(src, &self.vault_dir, media_type.into(), None)
            .map_err(FfiSnapSaveError::from)?;
        Ok(entry.into())
    }

    pub fn vault_decrypt(
        &self,
        entry_id: String,
        output_path: String,
    ) -> std::result::Result<(), FfiSnapSaveError> {
        let entry = self
            .db
            .get_vault_entry(&entry_id)
            .map_err(FfiSnapSaveError::from)?
            .ok_or_else(|| FfiSnapSaveError::Vault {
                msg: format!("Vault entry not found: {entry_id}"),
            })?;
        let out = Path::new(&output_path);
        self.vault_manager
            .decrypt_file(&entry, out)
            .map_err(FfiSnapSaveError::from)
    }

    pub fn vault_list(&self) -> std::result::Result<Vec<FfiVaultEntry>, FfiSnapSaveError> {
        let entries = self
            .vault_manager
            .list_entries()
            .map_err(FfiSnapSaveError::from)?;
        Ok(entries.into_iter().map(Into::into).collect())
    }

    pub fn vault_delete(&self, entry_id: String) -> std::result::Result<(), FfiSnapSaveError> {
        self.vault_manager
            .delete_entry(&entry_id)
            .map_err(FfiSnapSaveError::from)
    }
}
