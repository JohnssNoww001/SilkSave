// Silk Save PC Desktop Application (Windows / macOS / Linux)
// Powered by snapsave-core and Tauri 2

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WindowEvent};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_updater::UpdaterExt;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::{watch, Mutex, Notify};

mod settings;
mod system;
mod tools;
mod vault_security;

use snapsave_core::db::Database;
use snapsave_core::download::{DownloadEngine, ProgressCallback};
use snapsave_core::extractors::youtube::{self, YtDlpNetworkOpts};
use snapsave_core::extractors::ExtractorRegistry;
use snapsave_core::link::detect_platform;
use snapsave_core::models::*;
use snapsave_core::vault::VaultManager;

#[derive(Clone, Serialize, Deserialize)]
struct DownloadJobSpec {
    task_id: String,
    url: String,
    cleaned_url: String,
    target_url: String,
    format_id: String,
    filename: String,
    resolved_stem: String,
    display_title: String,
    platform_label: String,
    detected_platform: Platform,
    quality_str: String,
    preferred_ext: String,
    thumbnail: Option<String>,
    use_ytdlp: bool,
    clip_start: Option<String>,
    clip_end: Option<String>,
    embed_subs: bool,
    embed_thumbnail: bool,
    save_to_vault: bool,
    sponsorblock: bool,
    embed_chapters: bool,
    split_chapters: bool,
    meta_title: Option<String>,
    meta_artist: Option<String>,
}

#[derive(Clone)]
struct StoredJob {
    spec: DownloadJobSpec,
    status: String, // "queued" | "downloading" | "muxing" | "paused" | "complete" | "failed" | "cancelled"
    progress: f64,
    stop_tx: Option<watch::Sender<bool>>,
    stop_reason_pause: bool,
}

#[derive(Default)]
struct ScheduleControl {
    start_at_ms: Option<i64>,
    auto_shutdown: bool,
    paused_all: bool,
}

struct AppState {
    db: Arc<Database>,
    download_engine: Arc<DownloadEngine>,
    extractors: ExtractorRegistry,
    http_client: reqwest::Client,
    vault_manager: Arc<VaultManager>,
    vault_dir: PathBuf,
    app_dir: PathBuf,
    jobs: Arc<Mutex<HashMap<String, StoredJob>>>,
    queue_order: Arc<Mutex<VecDeque<String>>>,
    queue_notify: Arc<Notify>,
    schedule: Arc<Mutex<ScheduleControl>>,
    pending_deep_link: Arc<Mutex<Option<String>>>,
}

#[derive(Serialize)]
struct DesktopMediaFormat {
    format_id: String,
    url: String,
    quality: String,
    media_type: MediaType,
    file_ext: String,
    file_size: Option<u64>,
    width: Option<u32>,
    height: Option<u32>,
    bitrate: Option<u32>,
    codec: String,
    fps: Option<u32>,
}

#[derive(Serialize)]
struct MediaInfoPayload {
    platform: String,
    title: String,
    author: Option<String>,
    thumbnail: Option<String>,
    duration: Option<u64>,
    has_playlist: bool,
    is_playlist: bool,
    playlist: Option<PlaylistInfo>,
    formats: Vec<DesktopMediaFormat>,
}

#[derive(Clone, Serialize)]
struct ProgressEventPayload {
    task_id: String,
    status: String,
    progress: f64,
    downloaded_str: String,
    total_str: String,
    speed: String,
    eta: String,
    filename: Option<String>,
    file_size: Option<u64>,
    error: Option<String>,
}

#[derive(Serialize)]
struct AppUpdateStatus {
    update_available: bool,
    current_version: String,
    latest_version: Option<String>,
    notes: Option<String>,
    message: String,
}

type CmdResult<T> = std::result::Result<T, String>;

fn build_ytdlp_net_opts(app_dir: &Path) -> YtDlpNetworkOpts {
    let s = settings::load_settings(app_dir);
    YtDlpNetworkOpts {
        cookies_file: if s.cookies_file.trim().is_empty() {
            None
        } else {
            Some(s.cookies_file)
        },
        cookies_browser: if s.cookies_browser.trim().is_empty() {
            None
        } else {
            Some(s.cookies_browser)
        },
        proxy_url: if s.proxy_url.trim().is_empty() {
            None
        } else {
            Some(s.proxy_url)
        },
    }
}

fn use_ytdlp_for_url(platform: Platform, url: &str) -> bool {
    let lower = url.to_lowercase();
    platform == Platform::YouTube
        || youtube::is_youtube_url(url)
        || lower.contains("vimeo.com")
        || lower.contains("dailymotion.com")
        || lower.contains("twitch.tv")
}

fn sanitize_filename_stem(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.').trim();
    let limited: String = trimmed.chars().take(100).collect();
    let final_stem = limited.trim().trim_matches('_').trim();
    if final_stem.is_empty() {
        format!("SILK_{}", chrono::Utc::now().timestamp_millis())
    } else {
        final_stem.to_string()
    }
}

fn format_bytes_human(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{} B", bytes)
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

fn is_safe_format_selector(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 160
        && s.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(c, '_' | '-' | '+' | '/' | '[' | ']' | '<' | '=' | ',' | '.' | ':')
        })
}

fn is_safe_time_spec(s: &str) -> bool {
    let trimmed = s.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 20
        && trimmed.chars().all(|c| c.is_ascii_digit() || c == ':' || c == '.')
}

fn is_safe_rate_limit(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty() && t.len() <= 16 && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '.')
}

fn emit_progress(app: &AppHandle, payload: ProgressEventPayload) {
    let _ = app.emit("download-progress", payload);
}

async fn refresh_taskbar_indicator(app: &AppHandle) {
    let state = app.state::<AppState>();
    let guard = state.jobs.lock().await;
    let active: Vec<f64> = guard
        .values()
        .filter(|j| j.status == "downloading" || j.status == "muxing")
        .map(|j| j.progress)
        .collect();
    if active.is_empty() {
        system::update_taskbar_progress(app, None);
    } else {
        let avg = active.iter().sum::<f64>() / (active.len() as f64);
        system::update_taskbar_progress(app, Some(avg));
    }
}

fn send_completion_notification(app: &AppHandle, app_dir: &Path, title: &str, body: &str) {
    let s = settings::load_settings(app_dir);
    if !s.notify_on_complete {
        return;
    }
    let _ = app
        .notification()
        .builder()
        .title(title)
        .body(body)
        .show();
}

#[tauri::command]
async fn extract_info(url: String, state: State<'_, AppState>) -> CmdResult<MediaInfoPayload> {
    let (platform, cleaned_url) = detect_platform(&url);
    let net_opts = build_ytdlp_net_opts(&state.app_dir);

    if youtube::is_pure_playlist_url(&cleaned_url) {
        let playlist = youtube::extract_playlist_with_options(&cleaned_url, &net_opts)
            .await
            .map_err(|e| e.to_string())?;
        return Ok(MediaInfoPayload {
            platform: "YouTube".into(),
            title: playlist.title.clone(),
            author: playlist.uploader.clone(),
            thumbnail: playlist.entries.first().and_then(|e| e.thumbnail.clone()),
            duration: None,
            has_playlist: true,
            is_playlist: true,
            playlist: Some(playlist),
            formats: Vec::new(),
        });
    }

    let has_playlist = youtube::has_playlist_param(&cleaned_url);

    if use_ytdlp_for_url(platform, &cleaned_url) {
        let detailed = youtube::extract_detailed_with_options(&cleaned_url, platform, &net_opts)
            .await
            .map_err(|e| e.to_string())?;
        let formats = detailed
            .formats
            .into_iter()
            .map(|df| DesktopMediaFormat {
                format_id: df.format.format_id,
                url: df.format.url,
                quality: df.format.quality,
                media_type: df.format.media_type,
                file_ext: df.format.file_ext,
                file_size: df.format.file_size,
                width: df.format.width,
                height: df.format.height,
                bitrate: df.format.bitrate,
                codec: df.codec,
                fps: df.fps,
            })
            .collect();

        return Ok(MediaInfoPayload {
            platform: detailed.info.platform.to_string(),
            title: detailed.info.title,
            author: detailed.info.author,
            thumbnail: detailed.info.thumbnail,
            duration: detailed.info.duration,
            has_playlist,
            is_playlist: false,
            playlist: None,
            formats,
        });
    }

    match state.extractors.extract(&state.http_client, &cleaned_url).await {
        Ok(info) if !info.formats.is_empty() => {
            let formats = info
                .formats
                .into_iter()
                .map(|f| DesktopMediaFormat {
                    codec: if f.media_type == MediaType::Audio {
                        f.file_ext.to_uppercase()
                    } else {
                        "H.264 / Direct".into()
                    },
                    fps: None,
                    format_id: f.format_id,
                    url: f.url,
                    quality: f.quality,
                    media_type: f.media_type,
                    file_ext: f.file_ext,
                    file_size: f.file_size,
                    width: f.width,
                    height: f.height,
                    bitrate: f.bitrate,
                })
                .collect();
            Ok(MediaInfoPayload {
                platform: platform.to_string(),
                title: info.title,
                author: info.author,
                thumbnail: info.thumbnail,
                duration: info.duration,
                has_playlist,
                is_playlist: false,
                playlist: None,
                formats,
            })
        }
        _ => {
            let detailed = youtube::extract_detailed_with_options(&cleaned_url, platform, &net_opts)
                .await
                .map_err(|e| e.to_string())?;
            let formats = detailed
                .formats
                .into_iter()
                .map(|df| DesktopMediaFormat {
                    format_id: df.format.format_id,
                    url: df.format.url,
                    quality: df.format.quality,
                    media_type: df.format.media_type,
                    file_ext: df.format.file_ext,
                    file_size: df.format.file_size,
                    width: df.format.width,
                    height: df.format.height,
                    bitrate: df.format.bitrate,
                    codec: df.codec,
                    fps: df.fps,
                })
                .collect();
            Ok(MediaInfoPayload {
                platform: detailed.info.platform.to_string(),
                title: detailed.info.title,
                author: detailed.info.author,
                thumbnail: detailed.info.thumbnail,
                duration: detailed.info.duration,
                has_playlist,
                is_playlist: false,
                playlist: None,
                formats,
            })
        }
    }
}

