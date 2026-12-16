use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use regex::Regex;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::watch;

use snapsave_core::db::Database;
use snapsave_core::extractors::youtube;
use snapsave_core::models::{DownloadStatus, MediaType, VaultEntry};
use snapsave_core::vault::{secure_delete_file, VaultManager};

#[derive(Serialize)]
pub struct PickedMediaFile {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub duration_secs: Option<f64>,
}

#[derive(Clone, Serialize)]
pub struct ConvertProgressPayload {
    pub task_id: String,
    pub status: String, // "converting" | "complete" | "failed"
    pub progress: f64,
    pub output_filename: Option<String>,
    pub output_path: Option<String>,
    pub file_size: Option<u64>,
    pub error: Option<String>,
}

#[derive(Clone, Serialize)]
pub struct SniffedStream {
    pub url: String,
    pub stream_type: String,
    pub quality: String,
    pub source: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct HwEncoderInfo {
    pub h264_nvenc: bool,
    pub h264_qsv: bool,
    pub h264_amf: bool,
    pub hevc_nvenc: bool,
    pub hevc_qsv: bool,
    pub hevc_amf: bool,
    pub summary: String,
}

pub struct ConvertOptions {
    pub target_format: String,
    pub bitrate_kbps: Option<u32>,
    pub trim_start: Option<String>,
    pub trim_end: Option<String>,
    pub hw_accel: bool,
}

pub async fn probe_duration_secs(path: &Path) -> Option<f64> {
    let ffprobe = youtube::find_binary("ffprobe");
    let mut cmd = Command::new(ffprobe);
    youtube::configure_subprocess(&mut cmd);
    cmd.args([
        "-v",
        "error",
        "-show_entries",
        "format=duration",
        "-of",
        "default=noprint_wrappers=1:nokey=1",
    ])
    .arg(path)
    .stdout(Stdio::piped())
    .stderr(Stdio::null());

    let output = cmd.output().await.ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|d| *d > 0.0)
}

