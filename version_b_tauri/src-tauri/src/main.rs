// SnapSave PC Desktop Application (Windows / macOS / Linux)
// Powered by snapsave-core and Tauri 2

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::sync::Arc;
use tauri::State;
use serde::Serialize;

use snapsave_core::db::Database;
use snapsave_core::download::{DownloadEngine, ProgressCallback};
use snapsave_core::extractors::ExtractorRegistry;
use snapsave_core::link::detect_platform;
use snapsave_core::models::*;
use snapsave_core::vault::VaultManager;

struct AppState {
    db: Arc<Database>,
    download_engine: Arc<DownloadEngine>,
    extractors: ExtractorRegistry,
    http_client: reqwest::Client,
    vault_manager: Arc<VaultManager>,
    _vault_dir: PathBuf,
}

#[derive(Serialize)]
struct MediaInfoPayload {
    platform: String,
    title: String,
    thumbnail: Option<String>,
    duration: Option<u64>,
    formats: Vec<MediaFormat>,
}

type CmdResult<T> = std::result::Result<T, String>;

#[tauri::command]
async fn extract_info(url: String, state: State<'_, AppState>) -> CmdResult<MediaInfoPayload> {
    let (platform, cleaned_url) = detect_platform(&url);
    let info = state
        .extractors
        .extract(&state.http_client, &cleaned_url)
        .await
        .map_err(|e| e.to_string())?;

    Ok(MediaInfoPayload {
        platform: platform.to_string(),
        title: info.title,
        thumbnail: info.thumbnail,
        duration: info.duration,
        formats: info.formats,
    })
}

#[tauri::command]
async fn start_download(
    url: String,
    filename: String,
    state: State<'_, AppState>,
) -> CmdResult<String> {
    let downloads_dir = dirs_or_fallback();
    let _ = std::fs::create_dir_all(&downloads_dir);
    let out_path = downloads_dir.join(&filename);
    let db = Arc::clone(&state.db);

    let progress_cb: ProgressCallback = Arc::new(move |p: DownloadProgress| {
        let _ = db.update_download_progress(&p.download_id, p.downloaded_bytes, p.total_bytes);
        if p.status == DownloadStatus::Completed || p.status == DownloadStatus::Failed {
            let _ = db.update_download_status(&p.download_id, p.status, Some(chrono::Utc::now()));
        }
    });

    state
        .download_engine
        .start_download(url, None, out_path, progress_cb)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_history(state: State<'_, AppState>) -> CmdResult<Vec<DownloadRecord>> {
    state.db.list_downloads(None).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_vault_entries(state: State<'_, AppState>) -> CmdResult<Vec<VaultEntry>> {
    state.vault_manager.list_entries().map_err(|e| e.to_string())
}

fn dirs_or_fallback() -> PathBuf {
    std::env::var("USERPROFILE")
        .map(|p| PathBuf::from(p).join("Downloads").join("SnapSave"))
        .unwrap_or_else(|_| PathBuf::from("downloads"))
}

fn main() {
    let app_dir = std::env::var("APPDATA")
        .map(|p| PathBuf::from(p).join("SnapSave"))
        .unwrap_or_else(|_| PathBuf::from(".snapsave"));
    let _ = std::fs::create_dir_all(&app_dir);

    let db_path = app_dir.join("snapsave.db");
    let vault_dir = app_dir.join("vault");
    let _ = std::fs::create_dir_all(&vault_dir);

    let db = Arc::new(Database::new(&db_path.to_string_lossy()).expect("Failed to init SQLite db"));
    let download_engine = Arc::new(DownloadEngine::new());
    
    // 32-byte master key for PC vault
    let vault_key = [0x53u8; 32];
    let vault_manager = Arc::new(VaultManager::new(vault_key, Arc::clone(&db)));

    let http_client = reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
        .cookie_store(true)
        .build()
        .expect("Failed to build HTTP client");

    let state = AppState {
        db,
        download_engine,
        extractors: ExtractorRegistry::new(),
        http_client,
        vault_manager,
        _vault_dir: vault_dir,
    };

    tauri::Builder::default()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            extract_info,
            start_download,
            get_history,
            get_vault_entries
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