#[tauri::command]
async fn extract_playlist(url: String, state: State<'_, AppState>) -> CmdResult<PlaylistInfo> {
    let (_, cleaned_url) = detect_platform(&url);
    let net_opts = build_ytdlp_net_opts(&state.app_dir);
    youtube::extract_playlist_with_options(&cleaned_url, &net_opts)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn check_duplicate_url(url: String, state: State<'_, AppState>) -> CmdResult<Option<DownloadRecord>> {
    let (_, cleaned_url) = detect_platform(&url);
    state
        .db
        .find_completed_by_url(&cleaned_url)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_disk_space(state: State<'_, AppState>) -> CmdResult<Option<system::DiskSpaceInfo>> {
    let dir = settings::resolve_downloads_dir(&state.app_dir);
    Ok(system::get_disk_space(&dir))
}

#[tauri::command]
async fn start_download(
    task_id: String,
    url: String,
    format_id: Option<String>,
    media_url: Option<String>,
    filename: String,
    title: Option<String>,
    platform: Option<String>,
    quality: Option<String>,
    ext: Option<String>,
    thumbnail: Option<String>,
    clip_start: Option<String>,
    clip_end: Option<String>,
    embed_subs: Option<bool>,
    embed_thumbnail: Option<bool>,
    save_to_vault: Option<bool>,
    sponsorblock: Option<bool>,
    embed_chapters: Option<bool>,
    split_chapters: Option<bool>,
    meta_title: Option<String>,
    meta_artist: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> CmdResult<String> {
    let downloads_dir = settings::resolve_downloads_dir(&state.app_dir);
    std::fs::create_dir_all(&downloads_dir).map_err(|e| e.to_string())?;

    if let Some(space) = system::get_disk_space(&downloads_dir) {
        if space.free_bytes < 50 * 1024 * 1024 {
            return Err(format!(
                "Insufficient disk space ({} free). Free up storage in Downloads folder first.",
                format_bytes_human(space.free_bytes)
            ));
        }
    }

    let (detected_platform, cleaned_url) = detect_platform(&url);
    let target_url = media_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&cleaned_url)
        .to_string();

    let is_manifest_stream = target_url.to_lowercase().contains(".m3u8")
        || target_url.to_lowercase().contains(".mpd");
    let use_ytdlp = !is_manifest_stream
        && (use_ytdlp_for_url(detected_platform, &cleaned_url)
            || format_id
                .as_deref()
                .map(|f| f.starts_with("yt-") || f.contains('+'))
                .unwrap_or(false)
            || (!target_url.contains(".mp4")
                && !target_url.contains(".mp3")
                && !target_url.contains(".m4a")));

    let display_title = title.unwrap_or_else(|| filename.clone());
    let quality_str = quality.unwrap_or_else(|| "Best".into());
    let fmt_id = format_id.unwrap_or_else(|| "bestvideo+bestaudio/best".to_string());
    let preferred_ext = ext.unwrap_or_else(|| {
        Path::new(&filename)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("mp4")
            .to_string()
    });
    let expected_ext = if fmt_id == "yt-audio:mp3" {
        "mp3"
    } else if fmt_id == "yt-audio:m4a" {
        "m4a"
    } else if preferred_ext.eq_ignore_ascii_case("mkv") {
        "mkv"
    } else {
        preferred_ext.as_str()
    };

    let raw_stem = Path::new(&filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(&display_title);

    let app_settings = settings::load_settings(&state.app_dir);
    let naming_preset = app_settings.naming_preset;
    let title_stem = sanitize_filename_stem(if display_title.trim().is_empty() {
        raw_stem
    } else {
        display_title.as_str()
    });
    let plat_label = platform.clone().unwrap_or_else(|| detected_platform.to_string());
    let safe_stem = match naming_preset.as_str() {
        "title_only" => title_stem,
        "silk_timestamp" => format!(
            "SILK_{}_{}",
            chrono::Utc::now().timestamp_millis(),
            title_stem
        ),
        "custom" => {
            let tpl = if app_settings.custom_filename_template.trim().is_empty() {
                "{title}_{resolution}".to_string()
            } else {
                app_settings.custom_filename_template
            };
            let date_str = chrono::Utc::now().format("%Y-%m-%d").to_string();
            let rendered = tpl
                .replace("{title}", &title_stem)
                .replace("{resolution}", &quality_str)
                .replace("{platform}", &plat_label)
                .replace("{date}", &date_str)
                .replace("{ext}", expected_ext);
            sanitize_filename_stem(&rendered)
        }
        _ => sanitize_filename_stem(raw_stem),
    };
    let unique_stem = ensure_unique_stem(&downloads_dir, &safe_stem, expected_ext);

    let spec = DownloadJobSpec {
        task_id: task_id.clone(),
        url: url.clone(),
        cleaned_url: cleaned_url.clone(),
        target_url,
        format_id: fmt_id.clone(),
        filename: format!("{}.{}", unique_stem, expected_ext),
        resolved_stem: unique_stem,
        display_title: display_title.clone(),
        platform_label: plat_label,
        detected_platform,
        quality_str: quality_str.clone(),
        preferred_ext,
        thumbnail: thumbnail.clone(),
        use_ytdlp,
        clip_start: clip_start.filter(|s| is_safe_time_spec(s)),
        clip_end: clip_end.filter(|s| is_safe_time_spec(s)),
        embed_subs: embed_subs.unwrap_or(false),
        embed_thumbnail: embed_thumbnail.unwrap_or(false),
        save_to_vault: save_to_vault.unwrap_or(false),
        sponsorblock: sponsorblock.unwrap_or(false),
        embed_chapters: embed_chapters.unwrap_or(false),
        split_chapters: split_chapters.unwrap_or(false),
        meta_title: meta_title.filter(|s| !s.trim().is_empty()),
        meta_artist: meta_artist.filter(|s| !s.trim().is_empty()),
    };

    let record = DownloadRecord {
        id: task_id.clone(),
        url: cleaned_url,
        title: display_title,
        platform: detected_platform,
        media_type: if fmt_id.starts_with("yt-audio:") {
            MediaType::Audio
        } else {
            MediaType::Video
        },
        quality: quality_str,
        file_path: None,
        file_size: None,
        downloaded_bytes: 0,
        status: DownloadStatus::Queued,
        thumbnail,
        created_at: chrono::Utc::now(),
        completed_at: None,
        is_vault: false,
    };
    let _ = state.db.insert_download(&record);

    {
        let mut jobs = state.jobs.lock().await;
        jobs.insert(
            task_id.clone(),
            StoredJob {
                spec,
                status: "queued".into(),
                progress: 0.0,
                stop_tx: None,
                stop_reason_pause: false,
            },
        );
    }
    state.queue_order.lock().await.push_back(task_id.clone());

    emit_progress(
        &app,
        ProgressEventPayload {
            task_id: task_id.clone(),
            status: "queued".into(),
            progress: 0.0,
            downloaded_str: "0 B".into(),
            total_str: "Queued".into(),
            speed: "--".into(),
            eta: "--".into(),
            filename: None,
            file_size: None,
            error: None,
        },
    );

    state.queue_notify.notify_one();
    Ok(task_id)
}

async fn spawn_queue_coordinator(app: AppHandle) {
    tokio::spawn(async move {
        loop {
            let state = app.state::<AppState>();

            // Check scheduling / pause-all gate
            let (wait_ms, is_paused_all) = {
                let mut sched = state.schedule.lock().await;
                let now_ms = chrono::Utc::now().timestamp_millis();
                if let Some(target_ms) = sched.start_at_ms {
                    if target_ms <= now_ms {
                        sched.start_at_ms = None;
                        let _ = app.emit("schedule-started", true);
                        (None, sched.paused_all)
                    } else {
                        (Some((target_ms - now_ms) as u64), sched.paused_all)
                    }
                } else {
                    (None, sched.paused_all)
                }
            };

            if let Some(ms) = wait_ms {
                tokio::select! {
                    _ = tokio::time::sleep(std::time::Duration::from_millis(ms.min(5000))) => continue,
                    _ = state.queue_notify.notified() => continue,
                }
            }

            if !is_paused_all {
                let max_concurrent = settings::load_settings(&state.app_dir).max_concurrent.clamp(1, 8);
                let mut to_launch: Vec<DownloadJobSpec> = Vec::new();

                {
                    let mut jobs = state.jobs.lock().await;
                    let mut active_count = jobs
                        .values()
                        .filter(|j| j.status == "downloading" || j.status == "muxing")
                        .count();

                    let mut q = state.queue_order.lock().await;
                    while active_count < max_concurrent {
                        let Some(next_id) = q.pop_front() else {
                            break;
                        };
                        if let Some(job) = jobs.get_mut(&next_id) {
                            if job.status == "queued" {
                                let (tx, _rx) = watch::channel(false);
                                job.status = "downloading".into();
                                job.progress = 1.0;
                                job.stop_reason_pause = false;
                                job.stop_tx = Some(tx);
                                to_launch.push(job.spec.clone());
                                active_count += 1;
                            }
                        }
                    }
                }

                for spec in to_launch {
                    let app_clone = app.clone();
                    let tid = spec.task_id.clone();
                    let handle = tokio::spawn(async move {
                        execute_download_job(app_clone, spec).await;
                    });

                    // Supervise the task: if it panics or is aborted, its status would stay
                    // "downloading" forever and, once `max_concurrent` jobs die that way, the
                    // queue would never start anything again.
                    let app_sup = app.clone();
                    tokio::spawn(async move {
                        if handle.await.is_err() {
                            let st = app_sup.state::<AppState>();
                            system::log_app_event(
                                &st.app_dir,
                                "ERROR",
                                &format!("Download task {} crashed", tid),
                            );
                            let _ = st.db.update_download_status(
                                &tid,
                                DownloadStatus::Failed,
                                Some(chrono::Utc::now()),
                            );
                            mark_job_terminal(&app_sup, &tid, "failed", 0.0).await;
                            emit_progress(
                                &app_sup,
                                ProgressEventPayload {
                                    task_id: tid.clone(),
                                    status: "failed".into(),
                                    progress: 0.0,
                                    downloaded_str: "0 B".into(),
                                    total_str: "--".into(),
                                    speed: "Failed".into(),
                                    eta: "--".into(),
                                    filename: None,
                                    file_size: None,
                                    error: Some("Internal error: download task crashed".into()),
                                },
                            );
                            refresh_taskbar_indicator(&app_sup).await;
                            st.queue_notify.notify_one();
                        }
                    });
                }
            }

            state.queue_notify.notified().await;
        }
    });
}

async fn execute_download_job(app: AppHandle, spec: DownloadJobSpec) {
    let state = app.state::<AppState>();
    let db = Arc::clone(&state.db);
    let tid = spec.task_id.clone();

    let stop_rx = {
        let mut jobs = state.jobs.lock().await;
        match jobs.get_mut(&tid) {
            Some(job) => {
                let (tx, rx) = watch::channel(false);
                job.stop_tx = Some(tx);
                rx
            }
            None => return,
        }
    };

    let _ = db.update_download_status(&tid, DownloadStatus::Downloading, None);
    emit_progress(
        &app,
        ProgressEventPayload {
            task_id: tid.clone(),
            status: "downloading".into(),
            progress: 1.0,
            downloaded_str: "0 B".into(),
            total_str: "Starting...".into(),
            speed: "Connecting...".into(),
            eta: "--".into(),
            filename: Some(spec.filename.clone()),
            file_size: None,
            error: None,
        },
    );
    refresh_taskbar_indicator(&app).await;

    let downloads_dir = settings::resolve_downloads_dir(&state.app_dir);
    let _ = std::fs::create_dir_all(&downloads_dir);

    if spec.use_ytdlp {
        run_ytdlp_download(
            spec.clone(),
            downloads_dir,
            Arc::clone(&state.vault_manager),
            state.vault_dir.clone(),
            state.app_dir.clone(),
            app.clone(),
            db,
            stop_rx,
        )
        .await;
    } else if spec.target_url.to_lowercase().contains(".m3u8")
        || spec.target_url.to_lowercase().contains(".mpd")
    {
        // Sniffed HLS/DASH manifest -> FFmpeg direct merge
        let out_path = downloads_dir.join(&spec.filename);
        match tools::run_ffmpeg_manifest_merge(
            tid.clone(),
            spec.target_url.clone(),
            out_path.clone(),
            app.clone(),
            Arc::clone(&db),
            stop_rx,
        )
        .await
        {
            Ok(real_size) => {
                let mut out_str = out_path.to_string_lossy().into_owned();
                let mut final_speed = "Done".to_string();
                let mut display_name = spec.filename.clone();
                let mut in_vault = false;
                if spec.save_to_vault {
                    match tools::encrypt_path_to_vault_ex(&state.vault_manager, &out_path, &state.vault_dir, true) {
                        Ok(outcome) => {
                            final_speed = "Vault Locked".to_string();
                            display_name = format!("🔐 {}", spec.filename);
                            in_vault = true;
                            out_str = outcome.entry.encrypted_path;
                        }
                        Err(e) => {
                            system::log_app_event(&state.app_dir, "WARN", &format!("Auto-vault failed: {}", e));
                            final_speed = "Saved (Vault Locked)".into();
                        }
                    }
                }
                let _ = db.update_download_metadata(
                    &tid,
                    Some(&out_str),
                    spec.thumbnail.as_deref(),
                    in_vault,
                );
                let _ = db.update_download_progress(&tid, real_size, Some(real_size));
                let _ = db.update_download_status(&tid, DownloadStatus::Completed, Some(chrono::Utc::now()));
                mark_job_terminal(&app, &tid, "complete", 100.0).await;
                emit_progress(
                    &app,
                    ProgressEventPayload {
                        task_id: tid.clone(),
                        status: "complete".into(),
                        progress: 100.0,
                        downloaded_str: format_bytes_human(real_size),
                        total_str: format_bytes_human(real_size),
                        speed: final_speed,
                        eta: "--".into(),
                        filename: Some(display_name.clone()),
                        file_size: Some(real_size),
                        error: None,
                    },
                );
                send_completion_notification(&app, &state.app_dir, "Stream Captured", &display_name);
            }
            Err(err_msg) => {
                let paused = is_job_pause_requested(&app, &tid).await;
                let term_status = if paused {
                    "paused"
                } else if err_msg == "Cancelled" {
                    "cancelled"
                } else {
                    "failed"
                };
                let db_stat = match term_status {
                    "paused" => DownloadStatus::Paused,
                    "cancelled" => DownloadStatus::Cancelled,
                    _ => DownloadStatus::Failed,
                };
                let _ = db.update_download_status(&tid, db_stat, Some(chrono::Utc::now()));
                mark_job_terminal(&app, &tid, term_status, 0.0).await;
                emit_progress(
                    &app,
                    ProgressEventPayload {
                        task_id: tid.clone(),
                        status: term_status.into(),
                        progress: 0.0,
                        downloaded_str: term_status.into(),
                        total_str: "--".into(),
                        speed: "--".into(),
                        eta: "--".into(),
                        filename: None,
                        file_size: None,
                        error: if term_status == "failed" { Some(err_msg) } else { None },
                    },
                );
            }
        }
    } else {
        // Direct HTTP range-chunked download
        let out_path = downloads_dir.join(&spec.filename);
        let out_path_verify = out_path.clone();
        let app_cb = app.clone();
        let tid_cb = tid.clone();
        let db_cb = Arc::clone(&db);
        let fname_cb = spec.filename.clone();
        let thumb_cb = spec.thumbnail.clone();
        let app_dir_cb = state.app_dir.clone();
        let save_vault_cb = spec.save_to_vault;
        let vm_cb = Arc::clone(&state.vault_manager);
        let vdir_cb = state.vault_dir.clone();

        let progress_cb: ProgressCallback = Arc::new(move |p: DownloadProgress| {
            let _ = db_cb.update_download_progress(&tid_cb, p.downloaded_bytes, p.total_bytes);
            let pct = match p.total_bytes {
                Some(total) if total > 0 => (p.downloaded_bytes as f64 / total as f64 * 100.0).min(100.0),
                _ => 0.0,
            };
            let mut speed_str = if p.speed_bps > 0 {
                format!("{}/s", format_bytes_human(p.speed_bps))
            } else {
                "--".into()
            };
            let status_str = match p.status {
                DownloadStatus::Queued => "queued",
                DownloadStatus::Downloading => "downloading",
                DownloadStatus::Paused => "paused",
                DownloadStatus::Completed => "complete",
                DownloadStatus::Failed => "failed",
                DownloadStatus::Cancelled => "cancelled",
            };
            if p.status == DownloadStatus::Completed || p.status == DownloadStatus::Failed {
                let _ = db_cb.update_download_status(&tid_cb, p.status, Some(chrono::Utc::now()));
            }

            // The engine reports terminal states through this callback, not through the
            // return value of `start_download` (which only spawns the transfer). Freeing
            // the queue slot has to happen here or the job stays "downloading" forever.
            if matches!(
                p.status,
                DownloadStatus::Completed | DownloadStatus::Failed | DownloadStatus::Cancelled
            ) {
                let app_term = app_cb.clone();
                let tid_term = tid_cb.clone();
                let label = match p.status {
                    DownloadStatus::Completed => "complete",
                    DownloadStatus::Cancelled => "cancelled",
                    _ => "failed",
                };
                let final_pct = if p.status == DownloadStatus::Completed {
                    100.0
                } else {
                    pct
                };
                tauri::async_runtime::spawn(async move {
                    mark_job_terminal(&app_term, &tid_term, label, final_pct).await;
                    refresh_taskbar_indicator(&app_term).await;
                    check_queue_idle_shutdown(&app_term).await;
                    let st = app_term.state::<AppState>();
                    st.queue_notify.notify_one();
                });
            }
            let mut emitted_fname = fname_cb.clone();
            let real_size = if p.status == DownloadStatus::Completed {
                let sz = std::fs::metadata(&out_path_verify).ok().map(|m| m.len());
                let mut p_str = out_path_verify.to_string_lossy().into_owned();
                let mut in_vault = false;
                if save_vault_cb {
                    match tools::encrypt_path_to_vault_ex(&vm_cb, &out_path_verify, &vdir_cb, true) {
                        Ok(outcome) => {
                            speed_str = "Vault Locked".to_string();
                            emitted_fname = format!("🔐 {}", fname_cb);
                            in_vault = true;
                            p_str = outcome.entry.encrypted_path;
                        }
                        Err(e) => {
                            system::log_app_event(&app_dir_cb, "WARN", &format!("Auto-vault failed: {}", e));
                            speed_str = "Saved (Vault Locked)".into();
                        }
                    }
                }
                let _ = db_cb.update_download_metadata(&tid_cb, Some(&p_str), thumb_cb.as_deref(), in_vault);
                send_completion_notification(&app_cb, &app_dir_cb, "Download Complete", &emitted_fname);
                sz.or(p.total_bytes)
            } else {
                p.total_bytes
            };
            emit_progress(
                &app_cb,
                ProgressEventPayload {
                    task_id: tid_cb.clone(),
                    status: status_str.into(),
                    progress: if p.status == DownloadStatus::Completed { 100.0 } else { pct },
                    downloaded_str: format_bytes_human(p.downloaded_bytes),
                    total_str: p.total_bytes.map(format_bytes_human).unwrap_or_else(|| "...".into()),
                    speed: speed_str,
                    eta: "--".into(),
                    filename: Some(emitted_fname),
                    file_size: real_size,
                    error: if p.status == DownloadStatus::Failed {
                        Some("Direct stream download failed".into())
                    } else {
                        None
                    },
                },
            );
        });

        match state
            .download_engine
            .start_download(spec.target_url.clone(), None, out_path, progress_cb)
            .await
        {
            Ok(engine_id) => {
                // `start_download` only *spawns* the transfer: completion arrives through
                // the progress callback above. Hook the job's stop signal to the engine so
                // pause/cancel actually interrupts a direct HTTP download.
                let engine = Arc::clone(&state.download_engine);
                let mut stop_rx_direct = stop_rx;
                tauri::async_runtime::spawn(async move {
                    loop {
                        match stop_rx_direct.changed().await {
                            Ok(()) => {
                                if *stop_rx_direct.borrow() {
                                    let _ = engine.cancel_download(&engine_id).await;
                                    break;
                                }
                            }
                            Err(_) => break,
                        }
                    }
                });
            }
            Err(e) => {
                mark_job_terminal(&app, &tid, "failed", 0.0).await;
                emit_progress(
                    &app,
                    ProgressEventPayload {
                        task_id: tid.clone(),
                        status: "failed".into(),
                        progress: 0.0,
                        downloaded_str: "0 B".into(),
                        total_str: "--".into(),
                        speed: "Failed".into(),
                        eta: "--".into(),
                        filename: None,
                        file_size: None,
                        error: Some(e.to_string()),
                    },
                );
            }
        }
    }

    refresh_taskbar_indicator(&app).await;
    check_queue_idle_shutdown(&app).await;
    state.queue_notify.notify_one();
}

async fn is_job_pause_requested(app: &AppHandle, task_id: &str) -> bool {
    let state = app.state::<AppState>();
    let guard = state.jobs.lock().await;
    guard
        .get(task_id)
        .map(|j| j.stop_reason_pause)
        .unwrap_or(false)
}

async fn mark_job_terminal(app: &AppHandle, task_id: &str, status: &str, progress: f64) {
    let state = app.state::<AppState>();
    let mut guard = state.jobs.lock().await;
    if let Some(j) = guard.get_mut(task_id) {
        j.status = status.to_string();
        j.progress = progress;
        j.stop_tx = None;
    }
}

async fn check_queue_idle_shutdown(app: &AppHandle) {
    let state = app.state::<AppState>();
    let has_pending = {
        let jobs = state.jobs.lock().await;
        let q = state.queue_order.lock().await;
        !q.is_empty()
            || jobs
                .values()
                .any(|j| j.status == "queued" || j.status == "downloading" || j.status == "muxing")
    };
    if has_pending {
        return;
    }

    let auto_shutdown = {
        let mut sched = state.schedule.lock().await;
        let enabled = sched.auto_shutdown || settings::load_settings(&state.app_dir).shutdown_on_complete;
        if enabled {
            sched.auto_shutdown = false;
        }
        enabled
    };

    if auto_shutdown {
        let _ = system::schedule_system_shutdown(30);
        let _ = app.emit("shutdown-countdown", 30);
    }
}

async fn run_ytdlp_download(
    spec: DownloadJobSpec,
    downloads_dir: PathBuf,
    vault_manager: Arc<VaultManager>,
    vault_dir: PathBuf,
    app_dir: PathBuf,
    app: AppHandle,
    db: Arc<Database>,
    mut stop_rx: watch::Receiver<bool>,
) {
    let task_id = spec.task_id.clone();
    let app_settings = settings::load_settings(&app_dir);
    let ytdlp = youtube::find_binary("yt-dlp");
    let ffmpeg = youtube::find_binary("ffmpeg");

    let mut cmd = Command::new(&ytdlp);
    youtube::configure_subprocess(&mut cmd);

    let retries_str = app_settings.retries.to_string();
    let frags_str = app_settings.concurrent_fragments.to_string();

    // Windows-only sanitisation would mangle legitimate titles on macOS/Linux.
    #[cfg(target_os = "windows")]
    cmd.arg("--windows-filenames");

    cmd.current_dir(&downloads_dir)
        .arg("--no-playlist")
        .arg("--continue")
        .arg("--no-warnings")
        .arg("--no-mtime")
        .arg("--retries")
        .arg(&retries_str)
        .arg("--fragment-retries")
        .arg(&retries_str)
        .arg("-N")
        .arg(&frags_str)
        .arg("--newline")
        .arg("--progress")
        .arg("--progress-template")
        .arg("download:SILK_PROG|%(progress._percent_str)s|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress._speed_str)s|%(progress._eta_str)s");

    if ffmpeg.exists() {
        if let Some(dir) = ffmpeg.parent() {
            cmd.arg("--ffmpeg-location").arg(dir);
        }
    }

    let net_opts = build_ytdlp_net_opts(&app_dir);
    youtube::apply_network_opts(&mut cmd, &net_opts);

    if is_safe_rate_limit(&app_settings.speed_limit) {
        cmd.args(["--limit-rate", app_settings.speed_limit.trim()]);
    }

    let expected_ext = if spec.format_id == "yt-audio:mp3" {
        cmd.args(["-f", "bestaudio/best", "-x", "--audio-format", "mp3", "--audio-quality", "0"]);
        "mp3"
    } else if spec.format_id == "yt-audio:m4a" {
        cmd.args([
            "-f",
            "bestaudio[ext=m4a]/bestaudio/best",
            "-x",
            "--audio-format",
            "m4a",
            "--audio-quality",
            "0",
        ]);
        "m4a"
    } else {
        let sel = if is_safe_format_selector(&spec.format_id) {
            spec.format_id.as_str()
        } else {
            "bestvideo+bestaudio/best"
        };
        let merge_fmt = if spec.preferred_ext.eq_ignore_ascii_case("mkv") {
            "mkv"
        } else {
            "mp4"
        };
        cmd.args(["-f", sel, "--merge-output-format", merge_fmt]);
        if spec.embed_subs {
            cmd.args([
                "--write-subs",
                "--write-auto-subs",
                "--embed-subs",
                "--sub-langs",
                "en.*,en",
            ]);
        }
        merge_fmt
    };

    if spec.embed_thumbnail {
        cmd.args(["--embed-thumbnail", "--add-metadata"]);
    } else if spec.meta_title.is_some() || spec.meta_artist.is_some() {
        cmd.arg("--add-metadata");
    }

    // `--parse-metadata` takes a metadata *field* as FROM, so passing the user's literal
    // title there did nothing (or errored). Setting a literal is what --replace-in-metadata
    // is for.
    if let Some(ref mt) = spec.meta_title {
        cmd.args(["--replace-in-metadata", "title", ".*", mt]);
    }
    if let Some(ref ma) = spec.meta_artist {
        cmd.args(["--replace-in-metadata", "artist", ".*", ma]);
    }

    if spec.sponsorblock {
        cmd.args(["--sponsorblock-remove", "all"]);
    }
    if spec.embed_chapters {
        cmd.arg("--embed-chapters");
    }
    if spec.split_chapters {
        cmd.arg("--split-chapters");
    }

    if spec.clip_start.is_some() || spec.clip_end.is_some() {
        let start = spec.clip_start.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("0");
        let end = spec.clip_end.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("inf");
        cmd.args(["--download-sections", &format!("*{}-{}", start, end)]);
    }

    let template = downloads_dir.join(format!("{}.%(ext)s", spec.resolved_stem));

    cmd.arg("-o")
        .arg(&template)
        .arg(&spec.cleaned_url)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let msg = format!("Failed to start yt-dlp ({}): {}", ytdlp.display(), e);
            system::log_app_event(&app_dir, "ERROR", &msg);
            let _ = db.update_download_status(&task_id, DownloadStatus::Failed, Some(chrono::Utc::now()));
            mark_job_terminal(&app, &task_id, "failed", 0.0).await;
            emit_progress(
                &app,
                ProgressEventPayload {
                    task_id,
                    status: "failed".into(),
                    progress: 0.0,
                    downloaded_str: "0 B".into(),
                    total_str: "--".into(),
                    speed: "--".into(),
                    eta: "--".into(),
                    filename: None,
                    file_size: None,
                    error: Some(msg),
                },
            );
            return;
        }
    };

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let detected_path: Arc<Mutex<Option<PathBuf>>> = Arc::new(Mutex::new(None));
    let last_error: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let diag_lines: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));

    let app_out = app.clone();
    let tid_out = task_id.clone();
    let db_out = Arc::clone(&db);
    let path_out = Arc::clone(&detected_path);
    let err_out = Arc::clone(&last_error);
    let log_out = Arc::clone(&diag_lines);

    let out_handle = tokio::spawn(async move {
        if let Some(out) = stdout {
            let mut reader = BufReader::new(out);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let chunk = String::from_utf8_lossy(&buf);
                        for line in chunk.split(['\n', '\r']) {
                            if !line.trim().is_empty() && !line.trim().starts_with("SILK_PROG|") {
                                log_out.lock().await.push(line.trim().to_string());
                            }
                            handle_ytdlp_line(line, &tid_out, &app_out, &db_out, &path_out, &err_out).await;
                        }
                    }
                }
            }
        }
    });

    let app_err = app.clone();
    let tid_err = task_id.clone();
    let db_err = Arc::clone(&db);
    let path_err = Arc::clone(&detected_path);
    let err_err = Arc::clone(&last_error);
    let log_err = Arc::clone(&diag_lines);

    let err_handle = tokio::spawn(async move {
        if let Some(err) = stderr {
            let mut reader = BufReader::new(err);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let chunk = String::from_utf8_lossy(&buf);
                        for line in chunk.split(['\n', '\r']) {
                            if !line.trim().is_empty() && !line.trim().starts_with("SILK_PROG|") {
                                log_err.lock().await.push(format!("[stderr] {}", line.trim()));
                            }
                            handle_ytdlp_line(line, &tid_err, &app_err, &db_err, &path_err, &err_err).await;
                        }
                    }
                }
            }
        }
    });

    let mut stopped_by_user = false;
    let exit_status = tokio::select! {
        res = child.wait() => res,
        _ = stop_rx.changed() => {
            if *stop_rx.borrow() {
                stopped_by_user = true;
                let _ = child.kill().await;
            }
            child.wait().await
        }
    };

    let _ = out_handle.await;
    let _ = err_handle.await;

    if stopped_by_user {
        let is_pause = is_job_pause_requested(&app, &task_id).await;
        if is_pause {
            let _ = db.update_download_status(&task_id, DownloadStatus::Paused, None);
            mark_job_terminal(&app, &task_id, "paused", 0.0).await;
            emit_progress(
                &app,
                ProgressEventPayload {
                    task_id,
                    status: "paused".into(),
                    progress: 0.0,
                    downloaded_str: "Paused".into(),
                    total_str: "Resumable".into(),
                    speed: "Paused".into(),
                    eta: "--".into(),
                    filename: None,
                    file_size: None,
                    error: None,
                },
            );
        } else {
            let _ = db.update_download_status(&task_id, DownloadStatus::Cancelled, Some(chrono::Utc::now()));
            mark_job_terminal(&app, &task_id, "cancelled", 0.0).await;
            emit_progress(
                &app,
                ProgressEventPayload {
                    task_id,
                    status: "cancelled".into(),
                    progress: 0.0,
                    downloaded_str: "Cancelled".into(),
                    total_str: "--".into(),
                    speed: "--".into(),
                    eta: "--".into(),
                    filename: None,
                    file_size: None,
                    error: None,
                },
            );
        }
        return;
    }

    let ok = exit_status.map(|s| s.success()).unwrap_or(false);
    let chosen_path = resolve_output_file(
        detected_path.lock().await.clone(),
        &downloads_dir,
        &spec.resolved_stem,
        expected_ext,
    );

    if ok {
        if let Some(final_path) = chosen_path {
            let real_size = std::fs::metadata(&final_path).map(|m| m.len()).unwrap_or(0);
            if real_size > 0 {
                let real_name = final_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(&spec.resolved_stem)
                    .to_string();

                let mut final_speed = "Done".to_string();
                let mut display_name = real_name.clone();
                let mut in_vault = false;
                let mut saved_path_str = final_path.to_string_lossy().into_owned();

                if spec.save_to_vault {
                    match tools::encrypt_path_to_vault_ex(&vault_manager, &final_path, &vault_dir, true) {
                        Ok(outcome) => {
                            final_speed = "Vault Locked".to_string();
                            display_name = format!("🔐 {}", real_name);
                            in_vault = true;
                            saved_path_str = outcome.entry.encrypted_path;
                            if let Some(note) = outcome.shred_note {
                                system::log_app_event(&app_dir, "WARN", &format!("Auto-vault shred: {}", note));
                            }
                        }
                        Err(e) => {
                            system::log_app_event(&app_dir, "WARN", &format!("Auto-vault failed (unlock vault first): {}", e));
                            final_speed = "Saved (Vault Locked)".into();
                        }
                    }
                }

                let _ = db.update_download_metadata(
                    &task_id,
                    Some(&saved_path_str),
                    spec.thumbnail.as_deref(),
                    in_vault,
                );
                let _ = db.update_download_progress(&task_id, real_size, Some(real_size));
                let _ = db.update_download_status(&task_id, DownloadStatus::Completed, Some(chrono::Utc::now()));
                mark_job_terminal(&app, &task_id, "complete", 100.0).await;

                emit_progress(
                    &app,
                    ProgressEventPayload {
                        task_id: task_id.clone(),
                        status: "complete".into(),
                        progress: 100.0,
                        downloaded_str: format_bytes_human(real_size),
                        total_str: format_bytes_human(real_size),
                        speed: final_speed,
                        eta: "--".into(),
                        filename: Some(display_name.clone()),
                        file_size: Some(real_size),
                        error: None,
                    },
                );
                send_completion_notification(&app, &app_dir, "Download Complete", &display_name);
                return;
            }
        }
    }

    let err_msg = last_error
        .lock()
        .await
        .clone()
        .unwrap_or_else(|| "Download or muxing failed".into());

    let log_path = app_dir.join("last_download.log");
    let lines = diag_lines.lock().await;
    let log_body = format!(
        "URL: {}\nFormat: {}\nOutput template: {}\nError: {}\n\nLogs:\n{}\n",
        spec.cleaned_url,
        spec.format_id,
        template.display(),
        err_msg,
        lines.join("\n")
    );
    let _ = std::fs::write(log_path, log_body);
    system::log_app_event(&app_dir, "ERROR", &format!("Download failed ({}): {}", spec.cleaned_url, err_msg));

    let _ = db.update_download_status(&task_id, DownloadStatus::Failed, Some(chrono::Utc::now()));
    mark_job_terminal(&app, &task_id, "failed", 0.0).await;
    emit_progress(
        &app,
        ProgressEventPayload {
            task_id,
            status: "failed".into(),
            progress: 0.0,
            downloaded_str: "0 B".into(),
            total_str: "--".into(),
            speed: "Failed".into(),
            eta: "--".into(),
            filename: None,
            file_size: None,
            error: Some(err_msg),
        },
    );
}

