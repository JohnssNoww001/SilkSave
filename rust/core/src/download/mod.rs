use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::Client;
use tokio::fs as async_fs;
use tokio::io::AsyncWriteExt;
use tokio::sync::{Mutex, Semaphore};
use tokio::task::JoinHandle;
use tracing::{error, info, warn};
use uuid::Uuid;

use crate::models::*;

/// Maximum number of concurrent downloads.
const MAX_CONCURRENT: usize = 3;

/// Maximum number of retries per download attempt.
const MAX_RETRIES: u32 = 3;

/// Minimum file size (bytes) to consider splitting into parallel chunks.
const CHUNK_SPLIT_THRESHOLD: u64 = 10 * 1024 * 1024; // 10 MiB

/// Size of each parallel chunk.
const CHUNK_SIZE: u64 = 2 * 1024 * 1024; // 2 MiB

/// Buffer size for streaming writes.
const STREAM_BUF: usize = 64 * 1024; // 64 KiB

/// Progress callback type.
pub type ProgressCallback = Arc<dyn Fn(DownloadProgress) + Send + Sync>;

// ── Task tracking ──────────────────────────────────────────────────

/// Internal state for a single download task.
struct DownloadTask {
    id: String,
    url: String,
    output_path: PathBuf,
    downloaded_bytes: Arc<Mutex<u64>>,
    total_bytes: Arc<Mutex<Option<u64>>>,
    status: Arc<Mutex<DownloadStatus>>,
    cancel_token: tokio_util::sync::CancellationToken,
    handle: Option<JoinHandle<()>>,
}

// ── Download engine ────────────────────────────────────────────────

/// Manages queued and concurrent downloads.
pub struct DownloadEngine {
    client: Client,
    tasks: Arc<Mutex<HashMap<String, DownloadTask>>>,
    semaphore: Arc<Semaphore>,
}

