use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use reqwest::Client;
use serde_json::Value;
use tokio::process::Command;

use crate::models::*;
use super::Extractor;

pub struct YouTubeExtractor;

impl YouTubeExtractor {
    pub fn new() -> Self {
        Self
    }
}

impl Default for YouTubeExtractor {
    fn default() -> Self {
        Self::new()
    }
}

/// Detailed format info extending `MediaFormat` with codec and frame rate metadata
#[derive(Debug, Clone)]
pub struct DetailedFormat {
    pub format: MediaFormat,
    pub codec: String,
    pub fps: Option<u32>,
}

/// Detailed extraction result for desktop UI and diagnostics
#[derive(Debug, Clone)]
pub struct DetailedMediaInfo {
    pub info: MediaInfo,
    pub formats: Vec<DetailedFormat>,
}

/// Locate a bundled or system CLI tool (`yt-dlp`, `ffmpeg`, `ffprobe`)
pub fn find_binary(name: &str) -> PathBuf {
    let exe_name = if cfg!(target_os = "windows") {
        format!("{}.exe", name)
    } else {
        name.to_string()
    };

    let mut candidates: Vec<PathBuf> = Vec::new();

    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            candidates.push(exe_dir.join("bin").join(&exe_name));
            candidates.push(exe_dir.join(&exe_name));
            candidates.push(exe_dir.join("resources").join("bin").join(&exe_name));
            candidates.push(exe_dir.join("_up_").join("bin").join(&exe_name));
            if let Some(parent) = exe_dir.parent() {
                candidates.push(parent.join("bin").join(&exe_name));
                candidates.push(parent.join("Resources").join("bin").join(&exe_name));
            }
        }
    }

    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("bin").join(&exe_name));
        candidates.push(cwd.join("src-tauri").join("bin").join(&exe_name));
        candidates.push(cwd.join("desktop").join("src-tauri").join("bin").join(&exe_name));
        candidates.push(cwd.join("../desktop/src-tauri/bin").join(&exe_name));
    }

    let manifest_bin = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../desktop/src-tauri/bin")
        .join(&exe_name);
    candidates.push(manifest_bin);

    for path in candidates {
        if path.exists() {
            return path;
        }
    }

    PathBuf::from(exe_name)
}

/// Apply Windows CREATE_NO_WINDOW flag and UTF-8 Python stdio defaults
pub fn configure_subprocess(cmd: &mut Command) {
    cmd.stdin(std::process::Stdio::null())
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8");
    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
}

/// Check if URL points to YouTube (videos, shorts, music, or playlists)
pub fn is_youtube_url(url: &str) -> bool {
    let lower = url.to_lowercase();
    lower.contains("youtube.com/")
        || lower.contains("youtu.be/")
        || lower.contains("youtube-nocookie.com/")
}

/// Check if URL explicitly points to a playlist page or contains a list query param
pub fn is_pure_playlist_url(url: &str) -> bool {
    if let Ok(parsed) = url::Url::parse(url) {
        let path = parsed.path().to_lowercase();
        let has_list = parsed.query_pairs().any(|(k, v)| k == "list" && !v.is_empty());
        let has_video = parsed.query_pairs().any(|(k, v)| k == "v" && !v.is_empty());
        if path.starts_with("/playlist") && has_list {
            return true;
        }
        if has_list && !has_video && !path.starts_with("/shorts") && !parsed.host_str().unwrap_or("").contains("youtu.be") {
            return true;
        }
    }
    false
}

/// Check if URL contains a playlist `list=` query parameter (even on watch links)
pub fn has_playlist_param(url: &str) -> bool {
    if let Ok(parsed) = url::Url::parse(url) {
        return parsed.query_pairs().any(|(k, v)| k == "list" && !v.is_empty());
    }
    false
}