fn ensure_unique_stem(dir: &Path, stem: &str, expected_ext: &str) -> String {
    let candidate = dir.join(format!("{}.{}", stem, expected_ext));
    if !candidate.exists() {
        return stem.to_string();
    }
    for i in 1..1000 {
        let next_stem = format!("{} ({})", stem, i);
        if !dir.join(format!("{}.{}", next_stem, expected_ext)).exists() {
            return next_stem;
        }
    }
    format!("{}_{}", stem, chrono::Utc::now().timestamp_millis())
}

fn resolve_output_file(
    detected: Option<PathBuf>,
    dir: &Path,
    stem: &str,
    expected_ext: &str,
) -> Option<PathBuf> {
    if let Some(p) = detected {
        if p.exists() && !p.to_string_lossy().ends_with(".part") {
            return Some(p);
        }
    }
    let primary = dir.join(format!("{}.{}", stem, expected_ext));
    if primary.exists() {
        return Some(primary);
    }
    for ext in ["mp4", "mkv", "webm", "mp3", "m4a", "opus"] {
        let p = dir.join(format!("{}.{}", stem, ext));
        if p.exists() {
            return Some(p);
        }
    }
    None
}

async fn handle_ytdlp_line(
    line: &str,
    task_id: &str,
    app: &AppHandle,
    db: &Arc<Database>,
    detected_path: &Arc<Mutex<Option<PathBuf>>>,
    last_error: &Arc<Mutex<Option<String>>>,
) {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return;
    }

    if let Some(rest) = trimmed.strip_prefix("SILK_PROG|") {
        let parts: Vec<&str> = rest.split('|').collect();
        if parts.len() >= 6 {
            let pct_num = parts[0]
                .trim()
                .trim_end_matches('%')
                .parse::<f64>()
                .unwrap_or(0.0)
                .clamp(0.0, 99.5);
            let dl_bytes = parts[1].trim().parse::<u64>().unwrap_or(0);
            let total_bytes = parts[2]
                .trim()
                .parse::<u64>()
                .ok()
                .or_else(|| parts[3].trim().parse::<u64>().ok());
            let speed_raw = parts[4].trim();
            let speed = if speed_raw == "NA" || speed_raw.is_empty() || speed_raw == "Unknown B/s" {
                "...".to_string()
            } else {
                speed_raw.to_string()
            };
            let eta_raw = parts[5].trim();
            let eta = if eta_raw == "NA" || eta_raw.is_empty() || eta_raw == "Unknown" {
                "--".to_string()
            } else {
                eta_raw.to_string()
            };

            {
                let state = app.state::<AppState>();
                if let Ok(mut guard) = state.jobs.try_lock() {
                    if let Some(j) = guard.get_mut(task_id) {
                        j.progress = pct_num;
                    }
                }
            }
            let _ = db.update_download_progress(task_id, dl_bytes, total_bytes);
            refresh_taskbar_indicator(app).await;

            emit_progress(
                app,
                ProgressEventPayload {
                    task_id: task_id.to_string(),
                    status: "downloading".into(),
                    progress: pct_num,
                    downloaded_str: format_bytes_human(dl_bytes),
                    total_str: total_bytes.map(format_bytes_human).unwrap_or_else(|| "...".into()),
                    speed,
                    eta,
                    filename: None,
                    file_size: total_bytes,
                    error: None,
                },
            );
        }
        return;
    }

    if let Some(idx) = trimmed.find("[Merger] Merging formats into \"") {
        let rest = &trimmed[idx + "[Merger] Merging formats into \"".len()..];
        if let Some(end_q) = rest.rfind('"') {
            let p = PathBuf::from(&rest[..end_q]);
            let fname = p.file_name().and_then(|n| n.to_str()).map(|s| s.to_string());
            *detected_path.lock().await = Some(p);
            emit_progress(
                app,
                ProgressEventPayload {
                    task_id: task_id.to_string(),
                    status: "muxing".into(),
                    progress: 99.0,
                    downloaded_str: "Muxing audio & video...".into(),
                    total_str: "Finalizing".into(),
                    speed: "FFmpeg".into(),
                    eta: "00:01".into(),
                    filename: fname,
                    file_size: None,
                    error: None,
                },
            );
        }
        return;
    }

    if let Some(rest) = trimmed.strip_prefix("[ExtractAudio] Destination: ") {
        let p = PathBuf::from(rest.trim());
        *detected_path.lock().await = Some(p);
        emit_progress(
            app,
            ProgressEventPayload {
                task_id: task_id.to_string(),
                status: "muxing".into(),
                progress: 99.0,
                downloaded_str: "Converting audio...".into(),
                total_str: "Finalizing".into(),
                speed: "FFmpeg".into(),
                eta: "00:01".into(),
                filename: None,
                file_size: None,
                error: None,
            },
        );
        return;
    }

    if let Some(rest) = trimmed.strip_prefix("[download] Destination: ") {
        let p = PathBuf::from(rest.trim());
        let mut guard = detected_path.lock().await;
        if guard.is_none() {
            *guard = Some(p);
        }
        return;
    }

    if trimmed.starts_with("ERROR:") {
        *last_error.lock().await = Some(trimmed.trim_start_matches("ERROR:").trim().to_string());
    }
}

