use serde::{Deserialize, Serialize};
use chrono::{DateTime, Utc};

/// Supported platforms
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Platform {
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

impl std::fmt::Display for Platform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Platform::TikTok => write!(f, "TikTok"),
            Platform::Instagram => write!(f, "Instagram"),
            Platform::Facebook => write!(f, "Facebook"),
            Platform::Twitter => write!(f, "Twitter/X"),
            Platform::Pinterest => write!(f, "Pinterest"),
            Platform::Reddit => write!(f, "Reddit"),
            Platform::YouTube => write!(f, "YouTube"),
            Platform::Snapchat => write!(f, "Snapchat"),
            Platform::Likee => write!(f, "Likee"),
            Platform::Unknown => write!(f, "Unknown"),
        }
    }
}

/// A single downloadable format (video or audio)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaFormat {
    pub format_id: String,
    pub url: String,
    pub quality: String,          // "720p", "1080p", "72kbps"
    pub media_type: MediaType,
    pub file_ext: String,         // "mp4", "m4a", "webm"
    pub file_size: Option<u64>,   // bytes, if known
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub bitrate: Option<u32>,     // kbps for audio
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaType {
    Video,
    Audio,
    Photo,
}

/// Info extracted from a link before downloading
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaInfo {
    pub platform: Platform,
    pub original_url: String,
    pub title: String,
    pub thumbnail: Option<String>,
    pub author: Option<String>,
    pub duration: Option<u64>,   // seconds
    pub formats: Vec<MediaFormat>,
}

/// A single item inside an extracted playlist
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistEntry {
    pub index: usize,
    pub id: String,
    pub title: String,
    pub url: String,
    pub duration: Option<u64>,
    pub thumbnail: Option<String>,
    pub uploader: Option<String>,
}

/// Playlist metadata and flattened video entries
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistInfo {
    pub platform: Platform,
    pub title: String,
    pub uploader: Option<String>,
    pub url: String,
    pub entry_count: usize,
    pub entries: Vec<PlaylistEntry>,
}

/// Download status
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DownloadStatus {
    Queued,
    Downloading,
    Paused,
    Completed,
    Failed,
    Cancelled,
}

/// A download record stored in the DB
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadRecord {
    pub id: String,
    pub url: String,
    pub title: String,
    pub platform: Platform,
    pub media_type: MediaType,
    pub quality: String,
    pub file_path: Option<String>,
    pub file_size: Option<u64>,
    pub downloaded_bytes: u64,
    pub status: DownloadStatus,
    pub thumbnail: Option<String>,
    pub created_at: DateTime<Utc>,
    pub completed_at: Option<DateTime<Utc>>,
    pub is_vault: bool,
}

/// Progress update sent to the UI
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadProgress {
    pub download_id: String,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub speed_bps: u64,           // bytes per second
    pub status: DownloadStatus,
}

/// Vault file metadata
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultEntry {
    pub id: String,
    pub original_name: String,
    pub encrypted_path: String,
    pub media_type: MediaType,
    pub file_size: u64,
    pub thumbnail: Option<String>,
    pub added_at: DateTime<Utc>,
}

/// Errors
#[derive(Debug, thiserror::Error)]
pub enum SnapSaveError {
    #[error("Unsupported platform or link: {0}")]
    UnsupportedLink(String),

    #[error("Extraction failed: {0}")]
    ExtractionFailed(String),

    #[error("Network error: {0}")]
    Network(String),

    #[error("Download error: {0}")]
    Download(String),

    #[error("Database error: {0}")]
    Database(String),

    #[error("Vault error: {0}")]
    Vault(String),

    #[error("IO error: {0}")]
    Io(String),

    #[error("Content is private or unavailable")]
    ContentUnavailable,

    #[error("Rate limited, try again later")]
    RateLimited,
}

impl From<reqwest::Error> for SnapSaveError {
    fn from(e: reqwest::Error) -> Self {
        SnapSaveError::Network(e.to_string())
    }
}

impl From<rusqlite::Error> for SnapSaveError {
    fn from(e: rusqlite::Error) -> Self {
        SnapSaveError::Database(e.to_string())
    }
}

impl From<std::io::Error> for SnapSaveError {
    fn from(e: std::io::Error) -> Self {
        SnapSaveError::Io(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, SnapSaveError>;