impl DownloadEngine {
    /// Create a new download engine.
    pub fn new() -> Self {
        let client = Client::builder()
            .user_agent("SnapSave/1.0")
            .timeout(Duration::from_secs(300))
            .connect_timeout(Duration::from_secs(15))
            .build()
            .expect("failed to build reqwest client");

        Self {
            client,
            tasks: Arc::new(Mutex::new(HashMap::new())),
            semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT)),
        }
    }

    /// Start downloading `url` → `output_path`, sending progress via
    /// `progress`.  Returns the download ID.
    pub async fn start_download(
        &self,
        url: String,
        _format: Option<&MediaFormat>,
        output_path: PathBuf,
        progress: ProgressCallback,
    ) -> Result<String> {
        let id = Uuid::new_v4().to_string();
        let cancel_token = tokio_util::sync::CancellationToken::new();
        let downloaded_bytes = Arc::new(Mutex::new(0u64));
        let total_bytes: Arc<Mutex<Option<u64>>> = Arc::new(Mutex::new(None));
        let status = Arc::new(Mutex::new(DownloadStatus::Queued));

        let task = DownloadTask {
            id: id.clone(),
            url: url.clone(),
            output_path: output_path.clone(),
            downloaded_bytes: Arc::clone(&downloaded_bytes),
            total_bytes: Arc::clone(&total_bytes),
            status: Arc::clone(&status),
            cancel_token: cancel_token.clone(),
            handle: None,
        };

        // Spawn the actual download work.
        let client = self.client.clone();
        let sem = Arc::clone(&self.semaphore);
        let dl_id = id.clone();
        let dl_status = Arc::clone(&status);
        let dl_downloaded = Arc::clone(&downloaded_bytes);
        let dl_total = Arc::clone(&total_bytes);
        let dl_cancel = cancel_token.clone();
        let dl_progress = Arc::clone(&progress);
        let dl_output = output_path.clone();
        let dl_url = url.clone();

        let handle = tokio::spawn(async move {
            // Acquire concurrency permit (waits if 3 are already running).
            let _permit = sem.acquire().await.expect("semaphore closed");

            *dl_status.lock().await = DownloadStatus::Downloading;
            send_progress(&dl_id, &dl_downloaded, &dl_total, &dl_status, &dl_progress).await;

            let result = if dl_url.contains(".m3u8") {
                download_hls(&client, &dl_url, &dl_output, &dl_id, &dl_downloaded, &dl_total, &dl_status, &dl_cancel, &dl_progress).await
            } else {
                download_with_retry(&client, &dl_url, &dl_output, &dl_id, &dl_downloaded, &dl_total, &dl_status, &dl_cancel, &dl_progress).await
            };

            match result {
                Ok(()) => {
                    let mut s = dl_status.lock().await;
                    if *s == DownloadStatus::Downloading {
                        *s = DownloadStatus::Completed;
                    }
                }
                Err(e) => {
                    let mut s = dl_status.lock().await;
                    if *s != DownloadStatus::Cancelled && *s != DownloadStatus::Paused {
                        error!(id = %dl_id, error = %e, "download failed");
                        *s = DownloadStatus::Failed;
                    }
                }
            }

            send_progress(&dl_id, &dl_downloaded, &dl_total, &dl_status, &dl_progress).await;
        });

        // Store task with handle.
        {
            let mut tasks = self.tasks.lock().await;
            let mut t = task;
            t.handle = Some(handle);
            tasks.insert(id.clone(), t);
        }

        Ok(id)
    }

    /// Pause a download. The next `resume_download` will continue from where
    /// it left off via HTTP Range.
    pub async fn pause_download(&self, id: &str) -> Result<()> {
        let tasks = self.tasks.lock().await;
        if let Some(task) = tasks.get(id) {
            let mut status = task.status.lock().await;
            if *status == DownloadStatus::Downloading {
                *status = DownloadStatus::Paused;
                task.cancel_token.cancel();
            }
            Ok(())
        } else {
            Err(SnapSaveError::Download(format!("unknown download id: {id}")))
        }
    }

    /// Resume a previously paused download using HTTP Range headers.
    pub async fn resume_download(
        &self,
        id: &str,
        progress: ProgressCallback,
    ) -> Result<()> {
        let (url, output_path, downloaded_bytes_arc, total_bytes_arc, status_arc, old_cancel) = {
            let tasks = self.tasks.lock().await;
            let task = tasks
                .get(id)
                .ok_or_else(|| SnapSaveError::Download(format!("unknown download id: {id}")))?;
            let s = task.status.lock().await;
            if *s != DownloadStatus::Paused {
                return Err(SnapSaveError::Download("download is not paused".into()));
            }
            drop(s);
            (
                task.url.clone(),
                task.output_path.clone(),
                Arc::clone(&task.downloaded_bytes),
                Arc::clone(&task.total_bytes),
                Arc::clone(&task.status),
                task.cancel_token.clone(),
            )
        };

        // Drop the old token reference — it may already be cancelled.
        drop(old_cancel);

        let new_cancel = tokio_util::sync::CancellationToken::new();
        *status_arc.lock().await = DownloadStatus::Downloading;

        let client = self.client.clone();
        let sem = Arc::clone(&self.semaphore);
        let dl_id = id.to_string();
        let dl_cancel = new_cancel.clone();

        let handle = tokio::spawn(async move {
            let _permit = sem.acquire().await.expect("semaphore closed");

            let result = download_with_retry(
                &client,
                &url,
                &output_path,
                &dl_id,
                &downloaded_bytes_arc,
                &total_bytes_arc,
                &status_arc,
                &dl_cancel,
                &progress,
            )
            .await;

            match result {
                Ok(()) => {
                    let mut s = status_arc.lock().await;
                    if *s == DownloadStatus::Downloading {
                        *s = DownloadStatus::Completed;
                    }
                }
                Err(e) => {
                    let mut s = status_arc.lock().await;
                    if *s != DownloadStatus::Cancelled && *s != DownloadStatus::Paused {
                        error!(id = %dl_id, error = %e, "download failed");
                        *s = DownloadStatus::Failed;
                    }
                }
            }

            send_progress(&dl_id, &downloaded_bytes_arc, &total_bytes_arc, &status_arc, &progress).await;
        });

        // Update task with new handle and cancel token.
        {
            let mut tasks = self.tasks.lock().await;
            if let Some(task) = tasks.get_mut(id) {
                task.cancel_token = new_cancel;
                task.handle = Some(handle);
            }
        }

        Ok(())
    }

    /// Cancel a download and clean up the partial file.
    pub async fn cancel_download(&self, id: &str) -> Result<()> {
        let mut tasks = self.tasks.lock().await;
        if let Some(task) = tasks.remove(id) {
            *task.status.lock().await = DownloadStatus::Cancelled;
            task.cancel_token.cancel();
            if let Some(handle) = task.handle {
                handle.abort();
            }
            // Remove partial file.
            let _ = async_fs::remove_file(&task.output_path).await;
            Ok(())
        } else {
            Err(SnapSaveError::Download(format!("unknown download id: {id}")))
        }
    }

    /// Get current progress for a download.
    pub async fn get_progress(&self, id: &str) -> Result<DownloadProgress> {
        let tasks = self.tasks.lock().await;
        let task = tasks
            .get(id)
            .ok_or_else(|| SnapSaveError::Download(format!("unknown download id: {id}")))?;

        Ok(DownloadProgress {
            download_id: id.to_string(),
            downloaded_bytes: *task.downloaded_bytes.lock().await,
            total_bytes: *task.total_bytes.lock().await,
            speed_bps: 0,
            status: *task.status.lock().await,
        })
    }
}