#[tauri::command]
async fn cancel_download(task_id: String, state: State<'_, AppState>) -> CmdResult<()> {
    {
        let mut q = state.queue_order.lock().await;
        q.retain(|id| id != &task_id);
    }
    let mut jobs = state.jobs.lock().await;
    if let Some(job) = jobs.get_mut(&task_id) {
        job.stop_reason_pause = false;
        if let Some(tx) = &job.stop_tx {
            let _ = tx.send(true);
        } else {
            job.status = "cancelled".into();
        }
    }
    let _ = state
        .db
        .update_download_status(&task_id, DownloadStatus::Cancelled, Some(chrono::Utc::now()));
    Ok(())
}

#[tauri::command]
async fn pause_download(task_id: String, app: AppHandle, state: State<'_, AppState>) -> CmdResult<()> {
    let mut was_queued_only = false;
    {
        let mut q = state.queue_order.lock().await;
        if q.iter().any(|id| id == &task_id) {
            q.retain(|id| id != &task_id);
            was_queued_only = true;
        }
    }

    let mut jobs = state.jobs.lock().await;
    if let Some(job) = jobs.get_mut(&task_id) {
        job.stop_reason_pause = true;
        if was_queued_only || job.stop_tx.is_none() {
            job.status = "paused".into();
            let _ = state.db.update_download_status(&task_id, DownloadStatus::Paused, None);
            emit_progress(
                &app,
                ProgressEventPayload {
                    task_id,
                    status: "paused".into(),
                    progress: job.progress,
                    downloaded_str: "Paused".into(),
                    total_str: "Resumable".into(),
                    speed: "Paused".into(),
                    eta: "--".into(),
                    filename: None,
                    file_size: None,
                    error: None,
                },
            );
        } else if let Some(tx) = &job.stop_tx {
            let _ = tx.send(true);
        }
    }
    Ok(())
}

