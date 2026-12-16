use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;

use chrono::Utc;
use serde::Serialize;
use tauri::{AppHandle, Manager};
use tokio::process::Command;

use snapsave_core::extractors::youtube;

static LOG_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Serialize)]
pub struct DiskSpaceInfo {
    pub free_bytes: u64,
    pub total_bytes: u64,
    pub used_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ToolUpdateResult {
    pub updated: bool,
    pub version: String,
    pub output: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemToolsStatus {
    pub ytdlp_found: bool,
    pub ytdlp_version: String,
    pub ffmpeg_found: bool,
    pub ffmpeg_version: String,
    pub ffprobe_found: bool,
    pub ffprobe_version: String,
}

pub fn log_file_path(app_dir: &Path) -> PathBuf {
    app_dir.join("silksave.log")
}

pub fn log_app_event(app_dir: &Path, level: &str, message: &str) {
    let _guard = LOG_LOCK.lock();
    let path = log_file_path(app_dir);
    let _ = fs::create_dir_all(app_dir);

    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > 2 * 1024 * 1024 {
            let backup = app_dir.join("silksave.log.old");
            let _ = fs::rename(&path, backup);
        }
    }

    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "[{}] [{}] {}", Utc::now().to_rfc3339(), level, message);
    }
}

pub fn install_panic_hook(app_dir: PathBuf) {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log_app_event(&app_dir, "PANIC", &info.to_string());
        prev(info);
    }));
}

pub fn export_diagnostic_logs(app_dir: &Path, dest: &Path) -> Result<(), String> {
    let mut out = String::new();
    out.push_str(&format!("Silk Save Diagnostic Bundle ({})\n", Utc::now().to_rfc3339()));
    out.push_str(&format!("OS: {}\n", std::env::consts::OS));
    out.push_str(&format!("Arch: {}\n\n", std::env::consts::ARCH));

    for name in ["silksave.log", "last_download.log", "settings.json"] {
        out.push_str(&format!("===== {} =====\n", name));
        let p = app_dir.join(name);
        match fs::read_to_string(&p) {
            Ok(content) => {
                // Take a tail of up to 64 KB. Slice on a char boundary: log lines contain
                // emoji from media titles, and byte-slicing panics on a split codepoint.
                let tail = if content.len() > 65_536 {
                    let start = content.len() - 65_536;
                    let start = (start..content.len())
                        .find(|i| content.is_char_boundary(*i))
                        .unwrap_or(content.len());
                    &content[start..]
                } else {
                    content.as_str()
                };
                out.push_str(tail);
                out.push('\n');
            }
            Err(_) => out.push_str("(not present)\n"),
        }
        out.push('\n');
    }

    fs::write(dest, out).map_err(|e| e.to_string())
}

#[cfg(target_os = "windows")]
pub fn get_disk_space(path: &Path) -> Option<DiskSpaceInfo> {
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            lpDirectoryName: *const u16,
            lpFreeBytesAvailableToCaller: *mut u64,
            lpTotalNumberOfBytes: *mut u64,
            lpTotalNumberOfFreeBytes: *mut u64,
        ) -> i32;
    }

    // Ensure directory or existing ancestor exists
    let mut probe = path.to_path_buf();
    while !probe.exists() {
        if !probe.pop() {
            break;
        }
    }
    let wide: Vec<u16> = probe
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let mut avail: u64 = 0;
    let mut total: u64 = 0;
    let mut total_free: u64 = 0;
    let ok = unsafe {
        GetDiskFreeSpaceExW(wide.as_ptr(), &mut avail, &mut total, &mut total_free)
    };
    if ok != 0 && total > 0 {
        Some(DiskSpaceInfo {
            free_bytes: avail,
            total_bytes: total,
            used_bytes: total.saturating_sub(avail),
        })
    } else {
        None
    }
}

#[cfg(not(target_os = "windows"))]
pub fn get_disk_space(_path: &Path) -> Option<DiskSpaceInfo> {
    None
}

async fn probe_tool_version(bin: &Path, flag: &str) -> (bool, String) {
    let mut cmd = Command::new(bin);
    youtube::configure_subprocess(&mut cmd);
    cmd.arg(flag).stdout(Stdio::piped()).stderr(Stdio::piped());
    match cmd.output().await {
        Ok(out) if out.status.success() => {
            let txt = String::from_utf8_lossy(&out.stdout);
            let first = txt.lines().next().unwrap_or("Installed").trim().to_string();
            (true, first)
        }
        _ => (false, "Not Found".into()),
    }
}