impl Default for DownloadEngine {
    fn default() -> Self {
        Self::new()
    }
}

// ── Core download logic ────────────────────────────────────────────

/// Download with retry and exponential backoff.
async fn download_with_retry(
    client: &Client,
    url: &str,
    output_path: &Path,
    id: &str,
    downloaded: &Arc<Mutex<u64>>,
    total: &Arc<Mutex<Option<u64>>>,
    status: &Arc<Mutex<DownloadStatus>>,
    cancel: &tokio_util::sync::CancellationToken,
    progress: &ProgressCallback,
) -> Result<()> {
    let mut last_err = None;

    for attempt in 0..MAX_RETRIES {
        if cancel.is_cancelled() {
            return Ok(());
        }

        match download_streaming(client, url, output_path, id, downloaded, total, status, cancel, progress).await {
            Ok(()) => return Ok(()),
            Err(e) => {
                warn!(id = %id, attempt, error = %e, "download attempt failed, retrying");
                last_err = Some(e);
                if attempt + 1 < MAX_RETRIES {
                    let delay = Duration::from_millis(500 * 2u64.pow(attempt));
                    tokio::time::sleep(delay).await;
                }
            }
        }
    }

    Err(last_err.unwrap_or_else(|| SnapSaveError::Download("unknown error".into())))
}

/// Sentinel error text used to fall back from parallel chunks to a single stream.
const RANGE_UNSUPPORTED: &str = "__range_unsupported__";

/// Probe whether the server honours `Range` with a 1-byte request.
///
/// `Accept-Ranges: bytes` is only a hint — plenty of servers advertise it and then
/// answer `200` anyway, which silently corrupts a multi-part download.
async fn supports_ranges(client: &Client, url: &str) -> bool {
    match client
        .get(url)
        .header("Range", "bytes=0-0")
        .send()
        .await
    {
        Ok(resp) => {
            resp.status() == reqwest::StatusCode::PARTIAL_CONTENT
                && resp.headers().get("content-range").is_some()
        }
        Err(_) => false,
    }
}