pub async fn detect_hw_encoders() -> HwEncoderInfo {
    let ffmpeg = youtube::find_binary("ffmpeg");
    let mut cmd = Command::new(ffmpeg);
    youtube::configure_subprocess(&mut cmd);
    cmd.args(["-hide_banner", "-encoders"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    let text = match cmd.output().await {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).to_string(),
        _ => String::new(),
    };

    let h264_nvenc = text.contains("h264_nvenc");
    let h264_qsv = text.contains("h264_qsv");
    let h264_amf = text.contains("h264_amf");
    let hevc_nvenc = text.contains("hevc_nvenc");
    let hevc_qsv = text.contains("hevc_qsv");
    let hevc_amf = text.contains("hevc_amf");

    let mut available = Vec::new();
    if h264_nvenc || hevc_nvenc {
        available.push("NVIDIA NVENC");
    }
    if h264_qsv || hevc_qsv {
        available.push("Intel QSV");
    }
    if h264_amf || hevc_amf {
        available.push("AMD AMF");
    }

    let summary = if available.is_empty() {
        "CPU Software (x264/x265)".to_string()
    } else {
        available.join(", ")
    };

    HwEncoderInfo {
        h264_nvenc,
        h264_qsv,
        h264_amf,
        hevc_nvenc,
        hevc_qsv,
        hevc_amf,
        summary,
    }
}

fn is_safe_time_spec(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty() && t.len() <= 20 && t.chars().all(|c| c.is_ascii_digit() || c == ':' || c == '.')
}

pub async fn run_ffmpeg_convert(
    task_id: String,
    input_path: PathBuf,
    output_dir: PathBuf,
    opts: ConvertOptions,
    app: AppHandle,
) {
    let ffmpeg = youtube::find_binary("ffmpeg");
    if let Err(e) = std::fs::create_dir_all(&output_dir) {
        let _ = app.emit(
            "convert-progress",
            ConvertProgressPayload {
                task_id,
                status: "failed".into(),
                progress: 0.0,
                output_filename: None,
                output_path: None,
                file_size: None,
                error: Some(e.to_string()),
            },
        );
        return;
    }

    let hw = if opts.hw_accel {
        Some(detect_hw_encoders().await)
    } else {
        None
    };

    let duration_secs = probe_duration_secs(&input_path).await;
    let stem = input_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("SILK_Converted");

    let preset = opts.target_format.to_lowercase();
    let (ext, suffix) = match preset.as_str() {
        "mp3" => ("mp3", "converted"),
        "m4a" | "aac" => ("m4a", "converted"),
        "flac" => ("flac", "converted"),
        "wav" => ("wav", "converted"),
        "mp4" => ("mp4", "remuxed"),
        "whatsapp" => ("mp4", "whatsapp"),
        "hevc" | "h265" => ("mp4", "hevc"),
        "gif" => ("gif", "clip"),
        _ => ("mp3", "converted"),
    };

    let mut candidate = output_dir.join(format!("{}_{}.{}", stem, suffix, ext));
    let mut counter = 1;
    while candidate.exists() && counter < 1000 {
        candidate = output_dir.join(format!("{}_{} ({}).{}", stem, suffix, counter, ext));
        counter += 1;
    }

    let mut cmd = Command::new(&ffmpeg);
    youtube::configure_subprocess(&mut cmd);
    cmd.arg("-y");

    if let Some(start) = opts.trim_start.as_deref().filter(|s| is_safe_time_spec(s)) {
        cmd.args(["-ss", start.trim()]);
    }
    if let Some(end) = opts.trim_end.as_deref().filter(|s| is_safe_time_spec(s)) {
        cmd.args(["-to", end.trim()]);
    }

    cmd.arg("-i")
        .arg(&input_path)
        .args(["-progress", "pipe:1", "-nostats"]);

    let br = format!("{}k", opts.bitrate_kbps.unwrap_or(320));
    match preset.as_str() {
        "mp3" => {
            cmd.args(["-vn", "-c:a", "libmp3lame", "-b:a", &br]);
        }
        "m4a" | "aac" => {
            cmd.args(["-vn", "-c:a", "aac", "-b:a", &br]);
        }
        "flac" => {
            cmd.args(["-vn", "-c:a", "flac"]);
        }
        "wav" => {
            cmd.args(["-vn", "-c:a", "pcm_s16le"]);
        }
        "mp4" => {
            cmd.args(["-c:v", "copy", "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart"]);
        }
        "whatsapp" => {
            let vcodec = match &hw {
                Some(h) if h.h264_nvenc => "h264_nvenc",
                Some(h) if h.h264_qsv => "h264_qsv",
                Some(h) if h.h264_amf => "h264_amf",
                _ => "libx264",
            };
            cmd.args(["-vf", "scale='min(1280,iw)':-2", "-c:v", vcodec]);
            if vcodec == "libx264" {
                cmd.args(["-crf", "28", "-preset", "medium"]);
            } else {
                cmd.args(["-b:v", "1200k", "-maxrate", "1600k", "-bufsize", "2400k"]);
            }
            cmd.args([
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-b:a",
                "128k",
                "-movflags",
                "+faststart",
            ]);
        }
        "hevc" | "h265" => {
            let vcodec = match &hw {
                Some(h) if h.hevc_nvenc => "hevc_nvenc",
                Some(h) if h.hevc_qsv => "hevc_qsv",
                Some(h) if h.hevc_amf => "hevc_amf",
                _ => "libx265",
            };
            cmd.args(["-c:v", vcodec]);
            if vcodec == "libx265" {
                cmd.args(["-crf", "26", "-preset", "medium"]);
            } else {
                cmd.args(["-b:v", "2500k"]);
            }
            cmd.args(["-tag:v", "hvc1", "-c:a", "aac", "-b:a", "160k", "-movflags", "+faststart"]);
        }
        "gif" => {
            cmd.args([
                "-vf",
                "fps=15,scale='min(480,iw)':-1:flags=lanczos,split[s0][s1];[s0]palettegen[p];[s1][p]paletteuse",
                "-loop",
                "0",
            ]);
        }
        _ => {
            cmd.args(["-vn", "-c:a", "libmp3lame", "-b:a", &br]);
        }
    }

    cmd.arg(&candidate)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    execute_ffmpeg_convert(task_id, cmd, candidate, duration_secs, app).await;
}

pub async fn run_ffmpeg_merge(
    task_id: String,
    input_paths: Vec<PathBuf>,
    output_dir: PathBuf,
    app: AppHandle,
) {
    if input_paths.len() < 2 {
        let _ = app.emit(
            "convert-progress",
            ConvertProgressPayload {
                task_id,
                status: "failed".into(),
                progress: 0.0,
                output_filename: None,
                output_path: None,
                file_size: None,
                error: Some("Select at least 2 files to merge.".into()),
            },
        );
        return;
    }

    if let Err(e) = std::fs::create_dir_all(&output_dir) {
        let _ = app.emit(
            "convert-progress",
            ConvertProgressPayload {
                task_id,
                status: "failed".into(),
                progress: 0.0,
                output_filename: None,
                output_path: None,
                file_size: None,
                error: Some(e.to_string()),
            },
        );
        return;
    }

    let mut total_dur = 0.0f64;
    for p in &input_paths {
        if let Some(d) = probe_duration_secs(p).await {
            total_dur += d;
        }
    }
    let duration_secs = if total_dur > 0.0 { Some(total_dur) } else { None };

    let list_file = std::env::temp_dir().join(format!("silk_concat_{}.txt", chrono::Utc::now().timestamp_millis()));
    let mut list_body = String::new();
    for p in &input_paths {
        let escaped = p.to_string_lossy().replace('\'', "'\\''");
        list_body.push_str(&format!("file '{}'\n", escaped));
    }
    if let Err(e) = std::fs::write(&list_file, list_body) {
        let _ = app.emit(
            "convert-progress",
            ConvertProgressPayload {
                task_id,
                status: "failed".into(),
                progress: 0.0,
                output_filename: None,
                output_path: None,
                file_size: None,
                error: Some(e.to_string()),
            },
        );
        return;
    }

    let first_ext = input_paths[0]
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("mp4");
    let mut candidate = output_dir.join(format!("SILK_Merged_{}.{}", chrono::Utc::now().timestamp(), first_ext));
    let mut counter = 1;
    while candidate.exists() && counter < 1000 {
        candidate = output_dir.join(format!("SILK_Merged ({}).{}", counter, first_ext));
        counter += 1;
    }

    let ffmpeg = youtube::find_binary("ffmpeg");
    let mut cmd = Command::new(ffmpeg);
    youtube::configure_subprocess(&mut cmd);
    cmd.args(["-y", "-f", "concat", "-safe", "0", "-i"])
        .arg(&list_file)
        .args(["-progress", "pipe:1", "-nostats", "-c", "copy"])
        .arg(&candidate)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    execute_ffmpeg_convert(task_id, cmd, candidate, duration_secs, app).await;
    let _ = std::fs::remove_file(&list_file);
}

async fn execute_ffmpeg_convert(
    task_id: String,
    mut cmd: Command,
    candidate: PathBuf,
    duration_secs: Option<f64>,
    app: AppHandle,
) {
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let _ = app.emit(
                "convert-progress",
                ConvertProgressPayload {
                    task_id,
                    status: "failed".into(),
                    progress: 0.0,
                    output_filename: None,
                    output_path: None,
                    file_size: None,
                    error: Some(format!("Failed to launch FFmpeg: {}", e)),
                },
            );
            return;
        }
    };

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let app_prog = app.clone();
    let tid_prog = task_id.clone();

    let out_task = tokio::spawn(async move {
        if let Some(out) = stdout {
            let mut reader = BufReader::new(out);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let line = String::from_utf8_lossy(&buf);
                        let trimmed = line.trim();
                        if let Some(us_str) = trimmed.strip_prefix("out_time_us=") {
                            if let (Ok(us), Some(dur)) = (us_str.parse::<f64>(), duration_secs) {
                                let pct = ((us / 1_000_000.0) / dur * 100.0).clamp(1.0, 99.0);
                                let _ = app_prog.emit(
                                    "convert-progress",
                                    ConvertProgressPayload {
                                        task_id: tid_prog.clone(),
                                        status: "converting".into(),
                                        progress: pct,
                                        output_filename: None,
                                        output_path: None,
                                        file_size: None,
                                        error: None,
                                    },
                                );
                            }
                        }
                    }
                }
            }
        }
    });

    let err_task = tokio::spawn(async move {
        let mut last_err = String::new();
        if let Some(err) = stderr {
            let mut reader = BufReader::new(err);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let s = String::from_utf8_lossy(&buf).trim().to_string();
                        if !s.is_empty() {
                            last_err = s;
                        }
                    }
                }
            }
        }
        last_err
    });

    let status = child.wait().await;
    let _ = out_task.await;
    let last_stderr = err_task.await.unwrap_or_default();

    if status.map(|s| s.success()).unwrap_or(false) && candidate.exists() {
        let real_size = std::fs::metadata(&candidate).map(|m| m.len()).unwrap_or(0);
        let fname = candidate
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("converted")
            .to_string();
        let _ = app.emit(
            "convert-progress",
            ConvertProgressPayload {
                task_id,
                status: "complete".into(),
                progress: 100.0,
                output_filename: Some(fname),
                output_path: Some(candidate.to_string_lossy().into_owned()),
                file_size: Some(real_size),
                error: None,
            },
        );
    } else {
        let _ = app.emit(
            "convert-progress",
            ConvertProgressPayload {
                task_id,
                status: "failed".into(),
                progress: 0.0,
                output_filename: None,
                output_path: None,
                file_size: None,
                error: Some(if last_stderr.is_empty() {
                    "FFmpeg conversion failed".into()
                } else {
                    last_stderr
                }),
            },
        );
    }
}