pub async fn check_system_tools() -> SystemToolsStatus {
    let ytdlp = youtube::find_binary("yt-dlp");
    let ffmpeg = youtube::find_binary("ffmpeg");
    let ffprobe = youtube::find_binary("ffprobe");

    let ((y_ok, y_ver), (f_ok, f_ver), (p_ok, p_ver)) = tokio::join!(
        probe_tool_version(&ytdlp, "--version"),
        probe_tool_version(&ffmpeg, "-version"),
        probe_tool_version(&ffprobe, "-version")
    );

    SystemToolsStatus {
        ytdlp_found: y_ok,
        ytdlp_version: y_ver,
        ffmpeg_found: f_ok,
        ffmpeg_version: f_ver,
        ffprobe_found: p_ok,
        ffprobe_version: p_ver,
    }
}

pub async fn update_ytdlp() -> Result<ToolUpdateResult, String> {
    let ytdlp = youtube::find_binary("yt-dlp");
    let mut cmd = Command::new(&ytdlp);
    youtube::configure_subprocess(&mut cmd);
    cmd.arg("-U")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let output = cmd
        .output()
        .await
        .map_err(|e| format!("Failed to run yt-dlp -U: {}", e))?;

    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    let combined = format!("{}\n{}", stdout.trim(), stderr.trim()).trim().to_string();

    let (_, ver) = probe_tool_version(&ytdlp, "--version").await;
    let updated = combined.contains("Updated yt-dlp");
    Ok(ToolUpdateResult {
        updated,
        version: ver,
        output: if combined.is_empty() {
            "Up to date".into()
        } else {
            combined
        },
    })
}

pub fn update_taskbar_progress(app: &AppHandle, progress_pct: Option<f64>) {
    if let Some(win) = app.get_webview_window("main") {
        let state = match progress_pct {
            Some(pct) if pct >= 0.0 => tauri::window::ProgressBarState {
                status: Some(tauri::window::ProgressBarStatus::Normal),
                progress: Some((pct.clamp(0.0, 100.0)).round() as u64),
            },
            _ => tauri::window::ProgressBarState {
                status: Some(tauri::window::ProgressBarStatus::None),
                progress: None,
            },
        };
        let _ = win.set_progress_bar(state);
    }
}

pub fn register_silksave_protocol() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let exe_cmd = format!("\"{}\" \"%1\"", exe.display());

        let run_reg = |args: &[&str]| -> Result<(), String> {
            let status = std::process::Command::new("reg.exe")
                .args(args)
                .creation_flags(CREATE_NO_WINDOW)
                .status()
                .map_err(|e| e.to_string())?;
            if !status.success() {
                return Err(format!("Registry update failed for {:?}", args));
            }
            Ok(())
        };

        run_reg(&[
            "add",
            r"HKCU\Software\Classes\silksave",
            "/ve",
            "/d",
            "URL:Silk Save Protocol",
            "/f",
        ])?;
        run_reg(&[
            "add",
            r"HKCU\Software\Classes\silksave",
            "/v",
            "URL Protocol",
            "/d",
            "",
            "/f",
        ])?;
        run_reg(&[
            "add",
            r"HKCU\Software\Classes\silksave\shell\open\command",
            "/ve",
            "/d",
            &exe_cmd,
            "/f",
        ])?;
    }
    Ok(())
}

pub fn parse_silksave_protocol_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if !trimmed.to_lowercase().starts_with("silksave://") {
        return None;
    }
    if let Ok(parsed) = url::Url::parse(trimmed) {
        let mut target_url: Option<String> = None;
        let mut quality: Option<String> = None;
        let mut audio_only = false;
        for (k, v) in parsed.query_pairs() {
            match k.as_ref() {
                "url" if !v.trim().is_empty() => target_url = Some(v.into_owned()),
                "quality" if !v.trim().is_empty() => quality = Some(v.into_owned()),
                "audioOnly" => audio_only = v == "1" || v.eq_ignore_ascii_case("true"),
                _ => {}
            }
        }
        if let Some(u) = target_url {
            if quality.is_some() || audio_only {
                return Some(
                    serde_json::json!({
                        "url": u,
                        "quality": quality.unwrap_or_default(),
                        "audioOnly": audio_only,
                    })
                    .to_string(),
                );
            }
            return Some(u);
        }
    }
    let after_scheme = trimmed.trim_start_matches("silksave://").trim_start_matches("SILKSAVE://");
    let cleaned = after_scheme.trim_start_matches("download/");
    if cleaned.starts_with("http://") || cleaned.starts_with("https://") {
        return Some(cleaned.to_string());
    }
    None
}

pub fn schedule_system_shutdown(seconds: u32) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let sec_str = seconds.clamp(10, 600).to_string();
        std::process::Command::new("shutdown")
            .args(["/s", "/t", &sec_str, "/c", "Silk Save download queue completed."])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Failed to schedule shutdown: {}", e))?;
    }
    Ok(())
}

pub fn abort_system_shutdown() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("shutdown")
            .args(["/a"])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
    Ok(())
}