#[tauri::command]
async fn resume_download(task_id: String, app: AppHandle, state: State<'_, AppState>) -> CmdResult<()> {
    {
        let mut jobs = state.jobs.lock().await;
        let Some(job) = jobs.get_mut(&task_id) else {
            return Err("Task not found in session queue.".into());
        };
        job.status = "queued".into();
        job.stop_reason_pause = false;
        job.stop_tx = None;
    }
    {
        let mut q = state.queue_order.lock().await;
        if !q.contains(&task_id) {
            q.push_back(task_id.clone());
        }
    }
    let _ = state.db.update_download_status(&task_id, DownloadStatus::Queued, None);
    emit_progress(
        &app,
        ProgressEventPayload {
            task_id,
            status: "queued".into(),
            progress: 0.0,
            downloaded_str: "Resuming...".into(),
            total_str: "Queued".into(),
            speed: "Waiting".into(),
            eta: "--".into(),
            filename: None,
            file_size: None,
            error: None,
        },
    );
    state.queue_notify.notify_one();
    Ok(())
}

#[tauri::command]
async fn retry_download(task_id: String, app: AppHandle, state: State<'_, AppState>) -> CmdResult<String> {
    let exists_in_jobs = state.jobs.lock().await.contains_key(&task_id);
    if exists_in_jobs {
        resume_download(task_id.clone(), app, state).await?;
        return Ok(task_id);
    }

    // Reconstruct from DB history record
    let record = state
        .db
        .get_download(&task_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Download record not found".to_string())?;

    let ext = if record.media_type == MediaType::Audio {
        "mp3".to_string()
    } else {
        "mp4".to_string()
    };
    let new_id = format!("silk_retry_{}", chrono::Utc::now().timestamp_millis());
    let fmt = if record.media_type == MediaType::Audio {
        Some("yt-audio:mp3".into())
    } else {
        Some("bestvideo+bestaudio/best".into())
    };
    start_download(
        new_id,
        record.url,
        fmt,
        None,
        format!("{}.{}", sanitize_filename_stem(&record.title), ext),
        Some(record.title),
        Some(record.platform.to_string()),
        Some(record.quality),
        Some(ext),
        record.thumbnail,
        None,
        None,
        None,
        // Do not force thumbnail embedding on retry: `start_download` defaults to off
        // and an unnecessary `--embed-thumbnail` can fail on formats that reject artwork.
        None,
        Some(false),
        None,
        None,
        None,
        None,
        None,
        app,
        state,
    )
    .await
}

#[tauri::command]
async fn move_queue_item(task_id: String, direction: String, state: State<'_, AppState>) -> CmdResult<Vec<String>> {
    let mut q = state.queue_order.lock().await;
    if let Some(pos) = q.iter().position(|x| x == &task_id) {
        if direction == "up" && pos > 0 {
            q.swap(pos, pos - 1);
        } else if direction == "down" && pos + 1 < q.len() {
            q.swap(pos, pos + 1);
        }
    }
    Ok(q.iter().cloned().collect())
}

#[tauri::command]
async fn pause_all_downloads(app: AppHandle, state: State<'_, AppState>) -> CmdResult<()> {
    state.schedule.lock().await.paused_all = true;
    let ids: Vec<String> = {
        let jobs = state.jobs.lock().await;
        jobs.iter()
            .filter(|(_, j)| j.status == "downloading" || j.status == "muxing" || j.status == "queued")
            .map(|(id, _)| id.clone())
            .collect()
    };
    for id in ids {
        let mut jobs = state.jobs.lock().await;
        if let Some(j) = jobs.get_mut(&id) {
            j.stop_reason_pause = true;
            if let Some(tx) = &j.stop_tx {
                let _ = tx.send(true);
            } else {
                j.status = "paused".into();
                emit_progress(
                    &app,
                    ProgressEventPayload {
                        task_id: id.clone(),
                        status: "paused".into(),
                        progress: j.progress,
                        downloaded_str: "Paused".into(),
                        total_str: "Resumable".into(),
                        speed: "Paused".into(),
                        eta: "--".into(),
                        filename: None,
                        file_size: None,
                        error: None,
                    },
                );
            }
        }
    }
    Ok(())
}

#[tauri::command]
async fn resume_all_downloads(app: AppHandle, state: State<'_, AppState>) -> CmdResult<()> {
    state.schedule.lock().await.paused_all = false;
    let paused_ids: Vec<String> = {
        let mut jobs = state.jobs.lock().await;
        let mut ids = Vec::new();
        for (id, j) in jobs.iter_mut() {
            if j.status == "paused" {
                j.status = "queued".into();
                j.stop_reason_pause = false;
                j.stop_tx = None;
                ids.push(id.clone());
            }
        }
        ids
    };
    {
        let mut q = state.queue_order.lock().await;
        for id in &paused_ids {
            if !q.contains(id) {
                q.push_back(id.clone());
            }
            emit_progress(
                &app,
                ProgressEventPayload {
                    task_id: id.clone(),
                    status: "queued".into(),
                    progress: 0.0,
                    downloaded_str: "Queued".into(),
                    total_str: "Waiting".into(),
                    speed: "Waiting".into(),
                    eta: "--".into(),
                    filename: None,
                    file_size: None,
                    error: None,
                },
            );
        }
    }
    state.queue_notify.notify_one();
    Ok(())
}

#[tauri::command]
async fn set_queue_schedule(
    start_at_ms: Option<i64>,
    auto_shutdown: bool,
    state: State<'_, AppState>,
) -> CmdResult<()> {
    {
        let mut sched = state.schedule.lock().await;
        sched.start_at_ms = start_at_ms;
        sched.auto_shutdown = auto_shutdown;
    }
    state.queue_notify.notify_one();
    Ok(())
}

#[tauri::command]
fn abort_shutdown() -> CmdResult<()> {
    system::abort_system_shutdown()
}

#[tauri::command]
fn get_history(state: State<'_, AppState>) -> CmdResult<Vec<DownloadRecord>> {
    state.db.list_downloads(None).map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_history_entry(id: String, state: State<'_, AppState>) -> CmdResult<()> {
    state.db.delete_download(&id).map_err(|e| e.to_string())
}

#[tauri::command]
fn clear_history(state: State<'_, AppState>) -> CmdResult<()> {
    state.db.clear_downloads().map_err(|e| e.to_string())
}

#[tauri::command]
async fn export_history(format: String, state: State<'_, AppState>) -> CmdResult<Option<String>> {
    let records = state.db.list_downloads(None).map_err(|e| e.to_string())?;
    let is_csv = format.eq_ignore_ascii_case("csv");
    let ext = if is_csv { "csv" } else { "json" };

    let picked = rfd::AsyncFileDialog::new()
        .set_title("Export Silk Save Download History")
        .set_file_name(format!("silksave_history.{}", ext))
        .add_filter(if is_csv { "CSV File" } else { "JSON File" }, &[ext])
        .save_file()
        .await;
    let Some(file) = picked else {
        return Ok(None);
    };

    let content = if is_csv {
        let mut out = String::from("id,title,platform,media_type,quality,status,file_size,url,file_path,created_at\n");
        let csv_esc = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
        for r in records {
            out.push_str(&format!(
                "{},{},{},{:?},{},{:?},{},{},{},{}\n",
                csv_esc(&r.id),
                csv_esc(&r.title),
                csv_esc(&r.platform.to_string()),
                r.media_type,
                csv_esc(&r.quality),
                r.status,
                r.file_size.unwrap_or(0),
                csv_esc(&r.url),
                csv_esc(r.file_path.as_deref().unwrap_or("")),
                csv_esc(&r.created_at.to_rfc3339())
            ));
        }
        out
    } else {
        serde_json::to_string_pretty(&records).map_err(|e| e.to_string())?
    };

    let path = file.path().to_path_buf();
    std::fs::write(&path, content).map_err(|e| e.to_string())?;
    Ok(Some(path.to_string_lossy().into_owned()))
}

#[tauri::command]
fn get_vault_entries(state: State<'_, AppState>) -> CmdResult<Vec<VaultEntry>> {
    state.vault_manager.list_entries().map_err(|e| e.to_string())
}

#[tauri::command]
fn open_downloads_folder(state: State<'_, AppState>) -> CmdResult<String> {
    let downloads_dir = settings::resolve_downloads_dir(&state.app_dir);
    std::fs::create_dir_all(&downloads_dir).map_err(|e| e.to_string())?;

    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(&downloads_dir)
            .spawn()
            .map_err(|e| format!("Failed to open Explorer: {}", e))?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&downloads_dir)
            .spawn()
            .map_err(|e| format!("Failed to open Finder: {}", e))?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(&downloads_dir)
            .spawn()
            .map_err(|e| format!("Failed to open file manager: {}", e))?;
    }

    Ok(downloads_dir.to_string_lossy().into_owned())
}