pub fn infer_media_type(path: &Path) -> MediaType {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "mp3" | "m4a" | "aac" | "flac" | "wav" | "ogg" | "opus" => MediaType::Audio,
        "jpg" | "jpeg" | "png" | "webp" | "gif" => MediaType::Photo,
        _ => MediaType::Video,
    }
}

pub fn encrypt_path_to_vault(
    vault_manager: &Arc<VaultManager>,
    source_path: &Path,
    vault_dir: &Path,
    delete_original: bool,
) -> Result<VaultEntry, String> {
    encrypt_path_to_vault_ex(vault_manager, source_path, vault_dir, delete_original)
        .map(|outcome| outcome.entry)
}

/// Outcome of a vault add, including what happened to the original file.
/// `shredded` is only ever true when the source file is really gone from disk.
#[derive(Debug, Clone, serde::Serialize)]
pub struct VaultAddOutcome {
    pub entry: VaultEntry,
    pub shredded: bool,
    pub shred_note: Option<String>,
}

pub fn encrypt_path_to_vault_ex(
    vault_manager: &Arc<VaultManager>,
    source_path: &Path,
    vault_dir: &Path,
    delete_original: bool,
) -> Result<VaultAddOutcome, String> {
    if !source_path.exists() {
        return Err("Source file does not exist.".into());
    }
    let mtype = infer_media_type(source_path);
    let entry = vault_manager
        .encrypt_file(source_path, vault_dir, mtype, None)
        .map_err(|e| e.to_string())?;

    if !delete_original {
        return Ok(VaultAddOutcome {
            entry,
            shredded: false,
            shred_note: None,
        });
    }

    // Media players, antivirus scanners and the shell indexer commonly hold a freshly
    // downloaded or just-played file open without FILE_SHARE_DELETE, so a single delete
    // attempt right after playback fails with a sharing violation. Retry briefly before
    // giving up and saying so, instead of failing silently.
    let mut last_err: Option<String> = None;
    for attempt in 0..3 {
        match secure_delete_file(source_path) {
            Ok(()) => {
                last_err = None;
                break;
            }
            Err(e) => {
                last_err = Some(e.to_string());
                if attempt < 2 {
                    std::thread::sleep(std::time::Duration::from_millis(700));
                }
            }
        }
    }

    let shredded = !source_path.exists();
    let shred_note = if shredded {
        None
    } else {
        Some(format!(
            "Original kept: \"{}\" is still open in another program (or Windows refused the delete{}). Close it and delete the file manually.",
            source_path.display(),
            last_err
                .as_ref()
                .map(|e| format!(": {e}"))
                .unwrap_or_default()
        ))
    };

    Ok(VaultAddOutcome {
        entry,
        shredded,
        shred_note,
    })
}

