// SnapSave FFI — UniFFI proc-macro bindings exposing Rust core to Kotlin/Android

use std::path::{Path, PathBuf};
use std::sync::Arc;

use snapsave_core::db::Database;
use snapsave_core::download::{DownloadEngine, DownloadNetworkOptions, ProgressCallback};
use snapsave_core::extractors::youtube::{extract_innertube_playlist, is_youtube_url};
use snapsave_core::extractors::ExtractorRegistry;
use snapsave_core::link::detect_platform;
use snapsave_core::models::{
    DownloadProgress, DownloadRecord, DownloadStatus, MediaFormat, MediaInfo, MediaType, Platform,
    PlaylistEntry, PlaylistInfo, SnapSaveError, VaultEntry,
};
use snapsave_core::vault::{random_bytes, VaultManager};
use snapsave_core::vault_security::{
    self, UnlockVaultResult, VaultAddOutcome, VaultStatusPayload,
};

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
    pub needs_mux: bool,
    pub audio_url: Option<String>,
}

impl From<MediaFormat> for FfiMediaFormat {
    fn from(f: MediaFormat) -> Self {
        if let Some(rest) = f.format_id.strip_prefix("yt-mux|") {
            let mut parts = rest.splitn(2, '|');
            let clean_id = parts.next().unwrap_or(&f.format_id).to_string();
            let audio_url = parts.next().map(|s| s.to_string()).filter(|s| !s.is_empty());
            let needs_mux = audio_url.is_some();
            return Self {
                format_id: clean_id,
                url: f.url,
                quality: f.quality,
                media_type: f.media_type.into(),
                file_ext: f.file_ext,
                file_size: f.file_size,
                width: f.width,
                height: f.height,
                bitrate: f.bitrate,
                needs_mux,
                audio_url,
            };
        }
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
            needs_mux: false,
            audio_url: None,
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
pub struct FfiPlaylistEntry {
    pub index: u32,
    pub id: String,
    pub title: String,
    pub url: String,
    pub duration: Option<u64>,
    pub thumbnail: Option<String>,
    pub uploader: Option<String>,
}

impl From<PlaylistEntry> for FfiPlaylistEntry {
    fn from(e: PlaylistEntry) -> Self {
        Self {
            index: e.index as u32,
            id: e.id,
            title: e.title,
            url: e.url,
            duration: e.duration,
            thumbnail: e.thumbnail,
            uploader: e.uploader,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiPlaylistInfo {
    pub platform: FfiPlatform,
    pub title: String,
    pub uploader: Option<String>,
    pub url: String,
    pub entry_count: u32,
    pub entries: Vec<FfiPlaylistEntry>,
}

impl From<PlaylistInfo> for FfiPlaylistInfo {
    fn from(p: PlaylistInfo) -> Self {
        Self {
            platform: p.platform.into(),
            title: p.title,
            uploader: p.uploader,
            url: p.url,
            entry_count: p.entry_count as u32,
            entries: p.entries.into_iter().map(Into::into).collect(),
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

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiVaultStatus {
    pub initialized: bool,
    pub unlocked: bool,
    pub failed_attempts: u32,
    pub lockout_remaining_secs: i64,
}

impl From<VaultStatusPayload> for FfiVaultStatus {
    fn from(v: VaultStatusPayload) -> Self {
        Self {
            initialized: v.initialized,
            unlocked: v.unlocked,
            failed_attempts: v.failed_attempts,
            lockout_remaining_secs: v.lockout_remaining_secs,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiVaultUnlockResult {
    pub entries: Vec<FfiVaultEntry>,
    pub recovery_key: Option<String>,
    pub unlocked_key: Vec<u8>,
}

impl From<UnlockVaultResult> for FfiVaultUnlockResult {
    fn from(u: UnlockVaultResult) -> Self {
        Self {
            entries: u.entries.into_iter().map(Into::into).collect(),
            recovery_key: u.recovery_key,
            unlocked_key: u.unlocked_key,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiVaultAddOutcome {
    pub entry: FfiVaultEntry,
    pub shredded: bool,
    pub shred_note: Option<String>,
}

impl From<VaultAddOutcome> for FfiVaultAddOutcome {
    fn from(o: VaultAddOutcome) -> Self {
        Self {
            entry: o.entry.into(),
            shredded: o.shredded,
            shred_note: o.shred_note,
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
    app_dir: PathBuf,
    vault_dir: PathBuf,
    extractors: ExtractorRegistry,
    http_client: reqwest::Client,
    listener: Arc<std::sync::RwLock<Option<Box<dyn FfiDownloadProgressListener>>>>,
}

impl SnapSaveEngine {
    fn make_progress_cb(&self) -> ProgressCallback {
        let db = Arc::clone(&self.db);
        let listener = Arc::clone(&self.listener);
        Arc::new(move |progress: DownloadProgress| {
            let _ = db.update_download_progress(
                &progress.download_id,
                progress.downloaded_bytes,
                progress.total_bytes,
            );
            if progress.status == DownloadStatus::Completed
                || progress.status == DownloadStatus::Failed
                || progress.status == DownloadStatus::Cancelled
                || progress.status == DownloadStatus::Paused
            {
                let done_at = if progress.status == DownloadStatus::Completed
                    || progress.status == DownloadStatus::Failed
                    || progress.status == DownloadStatus::Cancelled
                {
                    Some(chrono::Utc::now())
                } else {
                    None
                };
                let _ = db.update_download_status(&progress.download_id, progress.status, done_at);
            }

            if let Ok(guard) = listener.read() {
                if let Some(l) = guard.as_ref() {
                    l.on_progress(progress.into());
                }
            }
        })
    }
}

#[uniffi::export]
impl SnapSaveEngine {
    /// Initialize the engine. `vault_dir` holds encrypted containers; its parent is used
    /// as `app_dir` for `vault.meta.json`. The vault starts locked until PIN/biometric unlock.
    #[uniffi::constructor]
    pub fn new(
        db_path: String,
        vault_dir: String,
        _vault_key: Vec<u8>,
    ) -> std::result::Result<Arc<Self>, FfiSnapSaveError> {
        let _ = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::WARN)
            .try_init();

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .worker_threads(3)
            .thread_name("silk-rt")
            .build()
            .map_err(|e| FfiSnapSaveError::Io {
                msg: format!("Failed to create tokio runtime: {e}"),
            })?;

        let db = Arc::new(Database::new(&db_path).map_err(FfiSnapSaveError::from)?);
        let _ = db.reconcile_interrupted();

        let download_engine = Arc::new(DownloadEngine::with_max_concurrent(2));
        let vault_manager = Arc::new(VaultManager::new_locked(Arc::clone(&db)));

        let vdir = PathBuf::from(&vault_dir);
        let app_dir = vdir
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| vdir.clone());

        let http_client = reqwest::Client::builder()
            .user_agent("Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Mobile Safari/537.36")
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
            app_dir,
            vault_dir: vdir,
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

    pub fn set_max_concurrent(&self, max_concurrent: u32) {
        self.runtime.block_on(
            self.download_engine
                .set_max_concurrent(max_concurrent as usize),
        );
    }

    pub fn fetch_info(&self, url: String) -> std::result::Result<FfiMediaInfo, FfiSnapSaveError> {
        let info = self
            .runtime
            .block_on(self.extractors.extract(&self.http_client, &url))
            .map_err(FfiSnapSaveError::from)?;
        Ok(info.into())
    }

    pub fn fetch_playlist(
        &self,
        url: String,
    ) -> std::result::Result<FfiPlaylistInfo, FfiSnapSaveError> {
        if !is_youtube_url(&url) {
            return Err(FfiSnapSaveError::UnsupportedLink {
                msg: "Playlists are currently supported for YouTube URLs".into(),
            });
        }
        let pl = self
            .runtime
            .block_on(extract_innertube_playlist(&self.http_client, &url))
            .map_err(FfiSnapSaveError::from)?;
        Ok(pl.into())
    }

    pub fn detect_platform(&self, url: String) -> FfiPlatform {
        let (platform, _) = detect_platform(&url);
        platform.into()
    }

    pub fn check_duplicate_url(
        &self,
        url: String,
    ) -> std::result::Result<Option<FfiDownloadRecord>, FfiSnapSaveError> {
        let (_, cleaned) = detect_platform(&url);
        let rec = self
            .db
            .find_completed_by_url(&cleaned)
            .map_err(FfiSnapSaveError::from)?;
        Ok(rec.map(Into::into))
    }

    pub fn start_download(
        &self,
        url: String,
        output_path: String,
    ) -> std::result::Result<String, FfiSnapSaveError> {
        let progress_cb = self.make_progress_cb();
        let out = PathBuf::from(output_path);
        let id = self
            .runtime
            .block_on(self.download_engine.start_download(url, None, out, progress_cb))
            .map_err(FfiSnapSaveError::from)?;
        Ok(id)
    }

    pub fn start_download_tracked(
        &self,
        url: String,
        output_path: String,
        title: String,
        quality: String,
        is_audio: bool,
    ) -> std::result::Result<String, FfiSnapSaveError> {
        self.start_download_ex(
            url.clone(),
            url,
            output_path,
            title,
            quality,
            is_audio,
            None,
            None,
            None,
            None,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn start_download_ex(
        &self,
        stream_url: String,
        original_url: String,
        output_path: String,
        title: String,
        quality: String,
        is_audio: bool,
        thumbnail: Option<String>,
        proxy_url: Option<String>,
        cookies_header: Option<String>,
        speed_limit_kbps: Option<u64>,
        max_retries: Option<u32>,
    ) -> std::result::Result<String, FfiSnapSaveError> {
        let opts = DownloadNetworkOptions {
            proxy_url: proxy_url.filter(|s| !s.trim().is_empty()),
            cookies_header: cookies_header.filter(|s| !s.trim().is_empty()),
            speed_limit_kbps: speed_limit_kbps.filter(|k| *k > 0),
            max_retries: max_retries.filter(|r| *r > 0),
            extra_headers: Default::default(),
        };
        let progress_cb = self.make_progress_cb();
        let out = PathBuf::from(&output_path);
        let id = self
            .runtime
            .block_on(
                self.download_engine
                    .start_download_with_options(stream_url, None, out, opts, progress_cb),
            )
            .map_err(FfiSnapSaveError::from)?;

        let (platform, cleaned_url) = detect_platform(&original_url);
        let record = DownloadRecord {
            id: id.clone(),
            url: cleaned_url,
            title,
            platform,
            media_type: if is_audio {
                MediaType::Audio
            } else {
                MediaType::Video
            },
            quality,
            file_path: Some(output_path),
            file_size: None,
            downloaded_bytes: 0,
            status: DownloadStatus::Queued,
            thumbnail,
            created_at: chrono::Utc::now(),
            completed_at: None,
            is_vault: false,
        };
        self.db
            .insert_download(&record)
            .map_err(FfiSnapSaveError::from)?;

        Ok(id)
    }

    pub fn update_download_metadata(
        &self,
        id: String,
        file_path: Option<String>,
        file_size: Option<u64>,
        thumbnail: Option<String>,
        is_vault: bool,
    ) -> std::result::Result<(), FfiSnapSaveError> {
        self.db
            .update_download_metadata(&id, file_path.as_deref(), thumbnail.as_deref(), is_vault)
            .map_err(FfiSnapSaveError::from)?;
        if let Some(sz) = file_size {
            let _ = self.db.update_download_progress(&id, sz, Some(sz));
        }
        Ok(())
    }

    pub fn pause_download(&self, id: String) -> std::result::Result<(), FfiSnapSaveError> {
        self.runtime
            .block_on(self.download_engine.pause_download(&id))
            .map_err(FfiSnapSaveError::from)
    }

    pub fn resume_download(&self, id: String) -> std::result::Result<(), FfiSnapSaveError> {
        let progress_cb = self.make_progress_cb();
        self.runtime
            .block_on(self.download_engine.resume_download(&id, progress_cb))
            .map_err(FfiSnapSaveError::from)
    }

    pub fn cancel_download(&self, id: String) -> std::result::Result<(), FfiSnapSaveError> {
        let _ = self.runtime.block_on(self.download_engine.cancel_download(&id));
        let _ = self.db.update_download_status(
            &id,
            DownloadStatus::Cancelled,
            Some(chrono::Utc::now()),
        );
        Ok(())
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
        let _ = self.runtime.block_on(self.download_engine.cancel_download(&id));
        self.db
            .delete_download(&id)
            .map_err(FfiSnapSaveError::from)
    }

    pub fn clear_downloads(&self) -> std::result::Result<(), FfiSnapSaveError> {
        self.db.clear_downloads().map_err(FfiSnapSaveError::from)
    }

    pub fn export_history_csv(&self) -> std::result::Result<String, FfiSnapSaveError> {
        let records = self.db.list_downloads(None).map_err(FfiSnapSaveError::from)?;
        let mut out = String::from("id,title,platform,media_type,quality,status,file_size,url,file_path,created_at,is_vault\n");
        let csv_esc = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
        for r in records {
            out.push_str(&format!(
                "{},{},{},{:?},{},{:?},{},{},{},{},{}\n",
                csv_esc(&r.id),
                csv_esc(&r.title),
                csv_esc(&r.platform.to_string()),
                r.media_type,
                csv_esc(&r.quality),
                r.status,
                r.file_size.unwrap_or(0),
                csv_esc(&r.url),
                csv_esc(r.file_path.as_deref().unwrap_or("")),
                csv_esc(&r.created_at.to_rfc3339()),
                r.is_vault
            ));
        }
        Ok(out)
    }

    pub fn export_history_json(&self) -> std::result::Result<String, FfiSnapSaveError> {
        let records = self.db.list_downloads(None).map_err(FfiSnapSaveError::from)?;
        serde_json::to_string_pretty(&records).map_err(|e| FfiSnapSaveError::Io { msg: e.to_string() })
    }

    // -----------------------------------------------------------------------
    // Vault PIN / Biometric / Shred / Backup
    // -----------------------------------------------------------------------

    pub fn vault_status(&self) -> FfiVaultStatus {
        vault_security::get_vault_status(&self.app_dir, &self.vault_manager).into()
    }

    pub fn vault_unlock_pin(
        &self,
        pin: String,
    ) -> std::result::Result<FfiVaultUnlockResult, FfiSnapSaveError> {
        let res = vault_security::unlock_with_pin(&self.app_dir, &self.vault_manager, &pin)
            .map_err(|msg| FfiSnapSaveError::Vault { msg })?;
        Ok(res.into())
    }

    /// Unlock the vault using a master key unwrapped by Android Keystore BiometricPrompt.
    pub fn vault_unlock_key(
        &self,
        master_key: Vec<u8>,
    ) -> std::result::Result<Vec<FfiVaultEntry>, FfiSnapSaveError> {
        if !vault_security::meta_path(&self.app_dir).exists() {
            return Err(FfiSnapSaveError::Vault {
                msg: "Set up your 6-digit Master PIN first.".into(),
            });
        }
        let key: [u8; 32] = master_key.try_into().map_err(|_| FfiSnapSaveError::Vault {
            msg: "Master key must be 32 bytes".into(),
        })?;
        self.vault_manager.unlock_with_key(key);
        let entries = self
            .vault_manager
            .list_entries()
            .map_err(FfiSnapSaveError::from)?;
        Ok(entries.into_iter().map(Into::into).collect())
    }

    pub fn vault_lock(&self) {
        self.vault_manager.lock();
    }

    pub fn vault_change_pin(
        &self,
        old_pin: String,
        new_pin: String,
    ) -> std::result::Result<(), FfiSnapSaveError> {
        vault_security::change_pin(&self.app_dir, &old_pin, &new_pin)
            .map_err(|msg| FfiSnapSaveError::Vault { msg })
    }

    pub fn vault_recover(
        &self,
        recovery_key: String,
        new_pin: String,
    ) -> std::result::Result<FfiVaultUnlockResult, FfiSnapSaveError> {
        let res = vault_security::recover_with_key(
            &self.app_dir,
            &self.vault_manager,
            &recovery_key,
            &new_pin,
        )
        .map_err(|msg| FfiSnapSaveError::Vault { msg })?;
        Ok(res.into())
    }

    pub fn vault_add(
        &self,
        source_path: String,
        media_type: FfiMediaType,
    ) -> std::result::Result<FfiVaultEntry, FfiSnapSaveError> {
        let out = self.vault_add_ex(source_path, media_type, None, false)?;
        Ok(out.entry)
    }

    pub fn vault_add_ex(
        &self,
        source_path: String,
        media_type: FfiMediaType,
        display_name: Option<String>,
        delete_original: bool,
    ) -> std::result::Result<FfiVaultAddOutcome, FfiSnapSaveError> {
        let src = Path::new(&source_path);
        let outcome = vault_security::encrypt_path_to_vault_ex(
            &self.vault_manager,
            src,
            &self.vault_dir,
            media_type.into(),
            display_name.as_deref(),
            delete_original,
        )
        .map_err(FfiSnapSaveError::from)?;
        Ok(outcome.into())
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

    pub fn vault_export_backup(&self, dest_path: String) -> std::result::Result<u32, FfiSnapSaveError> {
        let count = vault_security::export_vault_archive(
            &self.app_dir,
            &self.vault_manager,
            Path::new(&dest_path),
        )
        .map_err(|msg| FfiSnapSaveError::Vault { msg })?;
        Ok(count as u32)
    }

    pub fn vault_import_backup(&self, src_path: String) -> std::result::Result<u32, FfiSnapSaveError> {
        let count = vault_security::import_vault_archive(
            &self.app_dir,
            &self.vault_dir,
            &self.vault_manager,
            Path::new(&src_path),
        )
        .map_err(|msg| FfiSnapSaveError::Vault { msg })?;
        Ok(count as u32)
    }

    pub fn random_key_32(&self) -> Vec<u8> {
        random_bytes::<32>().to_vec()
    }
}