#[tauri::command]
fn open_saved_file(
    filename: String,
    reveal: bool,
    explicit_path: Option<String>,
    state: State<'_, AppState>,
) -> CmdResult<()> {
    let target = if let Some(ep) = explicit_path.filter(|s| !s.trim().is_empty()) {
        PathBuf::from(ep)
    } else {
        let downloads_dir = settings::resolve_downloads_dir(&state.app_dir);
        let clean_name = filename.trim_start_matches("🔐 ").trim();
        let safe_name = Path::new(clean_name)
            .file_name()
            .ok_or_else(|| "Invalid filename".to_string())?;
        downloads_dir.join(safe_name)
    };

    if !target.exists() {
        return Err("File not found in configured Downloads folder".into());
    }

    #[cfg(target_os = "windows")]
    {
        if reveal {
            std::process::Command::new("explorer")
                .arg(format!("/select,{}", target.display()))
                .spawn()
                .map_err(|e| format!("Failed to open Explorer: {}", e))?;
        } else {
            // `cmd /C start` re-parses its command line, so a title like "Rock & Roll.mp4"
            // was split into two commands and never opened. Explorer takes a plain path.
            std::process::Command::new("explorer")
                .arg(&target)
                .spawn()
                .map_err(|e| format!("Failed to open file: {}", e))?;
        }
    }
    Ok(())
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> CmdResult<settings::AppSettings> {
    Ok(settings::load_settings(&state.app_dir))
}

#[tauri::command]
fn save_settings(
    new_settings: settings::AppSettings,
    state: State<'_, AppState>,
) -> CmdResult<settings::AppSettings> {
    settings::persist_settings(&state.app_dir, &new_settings)?;
    state.queue_notify.notify_one();
    Ok(new_settings)
}

#[tauri::command]
async fn pick_download_folder(state: State<'_, AppState>) -> CmdResult<Option<String>> {
    let current = settings::resolve_downloads_dir(&state.app_dir);
    let handle = rfd::AsyncFileDialog::new()
        .set_directory(&current)
        .set_title("Choose Silk Save Download Folder")
        .pick_folder()
        .await;
    Ok(handle.map(|f| f.path().to_string_lossy().into_owned()))
}

#[tauri::command]
async fn pick_cookies_file() -> CmdResult<Option<String>> {
    let handle = rfd::AsyncFileDialog::new()
        .set_title("Select Netscape cookies.txt File")
        .add_filter("Cookies Text", &["txt"])
        .pick_file()
        .await;
    Ok(handle.map(|f| f.path().to_string_lossy().into_owned()))
}

#[tauri::command]
async fn pick_urls_txt() -> CmdResult<Vec<String>> {
    let handle = rfd::AsyncFileDialog::new()
        .set_title("Import Batch URLs (.txt)")
        .add_filter("Text Files", &["txt"])
        .pick_file()
        .await;
    let Some(file) = handle else {
        return Ok(Vec::new());
    };
    let text = std::fs::read_to_string(file.path()).map_err(|e| e.to_string())?;
    let urls = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && (l.starts_with("http://") || l.starts_with("https://")))
        .map(|l| l.to_string())
        .collect();
    Ok(urls)
}

#[tauri::command]
async fn pick_media_file() -> CmdResult<Option<tools::PickedMediaFile>> {
    let handle = rfd::AsyncFileDialog::new()
        .set_title("Select Media File")
        .add_filter(
            "Media Files",
            &["mp4", "mkv", "webm", "mov", "avi", "flv", "mp3", "m4a", "flac", "wav", "aac", "ogg"],
        )
        .pick_file()
        .await;
    let Some(file) = handle else {
        return Ok(None);
    };
    let path = file.path().to_path_buf();
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("media")
        .to_string();
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let duration_secs = tools::probe_duration_secs(&path).await;
    Ok(Some(tools::PickedMediaFile {
        path: path.to_string_lossy().into_owned(),
        name,
        size,
        duration_secs,
    }))
}

#[tauri::command]
async fn pick_media_files() -> CmdResult<Vec<tools::PickedMediaFile>> {
    let handles = rfd::AsyncFileDialog::new()
        .set_title("Select Media Files for Batch / Merge")
        .add_filter(
            "Media Files",
            &["mp4", "mkv", "webm", "mov", "avi", "flv", "mp3", "m4a", "flac", "wav", "aac", "ogg"],
        )
        .pick_files()
        .await;
    let Some(files) = handles else {
        return Ok(Vec::new());
    };
    let mut out = Vec::with_capacity(files.len());
    for f in files {
        let path = f.path().to_path_buf();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("media")
            .to_string();
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let duration_secs = tools::probe_duration_secs(&path).await;
        out.push(tools::PickedMediaFile {
            path: path.to_string_lossy().into_owned(),
            name,
            size,
            duration_secs,
        });
    }
    Ok(out)
}

#[tauri::command]
async fn detect_hw_encoders() -> CmdResult<tools::HwEncoderInfo> {
    Ok(tools::detect_hw_encoders().await)
}