fn friendly_codec(raw: &str) -> (&'static str, &'static str) {
    let lower = raw.to_lowercase();
    if lower.starts_with("avc1") || lower.contains("h264") {
        ("H.264 / AVC", "mp4")
    } else if lower.starts_with("vp9") || lower.starts_with("vp09") {
        ("VP9", "mkv")
    } else if lower.starts_with("av01") {
        ("AV1", "mkv")
    } else if lower.starts_with("hev1") || lower.starts_with("hvc1") || lower.contains("hevc") {
        ("H.265 / HEVC", "mp4")
    } else if lower.starts_with("mp4a") {
        ("AAC", "m4a")
    } else if lower.contains("opus") {
        ("Opus", "m4a")
    } else {
        ("H.264 / Video", "mp4")
    }
}

fn quality_label_for_height(height: u32, fps: Option<u32>) -> String {
    let base = match height {
        h if h >= 4320 => "4320p 8K".to_string(),
        h if h >= 2160 => "2160p 4K".to_string(),
        h if h >= 1440 => "1440p 2K".to_string(),
        h if h >= 1080 => "1080p Full HD".to_string(),
        h if h >= 720 => "720p HD".to_string(),
        h if h >= 480 => "480p SD".to_string(),
        h if h >= 360 => "360p SD".to_string(),
        h => format!("{}p", h),
    };
    if let Some(f) = fps {
        if f >= 50 {
            return format!("{} {}fps", base, f);
        }
    }
    base
}

fn estimate_size_bytes(fmt: &Value, duration_secs: Option<u64>) -> Option<u64> {
    if let Some(sz) = fmt["filesize"].as_u64() {
        if sz > 0 {
            return Some(sz);
        }
    }
    if let Some(sz) = fmt["filesize_approx"].as_u64() {
        if sz > 0 {
            return Some(sz);
        }
    }
    if let (Some(tbr), Some(dur)) = (fmt["tbr"].as_f64(), duration_secs) {
        if tbr > 0.0 && dur > 0 {
            let bytes = ((tbr * 1000.0) / 8.0) * (dur as f64);
            return Some(bytes.round() as u64);
        }
    }
    None
}

/// Optional cookies & proxy configuration passed to yt-dlp extraction.
#[derive(Debug, Clone, Default)]
pub struct YtDlpNetworkOpts {
    pub cookies_file: Option<String>,
    pub cookies_browser: Option<String>,
    pub proxy_url: Option<String>,
}

/// Apply optional cookies/proxy arguments onto a `yt-dlp` command safely.
pub fn apply_network_opts(cmd: &mut Command, opts: &YtDlpNetworkOpts) {
    if let Some(cf) = opts.cookies_file.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if Path::new(cf).exists() {
            cmd.arg("--cookies").arg(cf);
        }
    } else if let Some(browser) = opts.cookies_browser.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if matches!(browser, "chrome" | "edge" | "firefox" | "brave" | "opera" | "vivaldi") {
            cmd.arg("--cookies-from-browser").arg(browser);
        }
    }
    if let Some(proxy) = opts.proxy_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if proxy.starts_with("http://") || proxy.starts_with("https://") || proxy.starts_with("socks5://") {
            cmd.arg("--proxy").arg(proxy);
        }
    }
}

/// Run `yt-dlp --no-playlist --dump-single-json` to extract all real resolutions up to 4K/8K
pub async fn extract_detailed_with_platform(
    url: &str,
    platform_hint: Platform,
) -> Result<DetailedMediaInfo> {
    extract_detailed_with_options(url, platform_hint, &YtDlpNetworkOpts::default()).await
}