fn infer_quality_from_url(raw: &str) -> String {
    let lower = raw.to_lowercase();
    for (pat, label) in [
        ("2160", "2160p 4K"),
        ("1440", "1440p 2K"),
        ("1080", "1080p Full HD"),
        ("720", "720p HD"),
        ("480", "480p SD"),
        ("360", "360p SD"),
        ("240", "240p"),
    ] {
        if lower.contains(pat) {
            return label.into();
        }
    }
    "Auto / Adaptive".into()
}

pub async fn resolve_hls_variants(
    client: &reqwest::Client,
    manifest_url: &str,
) -> Vec<SniffedStream> {
    let mut variants = Vec::new();
    let Ok(resp) = client
        .get(manifest_url)
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        .send()
        .await
    else {
        return variants;
    };
    let Ok(text) = resp.text().await else {
        return variants;
    };
    if !text.contains("#EXT-X-STREAM-INF") {
        return variants;
    }

    let base_url = url::Url::parse(manifest_url).ok();
    let res_re = Regex::new(r"RESOLUTION=(\d+x\d+)").ok();
    let bw_re = Regex::new(r"BANDWIDTH=(\d+)").ok();

    let mut pending_quality: Option<String> = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("#EXT-X-STREAM-INF:") {
            let res = res_re
                .as_ref()
                .and_then(|re| re.captures(trimmed))
                .and_then(|c| c.get(1))
                .map(|m| m.as_str().to_string());
            let bw_mbps = bw_re
                .as_ref()
                .and_then(|re| re.captures(trimmed))
                .and_then(|c| c.get(1))
                .and_then(|m| m.as_str().parse::<f64>().ok())
                .map(|b| format!("{:.1} Mbps", b / 1_000_000.0));
            let label = match (res, bw_mbps) {
                (Some(r), Some(b)) => format!("{} • {}", r, b),
                (Some(r), None) => r,
                (None, Some(b)) => format!("HLS {}", b),
                (None, None) => "HLS Variant".into(),
            };
            pending_quality = Some(label);
        } else if !trimmed.is_empty() && !trimmed.starts_with('#') {
            if let Some(q) = pending_quality.take() {
                let resolved = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
                    trimmed.to_string()
                } else if let Some(ref base) = base_url {
                    base.join(trimmed).map(|u| u.to_string()).unwrap_or_else(|_| trimmed.to_string())
                } else {
                    trimmed.to_string()
                };
                variants.push(SniffedStream {
                    url: resolved,
                    stream_type: "HLS Variant (.m3u8)".into(),
                    quality: q,
                    source: "HLS Manifest".into(),
                });
            }
        }
    }
    variants
}