#[tauri::command]
async fn convert_media(
    task_id: String,
    input_path: String,
    target_format: String,
    bitrate_kbps: Option<u32>,
    trim_start: Option<String>,
    trim_end: Option<String>,
    hw_accel: Option<bool>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> CmdResult<()> {
    let in_path = PathBuf::from(&input_path);
    if !in_path.exists() {
        return Err("Selected input file no longer exists.".into());
    }
    let out_dir = settings::resolve_downloads_dir(&state.app_dir);
    let s = settings::load_settings(&state.app_dir);
    let opts = tools::ConvertOptions {
        target_format,
        bitrate_kbps,
        trim_start,
        trim_end,
        hw_accel: hw_accel.unwrap_or(s.converter_hw_accel),
    };
    tokio::spawn(async move {
        tools::run_ffmpeg_convert(task_id, in_path, out_dir, opts, app).await;
    });
    Ok(())
}

#[tauri::command]
async fn merge_media(
    task_id: String,
    input_paths: Vec<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> CmdResult<()> {
    let paths: Vec<PathBuf> = input_paths.into_iter().map(PathBuf::from).collect();
    for p in &paths {
        if !p.exists() {
            return Err(format!("Missing input file: {}", p.display()));
        }
    }
    let out_dir = settings::resolve_downloads_dir(&state.app_dir);
    tokio::spawn(async move {
        tools::run_ffmpeg_merge(task_id, paths, out_dir, app).await;
    });
    Ok(())
}

#[tauri::command]
async fn encrypt_to_vault(
    file_path: Option<String>,
    delete_original: bool,
    state: State<'_, AppState>,
) -> CmdResult<tools::VaultAddOutcome> {
    let chosen_path = if let Some(p) = file_path.filter(|s| !s.trim().is_empty()) {
        PathBuf::from(p)
    } else {
        let picked = rfd::AsyncFileDialog::new()
            .set_title("Select File to Encrypt into SILK Vault")
            .pick_file()
            .await
            .ok_or_else(|| "No file selected".to_string())?;
        picked.path().to_path_buf()
    };
    let vm = Arc::clone(&state.vault_manager);
    let vdir = state.vault_dir.clone();
    let src_for_work = chosen_path.clone();
    let outcome = tokio::task::spawn_blocking(move || {
        tools::encrypt_path_to_vault_ex(&vm, &src_for_work, &vdir, delete_original)
    })
    .await
    .map_err(|e| e.to_string())??;

    if outcome.shredded {
        let src_str = chosen_path.to_string_lossy().into_owned();
        let _ = state
            .db
            .mark_vaulted_by_file_path(&src_str, &outcome.entry.encrypted_path);
    }
    Ok(outcome)
}

#[tauri::command]
fn encrypt_saved_download_to_vault(
    filename: String,
    delete_original: bool,
    state: State<'_, AppState>,
) -> CmdResult<tools::VaultAddOutcome> {
    let downloads_dir = settings::resolve_downloads_dir(&state.app_dir);
    let clean_name = filename.trim_start_matches("🔐 ").trim();
    let safe_name = Path::new(clean_name)
        .file_name()
        .ok_or_else(|| "Invalid filename".to_string())?;
    let source = downloads_dir.join(safe_name);
    let outcome = tools::encrypt_path_to_vault_ex(
        &state.vault_manager,
        &source,
        &state.vault_dir,
        delete_original,
    )?;
    if outcome.shredded {
        let src_str = source.to_string_lossy().into_owned();
        let _ = state
            .db
            .mark_vaulted_by_file_path(&src_str, &outcome.entry.encrypted_path);
    }
    Ok(outcome)
}

#[tauri::command]
async fn decrypt_vault_entry(
    id: String,
    open_after: bool,
    state: State<'_, AppState>,
) -> CmdResult<String> {
    let entries = state.vault_manager.list_entries().map_err(|e| e.to_string())?;
    let entry = entries
        .into_iter()
        .find(|e| e.id == id)
        .ok_or_else(|| "Vault entry not found".to_string())?;

    let target_path = if open_after {
        let preview_dir = vault_security::preview_dir(&state.app_dir);
        let _ = std::fs::create_dir_all(&preview_dir);
        // Never trust a stored name as a path component: keep only the file name.
        let safe_name = Path::new(&entry.original_name)
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty())
            .unwrap_or("silk-preview");
        preview_dir.join(safe_name)
    } else {
        let picked = rfd::AsyncFileDialog::new()
            .set_title("Export Decrypted File")
            .set_file_name(&entry.original_name)
            .save_file()
            .await
            .ok_or_else(|| "Export cancelled".to_string())?;
        picked.path().to_path_buf()
    };

    state
        .vault_manager
        .decrypt_file(&entry, &target_path)
        .map_err(|e| e.to_string())?;

    #[cfg(target_os = "windows")]
    if open_after {
        std::process::Command::new("explorer")
            .arg(&target_path)
            .spawn()
            .map_err(|e| format!("Failed to open decrypted file: {}", e))?;
    }

    Ok(target_path.to_string_lossy().into_owned())
}

#[tauri::command]
fn get_vault_status(state: State<'_, AppState>) -> CmdResult<vault_security::VaultStatusPayload> {
    Ok(vault_security::get_vault_status(&state.app_dir, &state.vault_manager))
}

#[tauri::command]
fn unlock_vault(pin: String, state: State<'_, AppState>) -> CmdResult<vault_security::UnlockVaultResult> {
    vault_security::unlock_with_pin(&state.app_dir, &state.vault_manager, &pin)
}

#[tauri::command]
fn lock_vault(state: State<'_, AppState>) -> CmdResult<()> {
    state.vault_manager.lock();
    vault_security::cleanup_vault_preview(&state.app_dir);
    Ok(())
}

#[tauri::command]
fn change_vault_pin(old_pin: String, new_pin: String, state: State<'_, AppState>) -> CmdResult<()> {
    vault_security::change_pin(&state.app_dir, &old_pin, &new_pin)
}

#[tauri::command]
fn recover_vault(
    recovery_key: String,
    new_pin: String,
    state: State<'_, AppState>,
) -> CmdResult<Vec<VaultEntry>> {
    vault_security::recover_with_key(&state.app_dir, &state.vault_manager, &recovery_key, &new_pin)
}

#[tauri::command]
async fn export_vault_backup(state: State<'_, AppState>) -> CmdResult<Option<String>> {
    let picked = rfd::AsyncFileDialog::new()
        .set_title("Export Encrypted Vault Backup")
        .set_file_name(format!("SilkSave_Vault_Backup_{}.silkvault", chrono::Utc::now().format("%Y%m%d")))
        .add_filter("SILK Vault Archive", &["silkvault"])
        .save_file()
        .await;
    let Some(file) = picked else {
        return Ok(None);
    };
    let p = file.path().to_path_buf();
    let count = vault_security::export_vault_archive(&state.app_dir, &state.vault_manager, &p)?;
    Ok(Some(format!("{} ({} files)", p.display(), count)))
}

#[tauri::command]
async fn import_vault_backup(state: State<'_, AppState>) -> CmdResult<usize> {
    let picked = rfd::AsyncFileDialog::new()
        .set_title("Import Encrypted Vault Backup")
        .add_filter("SILK Vault Archive", &["silkvault"])
        .pick_file()
        .await
        .ok_or_else(|| "Import cancelled".to_string())?;
    vault_security::import_vault_archive(&state.app_dir, &state.vault_dir, &state.vault_manager, picked.path())
}

#[tauri::command]
async fn sniff_streams(
    url: String,
    state: State<'_, AppState>,
) -> CmdResult<Vec<tools::SniffedStream>> {
    tools::sniff_page_streams(&state.http_client, &url).await
}

#[tauri::command]
fn open_sniffer_browser(url: String, app: AppHandle) -> CmdResult<()> {
    tools::launch_sniffer_webview(&app, &url)
}

#[tauri::command]
fn delete_vault_entry(id: String, state: State<'_, AppState>) -> CmdResult<()> {
    state.vault_manager.delete_entry(&id).map_err(|e| e.to_string())
}

#[tauri::command]
fn open_vault_folder(state: State<'_, AppState>) -> CmdResult<String> {
    std::fs::create_dir_all(&state.vault_dir).map_err(|e| e.to_string())?;
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(&state.vault_dir)
            .spawn()
            .map_err(|e| format!("Failed to open Explorer: {}", e))?;
    }
    Ok(state.vault_dir.to_string_lossy().into_owned())
}

#[tauri::command]
async fn check_system_tools() -> CmdResult<system::SystemToolsStatus> {
    Ok(system::check_system_tools().await)
}

#[tauri::command]
async fn update_ytdlp(state: State<'_, AppState>) -> CmdResult<system::ToolUpdateResult> {
    let res = system::update_ytdlp().await?;
    system::log_app_event(&state.app_dir, "INFO", &format!("yt-dlp update check: {}", res.version));
    Ok(res)
}

#[tauri::command]
async fn check_app_update(app: AppHandle) -> CmdResult<AppUpdateStatus> {
    let current = app.package_info().version.to_string();
    let Ok(updater) = app.updater() else {
        return Ok(AppUpdateStatus {
            update_available: false,
            current_version: current,
            latest_version: None,
            notes: None,
            message: "Updater service is not active in this build.".into(),
        });
    };

    match updater.check().await {
        Ok(Some(update)) => Ok(AppUpdateStatus {
            update_available: true,
            current_version: current,
            latest_version: Some(update.version.clone()),
            notes: update.body.clone(),
            message: format!("Update {} available!", update.version),
        }),
        Ok(None) => Ok(AppUpdateStatus {
            update_available: false,
            current_version: current.clone(),
            latest_version: Some(current),
            notes: None,
            message: "You are on the latest Silk Save release.".into(),
        }),
        Err(e) => Ok(AppUpdateStatus {
            update_available: false,
            current_version: current,
            latest_version: None,
            notes: None,
            message: format!("No remote release feed reachable ({}).", e),
        }),
    }
}

#[tauri::command]
async fn export_logs(state: State<'_, AppState>) -> CmdResult<Option<String>> {
    let picked = rfd::AsyncFileDialog::new()
        .set_title("Export Silk Save Diagnostic Logs")
        .set_file_name("silksave_diagnostics.log")
        .add_filter("Log Files", &["log", "txt"])
        .save_file()
        .await;
    let Some(file) = picked else {
        return Ok(None);
    };
    system::export_diagnostic_logs(&state.app_dir, file.path())?;
    Ok(Some(file.path().to_string_lossy().into_owned()))
}

#[tauri::command]
fn log_frontend_error(message: String, state: State<'_, AppState>) -> CmdResult<()> {
    let s = settings::load_settings(&state.app_dir);
    if s.telemetry_opt_in {
        system::log_app_event(&state.app_dir, "UI_ERR", &message);
    }
    Ok(())
}

#[tauri::command]
fn register_protocol_handler() -> CmdResult<()> {
    system::register_silksave_protocol()
}

#[tauri::command]
async fn get_pending_deep_link(state: State<'_, AppState>) -> CmdResult<Option<String>> {
    Ok(state.pending_deep_link.lock().await.take())
}

#[derive(Serialize)]
struct VaultPreviewPayload {
    data_base64: String,
    mime: String,
    name: String,
}

#[tauri::command]
async fn preview_vault_entry_in_memory(
    id: String,
    state: State<'_, AppState>,
) -> CmdResult<VaultPreviewPayload> {
    use base64::Engine as _;
    let entries = state.vault_manager.list_entries().map_err(|e| e.to_string())?;
    let entry = entries
        .into_iter()
        .find(|e| e.id == id)
        .ok_or_else(|| "Vault entry not found".to_string())?;

    if entry.file_size > 256 * 1024 * 1024 {
        return Err("File exceeds 256 MB in-memory preview limit. Use Export or Open instead.".into());
    }

    let bytes = state
        .vault_manager
        .decrypt_to_bytes(&entry)
        .map_err(|e| e.to_string())?;

    let ext = Path::new(&entry.original_name)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    let mime = match ext.as_str() {
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "m4a" | "aac" => "audio/mp4",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "ogg" | "opus" => "audio/ogg",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => "application/octet-stream",
    }
    .to_string();

    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Ok(VaultPreviewPayload {
        data_base64: b64,
        mime,
        name: entry.original_name,
    })
}

