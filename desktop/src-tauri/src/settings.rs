use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FormatPreset {
    pub id: String,
    pub name: String,
    pub format_id: String,
    pub ext: String,
    pub is_audio: bool,
}

pub fn default_format_presets() -> Vec<FormatPreset> {
    vec![
        FormatPreset {
            id: "preset_1080_mp4".into(),
            name: "Best 1080p MP4".into(),
            format_id: "bestvideo[height<=1080][ext=mp4]+bestaudio[ext=m4a]/bestvideo[height<=1080]+bestaudio/best[height<=1080]".into(),
            ext: "mp4".into(),
            is_audio: false,
        },
        FormatPreset {
            id: "preset_4k_mkv".into(),
            name: "4K Ultra HD MKV".into(),
            format_id: "bestvideo[height<=2160]+bestaudio/best[height<=2160]".into(),
            ext: "mkv".into(),
            is_audio: false,
        },
        FormatPreset {
            id: "preset_mp3_320".into(),
            name: "Audio MP3 320k".into(),
            format_id: "yt-audio:mp3".into(),
            ext: "mp3".into(),
            is_audio: true,
        },
        FormatPreset {
            id: "preset_podcast_m4a".into(),
            name: "Podcast M4A AAC".into(),
            format_id: "yt-audio:m4a".into(),
            ext: "m4a".into(),
            is_audio: true,
        },
    ]
}

fn def_naming_preset() -> String { "title_quality".into() }
fn def_custom_template() -> String { "{title}_{resolution}".into() }
fn def_true() -> bool { true }
fn def_max_concurrent() -> usize { 3 }
fn def_retries() -> u32 { 5 }
fn def_fragments() -> u32 { 4 }
fn def_vault_lock_mins() -> u32 { 5 }
fn def_theme() -> String { "dark".into() }
fn def_language() -> String { "en".into() }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default)]
    pub download_dir: String,
    #[serde(default = "def_naming_preset")]
    pub naming_preset: String, // "title_quality" | "title_only" | "silk_timestamp" | "custom"
    #[serde(default = "def_custom_template")]
    pub custom_filename_template: String,
    #[serde(default)]
    pub auto_paste: bool,
    #[serde(default)]
    pub default_embed_subs: bool,
    #[serde(default = "def_true")]
    pub default_embed_thumb: bool,
    #[serde(default = "def_max_concurrent")]
    pub max_concurrent: usize,
    #[serde(default)]
    pub proxy_url: String,
    #[serde(default)]
    pub speed_limit: String,
    #[serde(default = "def_retries")]
    pub retries: u32,
    #[serde(default = "def_fragments")]
    pub concurrent_fragments: u32,
    #[serde(default)]
    pub cookies_file: String,
    #[serde(default)]
    pub cookies_browser: String,
    #[serde(default)]
    pub default_sponsorblock: bool,
    #[serde(default)]
    pub default_embed_chapters: bool,
    #[serde(default)]
    pub default_split_chapters: bool,
    #[serde(default)]
    pub shutdown_on_complete: bool,
    #[serde(default)]
    pub wifi_only_schedule: bool,
    #[serde(default = "def_true")]
    pub converter_hw_accel: bool,
    #[serde(default = "def_vault_lock_mins")]
    pub vault_auto_lock_mins: u32,
    #[serde(default = "def_theme")]
    pub theme: String,
    #[serde(default = "def_language")]
    pub language: String,
    #[serde(default)]
    pub minimize_to_tray: bool,
    #[serde(default = "def_true")]
    pub notify_on_complete: bool,
    #[serde(default)]
    pub telemetry_opt_in: bool,
    #[serde(default)]
    pub first_run_done: bool,
    #[serde(default = "default_format_presets")]
    pub format_presets: Vec<FormatPreset>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            download_dir: default_downloads_dir().to_string_lossy().into_owned(),
            naming_preset: def_naming_preset(),
            custom_filename_template: def_custom_template(),
            auto_paste: false,
            default_embed_subs: false,
            default_embed_thumb: true,
            max_concurrent: def_max_concurrent(),
            proxy_url: String::new(),
            speed_limit: String::new(),
            retries: def_retries(),
            concurrent_fragments: def_fragments(),
            cookies_file: String::new(),
            cookies_browser: String::new(),
            default_sponsorblock: false,
            default_embed_chapters: false,
            default_split_chapters: false,
            shutdown_on_complete: false,
            wifi_only_schedule: false,
            converter_hw_accel: true,
            vault_auto_lock_mins: def_vault_lock_mins(),
            theme: def_theme(),
            language: def_language(),
            minimize_to_tray: false,
            notify_on_complete: true,
            telemetry_opt_in: false,
            first_run_done: false,
            format_presets: default_format_presets(),
        }
    }
}

pub fn default_downloads_dir() -> PathBuf {
    std::env::var("USERPROFILE")
        .map(|p| PathBuf::from(p).join("Downloads").join("SILK"))
        .unwrap_or_else(|_| PathBuf::from("downloads"))
}

pub fn settings_path(app_dir: &Path) -> PathBuf {
    app_dir.join("settings.json")
}

pub fn load_settings(app_dir: &Path) -> AppSettings {
    let path = settings_path(app_dir);
    if let Ok(raw) = std::fs::read_to_string(&path) {
        if let Ok(mut parsed) = serde_json::from_str::<AppSettings>(&raw) {
            if parsed.download_dir.trim().is_empty() {
                parsed.download_dir = default_downloads_dir().to_string_lossy().into_owned();
            }
            parsed.max_concurrent = parsed.max_concurrent.clamp(1, 8);
            parsed.retries = parsed.retries.clamp(0, 20);
            parsed.concurrent_fragments = parsed.concurrent_fragments.clamp(1, 16);
            if parsed.format_presets.is_empty() {
                parsed.format_presets = default_format_presets();
            }
            return parsed;
        }
    }
    AppSettings::default()
}

pub fn persist_settings(app_dir: &Path, settings: &AppSettings) -> Result<(), String> {
    std::fs::create_dir_all(app_dir).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    std::fs::write(settings_path(app_dir), json).map_err(|e| e.to_string())
}

pub fn resolve_downloads_dir(app_dir: &Path) -> PathBuf {
    let settings = load_settings(app_dir);
    let candidate = PathBuf::from(settings.download_dir.trim());
    if candidate.as_os_str().is_empty() {
        default_downloads_dir()
    } else {
        candidate
    }
}