/// Read at most `cap` bytes of a response body.
///
/// Pages can be arbitrarily large; `resp.text()` would buffer the whole thing and can
/// exhaust memory on a hostile or runaway response.
async fn read_body_capped(mut resp: reqwest::Response, cap: usize) -> String {
    let mut buf: Vec<u8> = Vec::with_capacity(64 * 1024);
    while let Ok(Some(chunk)) = resp.chunk().await {
        buf.extend_from_slice(&chunk);
        if buf.len() >= cap {
            buf.truncate(cap);
            break;
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

pub async fn sniff_page_streams(client: &reqwest::Client, url: &str) -> Result<Vec<SniffedStream>, String> {
    let mut results = Vec::new();
    let mut seen = HashSet::new();

    if url.to_lowercase().contains(".m3u8") {
        let variants = resolve_hls_variants(client, url).await;
        for v in variants {
            if seen.insert(v.url.clone()) {
                results.push(v);
            }
        }
    }

    if let Ok(resp) = client
        .get(url)
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36",
        )
        .send()
        .await
    {
        {
            let html = read_body_capped(resp, 8 * 1024 * 1024).await;
            let re = Regex::new(
                r#"https?://[^\s"'<>\\]+?\.(?:m3u8|mpd|mp4|webm|mp3|m4a)(?:\?[^\s"'<>\\]*)?"#,
            )
            .unwrap();
            for mat in re.find_iter(&html) {
                let found = mat.as_str().replace("\\u0026", "&").replace("\\/", "/");
                if seen.insert(found.clone()) {
                    let is_hls = found.contains(".m3u8");
                    let stype = if is_hls {
                        "HLS Stream (.m3u8)"
                    } else if found.contains(".mpd") {
                        "DASH Manifest (.mpd)"
                    } else if found.contains(".mp3") || found.contains(".m4a") {
                        "Direct Audio"
                    } else {
                        "Direct Video (.mp4/.webm)"
                    };
                    results.push(SniffedStream {
                        quality: infer_quality_from_url(&found),
                        url: found.clone(),
                        stream_type: stype.into(),
                        source: "Page HTML".into(),
                    });
                    if is_hls && results.len() < 12 {
                        for v in resolve_hls_variants(client, &found).await {
                            if seen.insert(v.url.clone()) {
                                results.push(v);
                            }
                        }
                    }
                }
                if results.len() >= 18 {
                    break;
                }
            }
        }
    }

    if results.is_empty() {
        if let Ok(detailed) = youtube::extract_detailed_with_platform(url, snapsave_core::models::Platform::Unknown).await {
            for df in detailed.formats.into_iter().take(6) {
                if seen.insert(df.format.url.clone()) {
                    results.push(SniffedStream {
                        url: df.format.url,
                        stream_type: format!("{} ({})", df.codec, df.format.file_ext.to_uppercase()),
                        quality: df.format.quality,
                        source: "Deep Extractor".into(),
                    });
                }
            }
        }
    }

    Ok(results)
}

pub async fn run_ffmpeg_manifest_merge(
    task_id: String,
    stream_url: String,
    output_path: PathBuf,
    app: AppHandle,
    db: Arc<Database>,
    mut cancel_rx: watch::Receiver<bool>,
) -> Result<u64, String> {
    let ffmpeg = youtube::find_binary("ffmpeg");
    if let Some(parent) = output_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    let mut cmd = Command::new(ffmpeg);
    youtube::configure_subprocess(&mut cmd);
    cmd.args(["-y", "-i", &stream_url, "-c", "copy"]);
    if stream_url.to_lowercase().contains(".m3u8") {
        cmd.args(["-bsf:a", "aac_adtstoasc"]);
    }
    cmd.args(["-movflags", "+faststart", "-progress", "pipe:1", "-nostats"])
        .arg(&output_path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd.spawn().map_err(|e| format!("Failed to spawn FFmpeg: {}", e))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let app_out = app.clone();
    let tid_out = task_id.clone();

    // FFmpeg is chatty on stderr. It has to be drained: a full pipe buffer blocks the
    // process, and the last lines are the only useful part of a failure message.
    let err_buf: Arc<std::sync::Mutex<Vec<String>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let err_clone = Arc::clone(&err_buf);
    let err_task = tokio::spawn(async move {
        if let Some(err) = stderr {
            let mut reader = BufReader::new(err);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let line = String::from_utf8_lossy(&buf).trim().to_string();
                        if line.is_empty() {
                            continue;
                        }
                        let mut g = err_clone.lock().unwrap_or_else(|e| e.into_inner());
                        g.push(line);
                        if g.len() > 40 {
                            g.remove(0);
                        }
                    }
                }
            }
        }
    });

    let out_task = tokio::spawn(async move {
        if let Some(out) = stdout {
            let mut reader = BufReader::new(out);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let line = String::from_utf8_lossy(&buf);
                        if let Some(bytes_str) = line.trim().strip_prefix("total_size=") {
                            if let Ok(bytes) = bytes_str.parse::<u64>() {
                                let _ = app_out.emit(
                                    "sniff-merge-progress",
                                    serde_json::json!({
                                        "task_id": tid_out,
                                        "bytes": bytes
                                    }),
                                );
                            }
                        }
                    }
                }
            }
        }
    });

    let exit_status = tokio::select! {
        res = child.wait() => res,
        _ = cancel_rx.changed() => {
            if *cancel_rx.borrow() {
                let _ = child.kill().await;
                let _ = out_task.await;
                let _ = err_task.await;
                let _ = db.update_download_status(&task_id, DownloadStatus::Cancelled, Some(chrono::Utc::now()));
                return Err("Cancelled".into());
            }
            child.wait().await
        }
    };
    let _ = out_task.await;
    let _ = err_task.await;

    if exit_status.map(|s| s.success()).unwrap_or(false) && output_path.exists() {
        let sz = std::fs::metadata(&output_path).map(|m| m.len()).unwrap_or(0);
        if sz > 0 {
            return Ok(sz);
        }
    }

    // Do not leave a half-written file behind under the final name: it would be picked up
    // as a completed download and a retry would think the work was already done.
    let _ = std::fs::remove_file(&output_path);

    let tail = {
        let g = err_buf.lock().unwrap_or_else(|e| e.into_inner());
        g.iter()
            .rev()
            .take(6)
            .rev()
            .cloned()
            .collect::<Vec<_>>()
            .join(" | ")
    };

    if tail.is_empty() {
        Err("FFmpeg HLS/DASH merge failed (stream may be DRM-protected or expired)".into())
    } else {
        Err(format!("FFmpeg merge failed: {}", tail))
    }
}