#[tauri::command]
fn save_queue_item(id: String, payload_json: String, state: State<'_, AppState>) -> CmdResult<()> {
    state
        .db
        .upsert_queue_item(&id, &payload_json)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_saved_queue_item(id: String, state: State<'_, AppState>) -> CmdResult<()> {
    state.db.remove_queue_item(&id).map_err(|e| e.to_string())
}

#[tauri::command]
fn clear_saved_queue(state: State<'_, AppState>) -> CmdResult<()> {
    state.db.clear_queue_items().map_err(|e| e.to_string())
}

#[tauri::command]
fn get_saved_queue(state: State<'_, AppState>) -> CmdResult<Vec<String>> {
    let rows = state.db.list_queue_items().map_err(|e| e.to_string())?;
    Ok(rows.into_iter().map(|(_, json)| json).collect())
}

#[tauri::command]
fn get_watchlist(state: State<'_, AppState>) -> CmdResult<Vec<snapsave_core::db::WatchlistEntry>> {
    state.db.list_watchlist().map_err(|e| e.to_string())
}

#[tauri::command]
async fn add_watchlist_item(
    url: String,
    title: Option<String>,
    quality: String,
    is_audio: bool,
    state: State<'_, AppState>,
) -> CmdResult<snapsave_core::db::WatchlistEntry> {
    let trimmed = url.trim().to_string();
    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        return Err("Enter a valid http:// or https:// channel or playlist URL".into());
    }
    let resolved_title = match title.filter(|t| !t.trim().is_empty()) {
        Some(t) => t,
        None => {
            if let Ok(pl) = extract_playlist(trimmed.clone(), state.clone()).await {
                pl.title
            } else {
                trimmed.clone()
            }
        }
    };
    let entry = snapsave_core::db::WatchlistEntry {
        id: uuid::Uuid::new_v4().to_string(),
        url: trimmed,
        title: resolved_title,
        quality,
        is_audio,
        last_synced_at: None,
        seen_urls: Vec::new(),
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    state.db.upsert_watchlist(&entry).map_err(|e| e.to_string())?;
    Ok(entry)
}

#[tauri::command]
fn remove_watchlist_item(id: String, state: State<'_, AppState>) -> CmdResult<()> {
    state.db.delete_watchlist(&id).map_err(|e| e.to_string())
}

#[derive(Serialize)]
struct WatchlistSyncResult {
    entry: snapsave_core::db::WatchlistEntry,
    new_items: Vec<snapsave_core::models::PlaylistEntry>,
}

#[tauri::command]
async fn sync_watchlist_item(
    id: String,
    state: State<'_, AppState>,
) -> CmdResult<WatchlistSyncResult> {
    let list = state.db.list_watchlist().map_err(|e| e.to_string())?;
    let mut item = list
        .into_iter()
        .find(|w| w.id == id)
        .ok_or_else(|| "Watchlist item not found".to_string())?;

    let pl = extract_playlist(item.url.clone(), state.clone()).await?;
    let seen_set: std::collections::HashSet<String> = item.seen_urls.iter().cloned().collect();
    let mut new_items = Vec::new();
    for entry in pl.entries {
        if !seen_set.contains(&entry.url) {
            item.seen_urls.push(entry.url.clone());
            new_items.push(entry);
        }
    }
    if item.title == item.url && !pl.title.trim().is_empty() {
        item.title = pl.title;
    }
    item.last_synced_at = Some(chrono::Utc::now().to_rfc3339());
    state.db.upsert_watchlist(&item).map_err(|e| e.to_string())?;
    Ok(WatchlistSyncResult {
        entry: item,
        new_items,
    })
}

#[tauri::command]
async fn generate_subtitles(file_path: String, language: Option<String>) -> CmdResult<String> {
    let src = PathBuf::from(&file_path);
    if !src.exists() {
        return Err("Source media file not found".into());
    }
    let parent = src
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    let stem = src
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("subtitles");
    let srt_out = parent.join(format!("{}.srt", stem));

    // 1. Try local `whisper` CLI if installed on PATH
    let mut whisper_cmd = tokio::process::Command::new("whisper");
    whisper_cmd
        .arg(&src)
        .arg("--model")
        .arg("base")
        .arg("--output_format")
        .arg("srt")
        .arg("--output_dir")
        .arg(&parent);
    if let Some(lang) = language.filter(|l| !l.trim().is_empty() && l != "auto") {
        whisper_cmd.arg("--language").arg(lang);
    }
    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        whisper_cmd.creation_flags(CREATE_NO_WINDOW);
    }

    if let Ok(out) = whisper_cmd.output().await {
        if out.status.success() && srt_out.exists() {
            return Ok(srt_out.to_string_lossy().into_owned());
        }
    }

    // 2. Fallback: extract embedded subtitle stream with bundled FFmpeg
    let ffmpeg = snapsave_core::extractors::youtube::find_binary("ffmpeg");
    let mut ff_cmd = tokio::process::Command::new(ffmpeg);
    ff_cmd
        .arg("-y")
        .arg("-i")
        .arg(&src)
        .arg("-map")
        .arg("0:s:0")
        .arg(&srt_out);
    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        ff_cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let ff_out = ff_cmd
        .output()
        .await
        .map_err(|e| format!("Failed to run FFmpeg: {}", e))?;
    if ff_out.status.success() && srt_out.exists() {
        return Ok(srt_out.to_string_lossy().into_owned());
    }

    Err("No embedded subtitle stream found, and local `whisper` CLI was not detected on PATH. Install OpenAI Whisper (`pip install openai-whisper`) for AI speech-to-SRT captions.".into())
}

fn setup_tray_icon(app: &tauri::App) -> tauri::Result<()> {
    let show_item = MenuItem::with_id(app, "show", "Show Silk Save", true, None::<&str>)?;
    let pause_item = MenuItem::with_id(app, "pause_all", "Pause Active Downloads", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", "Quit Silk Save", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show_item, &pause_item, &quit_item])?;

    let mut builder = TrayIconBuilder::new()
        .tooltip("Silk Save — Media Workstation")
        .menu(&menu)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => {
                if let Some(win) = app.get_webview_window("main") {
                    let _ = win.show();
                    let _ = win.unminimize();
                    let _ = win.set_focus();
                }
            }
            "pause_all" => {
                let app_h = app.clone();
                tauri::async_runtime::spawn(async move {
                    let st = app_h.state::<AppState>();
                    let _ = pause_all_downloads(app_h.clone(), st).await;
                });
            }
            "quit" => {
                let st = app.state::<AppState>();
                vault_security::cleanup_vault_preview(&st.app_dir);
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let app = tray.app_handle();
                if let Some(win) = app.get_webview_window("main") {
                    let _ = win.show();
                    let _ = win.unminimize();
                    let _ = win.set_focus();
                }
            }
        });

    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }

    builder.build(app)?;
    Ok(())
}

fn resolve_app_dir() -> PathBuf {
    // `std::env::var` returns Ok("") for a variable that is set but empty (common in
    // service/CI sessions). Treating that as valid produced a *relative* path, so the
    // database and vault landed in whatever the working directory happened to be.
    let non_empty = |key: &str| {
        std::env::var(key)
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };

    if let Some(base) = non_empty("APPDATA") {
        return base.join("SilkSave");
    }

    #[cfg(target_os = "windows")]
    if let Some(profile) = non_empty("USERPROFILE") {
        return profile.join("AppData").join("Roaming").join("SilkSave");
    }

    #[cfg(not(target_os = "windows"))]
    if let Some(home) = non_empty("HOME") {
        return home
            .join(".local")
            .join("share")
            .join("SilkSave");
    }

    // Last resort: keep data next to the executable rather than in the CWD.
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("SilkSave")))
        .unwrap_or_else(|| PathBuf::from("SilkSave"))
}

fn main() {
    let app_dir = resolve_app_dir();
    let _ = std::fs::create_dir_all(&app_dir);

    system::install_panic_hook(app_dir.clone());
    system::log_app_event(&app_dir, "INFO", "Starting Silk Save Workstation");
    vault_security::cleanup_vault_preview(&app_dir);

    let db_path = app_dir.join("snapsave.db");
    let vault_dir = app_dir.join("vault");
    let _ = std::fs::create_dir_all(&vault_dir);

    let db = match Database::new(&db_path.to_string_lossy()) {
        Ok(db) => Arc::new(db),
        Err(first_err) => {
            // A locked or corrupted database must not turn into a silent no-launch:
            // `windows_subsystem = "windows"` hides the panic entirely.
            let backup = app_dir.join(format!(
                "snapsave.db.corrupt-{}",
                chrono::Utc::now().timestamp()
            ));
            let _ = std::fs::rename(&db_path, &backup);
            match Database::new(&db_path.to_string_lossy()) {
                Ok(db) => {
                    system::log_app_event(
                        &app_dir,
                        "WARN",
                        &format!(
                            "Database could not be opened ({}); started fresh, previous file kept at {}",
                            first_err,
                            backup.display()
                        ),
                    );
                    Arc::new(db)
                }
                Err(second_err) => {
                    let msg = format!(
                        "Silk Save could not open its database.\n\n{}\n\nFolder: {}\nPrevious file: {}",
                        second_err,
                        app_dir.display(),
                        backup.display()
                    );
                    system::log_app_event(&app_dir, "FATAL", &msg);
                    let _ = rfd::MessageDialog::new()
                        .set_title("Silk Save cannot start")
                        .set_description(&msg)
                        .set_level(rfd::MessageLevel::Error)
                        .show();
                    std::process::exit(1);
                }
            }
        }
    };

    if let Ok(n) = db.reconcile_interrupted() {
        if n > 0 {
            system::log_app_event(
                &app_dir,
                "INFO",
                &format!("Marked {} interrupted download(s) from a previous run as failed", n),
            );
        }
    }
    let download_engine = Arc::new(DownloadEngine::new());
    let vault_manager = Arc::new(VaultManager::new_locked(Arc::clone(&db)));

    let http_client = reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36")
        .cookie_store(true)
        .build()
        .expect("Failed to build HTTP client");

    let startup_deep_link = std::env::args()
        .skip(1)
        .find_map(|arg| system::parse_silksave_protocol_url(&arg));

    let state = AppState {
        db,
        download_engine,
        extractors: ExtractorRegistry::new(),
        http_client,
        vault_manager,
        vault_dir,
        app_dir: app_dir.clone(),
        jobs: Arc::new(Mutex::new(HashMap::new())),
        queue_order: Arc::new(Mutex::new(VecDeque::new())),
        queue_notify: Arc::new(Notify::new()),
        schedule: Arc::new(Mutex::new(ScheduleControl::default())),
        pending_deep_link: Arc::new(Mutex::new(startup_deep_link)),
    };

    let app_dir_exit = app_dir.clone();

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.show();
                let _ = win.unminimize();
                let _ = win.set_focus();
            }
            for arg in argv.into_iter().skip(1) {
                if let Some(target_url) = system::parse_silksave_protocol_url(&arg) {
                    let _ = app.emit("deep-link-url", target_url);
                    break;
                }
            }
        }))
        .manage(state)
        .setup(|app| {
            let _ = setup_tray_icon(app);
            let _ = system::register_silksave_protocol();
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                spawn_queue_coordinator(handle).await;
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main" {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    let st = window.app_handle().state::<AppState>();
                    let s = settings::load_settings(&st.app_dir);
                    if s.minimize_to_tray {
                        api.prevent_close();
                        let _ = window.hide();
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            extract_info,
            extract_playlist,
            check_duplicate_url,
            get_disk_space,
            start_download,
            cancel_download,
            pause_download,
            resume_download,
            retry_download,
            move_queue_item,
            pause_all_downloads,
            resume_all_downloads,
            set_queue_schedule,
            abort_shutdown,
            get_history,
            delete_history_entry,
            clear_history,
            export_history,
            get_vault_entries,
            get_vault_status,
            open_downloads_folder,
            open_saved_file,
            unlock_vault,
            lock_vault,
            change_vault_pin,
            recover_vault,
            export_vault_backup,
            import_vault_backup,
            delete_vault_entry,
            open_vault_folder,
            get_settings,
            save_settings,
            pick_download_folder,
            pick_cookies_file,
            pick_urls_txt,
            pick_media_file,
            pick_media_files,
            detect_hw_encoders,
            convert_media,
            merge_media,
            encrypt_to_vault,
            encrypt_saved_download_to_vault,
            decrypt_vault_entry,
            sniff_streams,
            open_sniffer_browser,
            check_system_tools,
            update_ytdlp,
            check_app_update,
            export_logs,
            log_frontend_error,
            register_protocol_handler,
            get_pending_deep_link,
            preview_vault_entry_in_memory,
            save_queue_item,
            remove_saved_queue_item,
            clear_saved_queue,
            get_saved_queue,
            get_watchlist,
            add_watchlist_item,
            remove_watchlist_item,
            sync_watchlist_item,
            generate_subtitles
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    app.run(move |_app_handle, event| {
        if let RunEvent::Exit = event {
            vault_security::cleanup_vault_preview(&app_dir_exit);
        }
    });
}