/// Run `yt-dlp --no-playlist --dump-single-json` with optional cookies & proxy settings
pub async fn extract_detailed_with_options(
    url: &str,
    platform_hint: Platform,
    net_opts: &YtDlpNetworkOpts,
) -> Result<DetailedMediaInfo> {
    let ytdlp = find_binary("yt-dlp");
    let ffmpeg = find_binary("ffmpeg");

    let mut cmd = Command::new(&ytdlp);
    configure_subprocess(&mut cmd);
    cmd.arg("--no-playlist")
        .arg("--dump-single-json")
        .arg("--no-warnings")
        .arg("--skip-download");

    if ffmpeg.exists() {
        if let Some(dir) = ffmpeg.parent() {
            cmd.arg("--ffmpeg-location").arg(dir);
        }
    }

    apply_network_opts(&mut cmd, net_opts);
    cmd.arg(url);

    let output = cmd.output().await.map_err(|e| {
        SnapSaveError::ExtractionFailed(format!(
            "Failed to launch yt-dlp ({}): {}",
            ytdlp.display(),
            e
        ))
    })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = stderr
            .lines()
            .filter(|l| !l.trim().is_empty())
            .last()
            .unwrap_or("yt-dlp failed to analyze URL");
        return Err(SnapSaveError::ExtractionFailed(msg.to_string()));
    }

    let json: Value = serde_json::from_slice(&output.stdout).map_err(|e| {
        SnapSaveError::ExtractionFailed(format!("Invalid JSON from yt-dlp: {}", e))
    })?;

    let title = json["title"]
        .as_str()
        .unwrap_or("Untitled Video")
        .to_string();

    let thumbnail = json["thumbnail"]
        .as_str()
        .map(|s| s.to_string())
        .or_else(|| {
            json["thumbnails"]
                .as_array()
                .and_then(|arr| arr.last())
                .and_then(|t| t["url"].as_str())
                .map(|s| s.to_string())
        });

    let author = json["uploader"]
        .as_str()
        .or_else(|| json["channel"].as_str())
        .map(|s| s.to_string());

    let duration = json["duration"].as_f64().map(|d| d.round() as u64);
    let webpage_url = json["webpage_url"]
        .as_str()
        .unwrap_or(url)
        .to_string();

    let raw_formats = json["formats"].as_array().cloned().unwrap_or_default();

    // Find best audio stream metrics for size & bitrate estimation
    let mut best_audio_abr: f64 = 128.0;
    let mut best_audio_bytes: u64 = 0;
    let mut best_m4a_abr: f64 = 128.0;
    let mut best_m4a_bytes: u64 = 0;

    for f in &raw_formats {
        let vcodec = f["vcodec"].as_str().unwrap_or("none");
        let acodec = f["acodec"].as_str().unwrap_or("none");
        if vcodec == "none" && acodec != "none" {
            let abr = f["abr"].as_f64().or_else(|| f["tbr"].as_f64()).unwrap_or(0.0);
            let sz = estimate_size_bytes(f, duration).unwrap_or(0);
            if abr >= best_audio_abr || best_audio_bytes == 0 {
                best_audio_abr = abr.max(best_audio_abr);
                if sz > 0 {
                    best_audio_bytes = sz;
                }
            }
            if f["ext"].as_str() == Some("m4a") && (abr >= best_m4a_abr || best_m4a_bytes == 0) {
                best_m4a_abr = abr.max(best_m4a_abr);
                if sz > 0 {
                    best_m4a_bytes = sz;
                }
            }
        }
    }

    if best_audio_bytes == 0 {
        if let Some(dur) = duration {
            best_audio_bytes = ((128.0 * 1000.0 / 8.0) * dur as f64) as u64;
        }
    }
    if best_m4a_bytes == 0 {
        best_m4a_bytes = best_audio_bytes;
    }

    // Group best video stream per height (144p -> 4320p)
    #[derive(Clone)]
    struct Candidate<'a> {
        fmt: &'a Value,
        score: i64,
    }

    let mut by_height: BTreeMap<u32, Candidate> = BTreeMap::new();

    for f in &raw_formats {
        let vcodec = f["vcodec"].as_str().unwrap_or("none");
        if vcodec == "none" {
            continue;
        }
        let height = match f["height"].as_u64() {
            Some(h) if h >= 144 => h as u32,
            _ => continue,
        };
        let fmt_id = match f["format_id"].as_str() {
            Some(id) => id,
            None => continue,
        };
        if fmt_id.starts_with("sb") {
            continue; // skip storyboards
        }

        let fps = f["fps"].as_f64().unwrap_or(30.0);
        let tbr = f["tbr"].as_f64().or_else(|| f["vbr"].as_f64()).unwrap_or(0.0);
        let protocol = f["protocol"].as_str().unwrap_or("");
        let lower_vc = vcodec.to_lowercase();

        // Strongly prefer direct HTTPS DASH streams over chunked HLS (m3u8) for fast, reliable downloads
        let proto_score: i64 = if protocol == "https" || protocol == "http" {
            50_000
        } else {
            0
        };
        let fps_score: i64 = if fps >= 50.0 { 10_000 } else { 0 };
        let codec_score: i64 = if height <= 1080 {
            if lower_vc.starts_with("avc1") || lower_vc.contains("h264") {
                5_000
            } else if lower_vc.starts_with("vp9") || lower_vc.starts_with("vp09") {
                3_000
            } else {
                1_000
            }
        } else if lower_vc.starts_with("vp9") || lower_vc.starts_with("vp09") {
            5_000
        } else if lower_vc.starts_with("av01") {
            3_500
        } else {
            2_000
        };
        let bitrate_score = (tbr as i64).clamp(0, 999);
        let score = proto_score + fps_score + codec_score + bitrate_score;

        let replace = match by_height.get(&height) {
            None => true,
            Some(prev) => score > prev.score,
        };
        if replace {
            by_height.insert(height, Candidate { fmt: f, score });
        }
    }

    let mut detailed_formats: Vec<DetailedFormat> = Vec::new();

    // Highest resolution first (4K, 2K, 1080p, 720p, ...)
    for (&height, cand) in by_height.iter().rev() {
        let f = cand.fmt;
        let raw_id = f["format_id"].as_str().unwrap_or("best");
        let vcodec = f["vcodec"].as_str().unwrap_or("avc1");
        let acodec = f["acodec"].as_str().unwrap_or("none");
        let width = f["width"].as_u64().map(|w| w as u32);
        let fps = f["fps"].as_f64().map(|x| x.round() as u32);
        let vbr = f["vbr"].as_f64().or_else(|| f["tbr"].as_f64()).unwrap_or(0.0);

        let (codec_label, default_ext) = friendly_codec(vcodec);
        let file_ext = if default_ext == "mp4" {
            "mp4".to_string()
        } else {
            "mkv".to_string()
        };

        let video_bytes = estimate_size_bytes(f, duration);
        let est_total_bytes = match video_bytes {
            Some(vb) if acodec == "none" => Some(vb + best_audio_bytes),
            Some(vb) => Some(vb),
            None => None,
        };

        let combined_kbps = if acodec == "none" {
            (vbr + best_audio_abr).round() as u32
        } else {
            vbr.round() as u32
        };

        // Explicit format selector ensures exact chosen resolution + audio muxing
        let format_selector = if acodec == "none" {
            if file_ext == "mp4" {
                format!(
                    "{}+bestaudio[ext=m4a]/{}+bestaudio/bestvideo[height={}]+bestaudio/best[height<={}]",
                    raw_id, raw_id, height, height
                )
            } else {
                format!(
                    "{}+bestaudio/bestvideo[height={}]+bestaudio/best[height<={}]",
                    raw_id, height, height
                )
            }
        } else {
            format!("{}/best[height<={}]", raw_id, height)
        };

        detailed_formats.push(DetailedFormat {
            format: MediaFormat {
                format_id: format_selector,
                url: webpage_url.clone(),
                quality: quality_label_for_height(height, fps),
                media_type: MediaType::Video,
                file_ext,
                file_size: est_total_bytes,
                width,
                height: Some(height),
                bitrate: if combined_kbps > 0 { Some(combined_kbps) } else { None },
            },
            codec: codec_label.to_string(),
            fps,
        });
    }

    // Fallback if a platform returned a single combined format without `height`
    if detailed_formats.is_empty() {
        let ext = json["ext"].as_str().unwrap_or("mp4").to_string();
        let est_size = estimate_size_bytes(&json, duration);
        detailed_formats.push(DetailedFormat {
            format: MediaFormat {
                format_id: "bestvideo+bestaudio/best".to_string(),
                url: webpage_url.clone(),
                quality: "Best Available".to_string(),
                media_type: MediaType::Video,
                file_ext: if ext == "webm" { "mkv".into() } else { "mp4".into() },
                file_size: est_size,
                width: json["width"].as_u64().map(|w| w as u32),
                height: json["height"].as_u64().map(|h| h as u32),
                bitrate: None,
            },
            codec: "Auto Mux".to_string(),
            fps: None,
        });
    }

    // Add extracted audio options (MP3 320kbps + M4A AAC)
    let mp3_est = duration
        .map(|d| ((320.0 * 1000.0 / 8.0) * d as f64).round() as u64)
        .or(Some(best_audio_bytes));

    detailed_formats.push(DetailedFormat {
        format: MediaFormat {
            format_id: "yt-audio:mp3".to_string(),
            url: webpage_url.clone(),
            quality: "320 kbps Studio".to_string(),
            media_type: MediaType::Audio,
            file_ext: "mp3".to_string(),
            file_size: mp3_est,
            width: None,
            height: None,
            bitrate: Some(320),
        },
        codec: "MP3 (LAME)".to_string(),
        fps: None,
    });

    detailed_formats.push(DetailedFormat {
        format: MediaFormat {
            format_id: "yt-audio:m4a".to_string(),
            url: webpage_url.clone(),
            quality: format!("{} kbps HQ", best_m4a_abr.round() as u32),
            media_type: MediaType::Audio,
            file_ext: "m4a".to_string(),
            file_size: if best_m4a_bytes > 0 { Some(best_m4a_bytes) } else { None },
            width: None,
            height: None,
            bitrate: Some(best_m4a_abr.round() as u32),
        },
        codec: "M4A / AAC".to_string(),
        fps: None,
    });

    let formats: Vec<MediaFormat> = detailed_formats.iter().map(|d| d.format.clone()).collect();

    Ok(DetailedMediaInfo {
        info: MediaInfo {
            platform: platform_hint,
            original_url: webpage_url,
            title,
            thumbnail,
            author,
            duration,
            formats,
        },
        formats: detailed_formats,
    })
}