/// Stream download to disk with resume support via Range headers.
async fn download_streaming(
    client: &Client,
    url: &str,
    output_path: &Path,
    id: &str,
    downloaded: &Arc<Mutex<u64>>,
    total: &Arc<Mutex<Option<u64>>>,
    status: &Arc<Mutex<DownloadStatus>>,
    cancel: &tokio_util::sync::CancellationToken,
    progress: &ProgressCallback,
) -> Result<()> {
    // Check how much we already have on disk (for resume).
    let mut existing_bytes = if output_path.exists() {
        async_fs::metadata(output_path).await?.len()
    } else {
        0
    };

    // Request, retrying once without Range if the server ignores it.
    let mut use_range = existing_bytes > 0;
    let response = loop {
        let mut req = client.get(url);
        if use_range {
            req = req.header("Range", format!("bytes={}-", existing_bytes));
        }

        let resp = req
            .send()
            .await?
            .error_for_status()
            .map_err(|e| SnapSaveError::Download(e.to_string()))?;

        if use_range && resp.status() != reqwest::StatusCode::PARTIAL_CONTENT {
            // The server sent the whole body instead of the requested range. Appending it
            // to the partial file would duplicate the prefix, so start over from zero.
            use_range = false;
            existing_bytes = 0;
            *downloaded.lock().await = 0;
            continue;
        }

        break resp;
    };

    // Determine total size.
    let content_length = response.content_length();
    let total_size = if existing_bytes > 0 {
        content_length.map(|cl| cl + existing_bytes)
    } else {
        content_length
    };
    *total.lock().await = total_size;
    *downloaded.lock().await = existing_bytes;

    // Check whether we should use parallel chunks (only on fresh downloads
    // when the server reports a large Content-Length and accepts ranges).
    if existing_bytes == 0 {
        if let Some(ts) = total_size {
            let accept_ranges = response
                .headers()
                .get("accept-ranges")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .contains("bytes");

            if ts >= CHUNK_SPLIT_THRESHOLD && accept_ranges && supports_ranges(client, url).await {
                // Drop the initial response and switch to parallel chunk mode.
                drop(response);
                return download_parallel_chunks(
                    client, url, output_path, id, ts, downloaded, total, status, cancel, progress,
                )
                .await;
            }
        }
    }

    // Ensure parent directory exists.
    if let Some(parent) = output_path.parent() {
        async_fs::create_dir_all(parent).await?;
    }

    // Open for truncation on a fresh/restarted transfer, append when resuming.
    let mut file = if existing_bytes == 0 {
        tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(output_path)
            .await?
    } else {
        tokio::fs::OpenOptions::new()
            .append(true)
            .open(output_path)
            .await?
    };

    let mut bytes_since_last = 0u64;
    let mut last_progress = Instant::now();

    use futures_util::StreamExt;
    let mut stream = response.bytes_stream();

    while let Some(chunk_result) = tokio::select! {
        chunk = stream.next() => chunk,
        _ = cancel.cancelled() => None,
    } {
        let chunk = chunk_result.map_err(|e| SnapSaveError::Network(e.to_string()))?;
        file.write_all(&chunk).await?;

        let n = chunk.len() as u64;
        {
            let mut d = downloaded.lock().await;
            *d += n;
        }
        bytes_since_last += n;

        // Rate-limit progress callbacks to roughly every 200 ms.
        if last_progress.elapsed() >= Duration::from_millis(200) {
            let chunk_elapsed = last_progress.elapsed().as_secs_f64().max(0.001);
            let speed = (bytes_since_last as f64 / chunk_elapsed) as u64;
            let current_downloaded = *downloaded.lock().await;

            progress(DownloadProgress {
                download_id: id.to_string(),
                downloaded_bytes: current_downloaded,
                total_bytes: *total.lock().await,
                speed_bps: speed,
                status: *status.lock().await,
            });

            bytes_since_last = 0;
            last_progress = Instant::now();
        }
    }

    file.flush().await?;

    if cancel.is_cancelled() {
        return Ok(());
    }

    // A stream that ends early (dropped connection) must not be reported as success: the
    // retry loop can then resume it with a Range request instead of leaving a truncated
    // file behind with a green tick in the UI.
    if let Some(expected) = *total.lock().await {
        let actual = *downloaded.lock().await;
        if actual < expected {
            return Err(SnapSaveError::Download(format!(
                "incomplete transfer: {} of {} bytes received",
                actual, expected
            )));
        }
    }

    Ok(())
}