pub fn launch_sniffer_webview(app: &AppHandle, target_url: &str) -> Result<(), String> {
    let parsed: url::Url = target_url
        .trim()
        .parse()
        .map_err(|e| format!("Invalid URL: {}", e))?;

    if let Some(existing) = app.get_webview_window("silk-sniffer-browser") {
        let _ = existing.navigate(parsed);
        let _ = existing.set_focus();
        return Ok(());
    }

    let init_script = r#"
(function() {
  if (window.__silkSniffInstalled) return;
  window.__silkSniffInstalled = true;
  const seen = new Set();
  const report = (rawUrl, kind) => {
    try {
      if (!rawUrl || typeof rawUrl !== 'string') return;
      const abs = new URL(rawUrl, location.href).href;
      if (!/\.(m3u8|mpd|mp4|webm|mp3|m4a)(\?|#|$)/i.test(abs)) return;
      if (seen.has(abs)) return;
      seen.add(abs);
      const frame = document.createElement('iframe');
      frame.style.display = 'none';
      frame.src = 'https://silk-sniff.invalid/?u=' + encodeURIComponent(abs) + '&k=' + encodeURIComponent(kind);
      (document.body || document.documentElement).appendChild(frame);
      setTimeout(() => frame.remove(), 400);
    } catch (_) {}
  };
  const origFetch = window.fetch;
  if (origFetch) {
    window.fetch = function(input) {
      const u = typeof input === 'string' ? input : (input && input.url);
      report(u, 'fetch');
      return origFetch.apply(this, arguments);
    };
  }
  const origOpen = XMLHttpRequest.prototype.open;
  XMLHttpRequest.prototype.open = function(method, url) {
    report(url, 'xhr');
    return origOpen.apply(this, arguments);
  };
  setInterval(() => {
    document.querySelectorAll('video, audio, source').forEach(el => {
      if (el.src) report(el.src, 'media-tag');
      if (el.currentSrc) report(el.currentSrc, 'media-tag');
    });
  }, 1200);
})();
"#;

    let app_handle = app.clone();
    WebviewWindowBuilder::new(app, "silk-sniffer-browser", WebviewUrl::External(parsed))
        .title("SILK Stream Sniffer Browser")
        .inner_size(1100.0, 720.0)
        .initialization_script(init_script)
        .on_navigation(move |nav_url| {
            if nav_url.host_str() == Some("silk-sniff.invalid") {
                let mut stream_url = None;
                let mut kind = String::from("network");
                for (k, v) in nav_url.query_pairs() {
                    if k == "u" {
                        stream_url = Some(v.into_owned());
                    } else if k == "k" {
                        kind = v.into_owned();
                    }
                }
                if let Some(su) = stream_url {
                    let stype = if su.contains(".m3u8") {
                        "HLS Stream (.m3u8)"
                    } else if su.contains(".mpd") {
                        "DASH Manifest (.mpd)"
                    } else if su.contains(".mp3") || su.contains(".m4a") {
                        "Audio Stream"
                    } else {
                        "Video Stream (.mp4/.webm)"
                    };
                    let quality = infer_quality_from_url(&su);
                    let _ = app_handle.emit(
                        "sniffer-intercepted",
                        SniffedStream {
                            url: su,
                            stream_type: stype.into(),
                            quality,
                            source: format!("Browser ({})", kind),
                        },
                    );
                }
                return false;
            }
            true
        })
        .build()
        .map_err(|e| format!("Failed to open sniffer browser: {}", e))?;

    Ok(())
}