/// Extract flattened entries from a YouTube playlist URL
pub async fn extract_playlist(url: &str) -> Result<PlaylistInfo> {
    extract_playlist_with_options(url, &YtDlpNetworkOpts::default()).await
}

/// Extract flattened entries from a YouTube playlist URL with optional cookies & proxy settings
pub async fn extract_playlist_with_options(url: &str, net_opts: &YtDlpNetworkOpts) -> Result<PlaylistInfo> {
    let ytdlp = find_binary("yt-dlp");

    let mut cmd = Command::new(&ytdlp);
    configure_subprocess(&mut cmd);
    cmd.arg("--flat-playlist")
        .arg("--dump-single-json")
        .arg("--no-warnings")
        .arg("--skip-download");
    apply_network_opts(&mut cmd, net_opts);
    cmd.arg(url);

    let output = cmd.output().await.map_err(|e| {
        SnapSaveError::ExtractionFailed(format!(
            "Failed to launch yt-dlp ({}): {}",
            ytdlp.display(),
            e
        ))
    })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = stderr
            .lines()
            .filter(|l| !l.trim().is_empty())
            .last()
            .unwrap_or("yt-dlp failed to fetch playlist");
        return Err(SnapSaveError::ExtractionFailed(msg.to_string()));
    }

    let json: Value = serde_json::from_slice(&output.stdout).map_err(|e| {
        SnapSaveError::ExtractionFailed(format!("Invalid playlist JSON from yt-dlp: {}", e))
    })?;

    let playlist_title = json["title"]
        .as_str()
        .unwrap_or("YouTube Playlist")
        .to_string();
    let uploader = json["uploader"]
        .as_str()
        .or_else(|| json["channel"].as_str())
        .map(|s| s.to_string());

    let raw_entries = json["entries"].as_array().cloned().unwrap_or_default();
    let mut entries = Vec::new();

    for (idx, item) in raw_entries.iter().enumerate() {
        let title = item["title"]
            .as_str()
            .unwrap_or("Untitled Video")
            .to_string();
        if title == "[Deleted video]" || title == "[Private video]" {
            continue;
        }
        let id = item["id"].as_str().unwrap_or("").to_string();
        let entry_url = item["url"]
            .as_str()
            .map(|u| {
                if u.starts_with("http://") || u.starts_with("https://") {
                    u.to_string()
                } else {
                    format!("https://www.youtube.com/watch?v={}", u)
                }
            })
            .or_else(|| {
                if !id.is_empty() {
                    Some(format!("https://www.youtube.com/watch?v={}", id))
                } else {
                    None
                }
            });

        let Some(video_url) = entry_url else {
            continue;
        };

        let duration = item["duration"].as_f64().map(|d| d.round() as u64);
        let thumbnail = item["thumbnails"]
            .as_array()
            .and_then(|arr| arr.last())
            .and_then(|t| t["url"].as_str())
            .map(|s| s.to_string())
            .or_else(|| {
                if !id.is_empty() {
                    Some(format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", id))
                } else {
                    None
                }
            });
        let item_uploader = item["uploader"]
            .as_str()
            .or_else(|| item["channel"].as_str())
            .map(|s| s.to_string());

        entries.push(PlaylistEntry {
            index: idx + 1,
            id,
            title,
            url: video_url,
            duration,
            thumbnail,
            uploader: item_uploader,
        });
    }

    if entries.is_empty() {
        return Err(SnapSaveError::ExtractionFailed(
            "Playlist contains no downloadable videos".into(),
        ));
    }

    let entry_count = entries.len();
    Ok(PlaylistInfo {
        platform: Platform::YouTube,
        title: playlist_title,
        uploader,
        url: url.to_string(),
        entry_count,
        entries,
    })
}