/// Download a file in parallel chunks and merge.
async fn download_parallel_chunks(
    client: &Client,
    url: &str,
    output_path: &Path,
    id: &str,
    total_size: u64,
    downloaded: &Arc<Mutex<u64>>,
    total: &Arc<Mutex<Option<u64>>>,
    status: &Arc<Mutex<DownloadStatus>>,
    cancel: &tokio_util::sync::CancellationToken,
    progress: &ProgressCallback,
) -> Result<()> {
    if let Some(parent) = output_path.parent() {
        async_fs::create_dir_all(parent).await?;
    }

    // Calculate chunk ranges.
    let mut ranges: Vec<(u64, u64)> = Vec::new();
    let mut offset = 0u64;
    while offset < total_size {
        let end = (offset + CHUNK_SIZE - 1).min(total_size - 1);
        ranges.push((offset, end));
        offset = end + 1;
    }

    let chunk_dir = output_path.with_extension("parts");
    async_fs::create_dir_all(&chunk_dir).await?;

    // Download each chunk concurrently (bounded by the engine-wide semaphore).
    let mut handles: Vec<JoinHandle<Result<PathBuf>>> = Vec::new();

    for (i, (start, end)) in ranges.iter().enumerate() {
        let client = client.clone();
        let url = url.to_string();
        let part_path = chunk_dir.join(format!("part_{i:06}"));
        let range_start = *start;
        let range_end = *end;
        let dl = Arc::clone(downloaded);
        let tot = Arc::clone(total);
        let stat = Arc::clone(status);
        let prog = Arc::clone(progress);
        let cancel = cancel.clone();
        let dl_id = id.to_string();

        let h = tokio::spawn(async move {
            if cancel.is_cancelled() {
                return Err(SnapSaveError::Download("cancelled".into()));
            }

            let resp = client
                .get(&url)
                .header("Range", format!("bytes={range_start}-{range_end}"))
                .send()
                .await?
                .error_for_status()
                .map_err(|e| SnapSaveError::Download(e.to_string()))?;

            // If the server ignored the range it returned the whole file; writing that as
            // one "part" would make the merged output many times too large.
            if resp.status() != reqwest::StatusCode::PARTIAL_CONTENT {
                return Err(SnapSaveError::Download(RANGE_UNSUPPORTED.into()));
            }

            let bytes = resp.bytes().await.map_err(|e| SnapSaveError::Network(e.to_string()))?;

            async_fs::write(&part_path, &bytes).await?;

            {
                let mut d = dl.lock().await;
                *d += bytes.len() as u64;
            }

            let current = *dl.lock().await;
            prog(DownloadProgress {
                download_id: dl_id,
                downloaded_bytes: current,
                total_bytes: *tot.lock().await,
                speed_bps: 0,
                status: *stat.lock().await,
            });

            Ok(part_path)
        });

        handles.push(h);
    }

    // Collect results.
    let mut part_paths = Vec::new();
    for h in handles {
        let outcome = h
            .await
            .map_err(|e| SnapSaveError::Download(e.to_string()))?;
        match outcome {
            Ok(path) => part_paths.push(path),
            Err(e) => {
                let _ = async_fs::remove_dir_all(&chunk_dir).await;
                return Err(e);
            }
        }
    }

    // Merge chunks into final file.
    let mut output_file = async_fs::File::create(output_path).await?;
    for part_path in &part_paths {
        let data = async_fs::read(part_path).await?;
        output_file.write_all(&data).await?;
    }
    output_file.flush().await?;

    // Clean up chunk directory.
    let _ = async_fs::remove_dir_all(&chunk_dir).await;

    info!(id = %id, size = total_size, "parallel chunk download complete");
    Ok(())
}

// ── HLS download ───────────────────────────────────────────────────