#[async_trait::async_trait]
impl Extractor for YouTubeExtractor {
    fn platform(&self) -> Platform {
        Platform::YouTube
    }

    fn can_handle(&self, url: &str) -> bool {
        is_youtube_url(url)
    }

    async fn extract(&self, _client: &Client, url: &str) -> Result<MediaInfo> {
        let detailed = extract_detailed_with_platform(url, Platform::YouTube).await?;
        Ok(detailed.info)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_youtube_url_detection() {
        assert!(is_youtube_url("https://www.youtube.com/watch?v=ICYTZWCy4I8"));
        assert!(is_youtube_url("https://youtu.be/ICYTZWCy4I8"));
        assert!(is_youtube_url("https://music.youtube.com/watch?v=ICYTZWCy4I8"));
        assert!(!is_youtube_url("https://www.tiktok.com/@user/video/123"));
    }

    #[test]
    fn test_playlist_url_detection() {
        assert!(is_pure_playlist_url("https://www.youtube.com/playlist?list=PL1234567890"));
        assert!(!is_pure_playlist_url("https://www.youtube.com/watch?v=ICYTZWCy4I8&list=PL1234567890"));
        assert!(has_playlist_param("https://www.youtube.com/watch?v=ICYTZWCy4I8&list=PL1234567890"));
        assert!(!has_playlist_param("https://www.youtube.com/watch?v=ICYTZWCy4I8"));
    }

    #[test]
    fn test_quality_labels() {
        assert_eq!(quality_label_for_height(4320, Some(60)), "4320p 8K 60fps");
        assert_eq!(quality_label_for_height(2160, Some(24)), "2160p 4K");
        assert_eq!(quality_label_for_height(1440, Some(60)), "1440p 2K 60fps");
        assert_eq!(quality_label_for_height(1080, Some(30)), "1080p Full HD");
        assert_eq!(quality_label_for_height(720, None), "720p HD");
    }

    #[test]
    fn test_bundled_binaries_found() {
        let ytdlp = find_binary("yt-dlp");
        let ffmpeg = find_binary("ffmpeg");
        assert!(ytdlp.exists(), "yt-dlp binary should exist at {:?}", ytdlp);
        assert!(ffmpeg.exists(), "ffmpeg binary should exist at {:?}", ffmpeg);
    }
}