/// Download an HLS (m3u8) stream: parse the playlist, download each segment,
/// and concatenate into the output file.
async fn download_hls(
    client: &Client,
    url: &str,
    output_path: &Path,
    id: &str,
    downloaded: &Arc<Mutex<u64>>,
    total: &Arc<Mutex<Option<u64>>>,
    status: &Arc<Mutex<DownloadStatus>>,
    cancel: &tokio_util::sync::CancellationToken,
    progress: &ProgressCallback,
) -> Result<()> {
    if let Some(parent) = output_path.parent() {
        async_fs::create_dir_all(parent).await?;
    }

    // Fetch the playlist (resolving any master playlists iteratively).
    let mut current_url = url.to_string();
    let segment_uris: Vec<String> = loop {
        let playlist_text = client
            .get(&current_url)
            .send()
            .await?
            .text()
            .await
            .map_err(|e| SnapSaveError::Network(e.to_string()))?;

        let parsed = m3u8_rs::parse_playlist_res(playlist_text.as_bytes())
            .map_err(|e| SnapSaveError::Download(format!("failed to parse m3u8: {e:?}")))?;

        match parsed {
            m3u8_rs::Playlist::MasterPlaylist(master) => {
                let best = master
                    .variants
                    .iter()
                    .max_by_key(|v| v.bandwidth)
                    .ok_or_else(|| SnapSaveError::Download("empty master playlist".into()))?;
                current_url = resolve_url(&current_url, &best.uri);
            }
            m3u8_rs::Playlist::MediaPlaylist(media) => {
                break media
                    .segments
                    .iter()
                    .map(|seg| resolve_url(&current_url, &seg.uri))
                    .collect();
            }
        }
    };

    // HLS has no upfront byte total: report an unknown total and real byte progress.
    // (Previously this stored the *segment count* in a byte field, so the UI showed
    // e.g. "412 B" as the size of a video.)
    *total.lock().await = None;
    *downloaded.lock().await = 0;

    let mut output_file = async_fs::File::create(output_path).await?;

    for (i, seg_url) in segment_uris.iter().enumerate() {
        if cancel.is_cancelled() {
            return Ok(());
        }

        // Retry each segment individually.
        let mut seg_data = None;
        for attempt in 0..MAX_RETRIES {
            match client.get(seg_url).send().await {
                Ok(resp) => match resp.bytes().await {
                    Ok(bytes) => {
                        seg_data = Some(bytes);
                        break;
                    }
                    Err(e) => {
                        warn!(segment = i, attempt, error = %e, "segment download failed");
                    }
                },
                Err(e) => {
                    warn!(segment = i, attempt, error = %e, "segment request failed");
                }
            }
            tokio::time::sleep(Duration::from_millis(500 * 2u64.pow(attempt))).await;
        }

        let data =
            seg_data.ok_or_else(|| SnapSaveError::Download(format!("segment {i} failed after retries")))?;

        output_file.write_all(&data).await?;

        let written_total = {
            let mut d = downloaded.lock().await;
            *d += data.len() as u64;
            *d
        };

        progress(DownloadProgress {
            download_id: id.to_string(),
            downloaded_bytes: written_total,
            total_bytes: None,
            speed_bps: 0,
            status: *status.lock().await,
        });
    }

    output_file.flush().await?;
    info!(id = %id, segments = segment_uris.len(), "HLS download complete");
    Ok(())
}

// ── Helpers ────────────────────────────────────────────────────────

/// Resolve a potentially relative URL against a base URL.
fn resolve_url(base: &str, relative: &str) -> String {
    if relative.starts_with("http://") || relative.starts_with("https://") {
        return relative.to_string();
    }
    if let Ok(base_url) = url::Url::parse(base) {
        if let Ok(resolved) = base_url.join(relative) {
            return resolved.to_string();
        }
    }
    relative.to_string()
}

/// Send a progress update snapshot.
async fn send_progress(
    id: &str,
    downloaded: &Arc<Mutex<u64>>,
    total: &Arc<Mutex<Option<u64>>>,
    status: &Arc<Mutex<DownloadStatus>>,
    progress: &ProgressCallback,
) {
    progress(DownloadProgress {
        download_id: id.to_string(),
        downloaded_bytes: *downloaded.lock().await,
        total_bytes: *total.lock().await,
        speed_bps: 0,
        status: *status.lock().await,
    });
}
