use reqwest::Client;
use serde_json::Value;
use crate::models::*;
use super::Extractor;

pub struct TikTokExtractor;

impl TikTokExtractor {
    pub fn new() -> Self {
        Self
    }

    /// Resolve short links like vm.tiktok.com to the full URL
    async fn resolve_short_url(&self, client: &Client, url: &str) -> Result<String> {
        if url.contains("vm.tiktok.com") || url.contains("vt.tiktok.com") {
            let resp = client
                .head(url)
                .send()
                .await?;
            Ok(resp.url().to_string())
        } else {
            Ok(url.to_string())
        }
    }

    /// Try to get video info via TikTok's embed/oembed endpoint
    async fn try_oembed(&self, client: &Client, url: &str) -> Result<MediaInfo> {
        let oembed_url = format!(
            "https://www.tiktok.com/oembed?url={}",
            urlencoding::encode(url)
        );

        let resp = client
            .get(&oembed_url)
            .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36")
            .send()
            .await?
            .json::<Value>()
            .await
            .map_err(|e| SnapSaveError::ExtractionFailed(e.to_string()))?;

        let title = resp["title"].as_str().unwrap_or("TikTok Video").to_string();
        let thumbnail = resp["thumbnail_url"].as_str().map(|s| s.to_string());
        let author = resp["author_name"].as_str().map(|s| s.to_string());

        Ok(MediaInfo {
            platform: Platform::TikTok,
            original_url: url.to_string(),
            title,
            thumbnail,
            author,
            duration: None,
            formats: vec![], // Will be filled by the page-scraping method or backend
        })
    }

    /// Scrape the actual page for video download URLs
    /// TikTok frequently changes their page structure, so this uses
    /// multiple fallback strategies
    async fn scrape_page(&self, client: &Client, url: &str) -> Result<Vec<MediaFormat>> {
        let resp = client
            .get(url)
            .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
            .header("Accept", "text/html,application/xhtml+xml")
            .header("Accept-Language", "en-US,en;q=0.9")
            .send()
            .await?
            .text()
            .await
            .map_err(|e| SnapSaveError::ExtractionFailed(e.to_string()))?;

        let mut formats = Vec::new();

        // Strategy 1: Look for __UNIVERSAL_DATA_FOR_REHYDRATION__ script tag
        if let Some(json_data) = extract_json_from_script(&resp, "__UNIVERSAL_DATA_FOR_REHYDRATION__") {
            if let Some(video_data) = extract_video_from_universal_data(&json_data) {
                formats.extend(video_data);
            }
        }

        // Strategy 2: Look for SIGI_STATE or similar data stores
        if formats.is_empty() {
            if let Some(json_data) = extract_json_from_script(&resp, "SIGI_STATE") {
                if let Some(video_data) = extract_video_from_sigi_state(&json_data) {
                    formats.extend(video_data);
                }
            }
        }

        // Strategy 3: Look for direct video URLs in the page source
        if formats.is_empty() {
            let video_url_re = regex::Regex::new(r#"https?://[^"'\s]+\.mp4[^"'\s]*"#).unwrap();
            for cap in video_url_re.find_iter(&resp) {
                let video_url = cap.as_str().replace("\\u002F", "/").replace("\\/", "/");
                formats.push(MediaFormat {
                    format_id: format!("video_{}", formats.len()),
                    url: video_url,
                    quality: "720p".to_string(),
                    media_type: MediaType::Video,
                    file_ext: "mp4".to_string(),
                    file_size: None,
                    width: Some(720),
                    height: Some(1280),
                    bitrate: None,
                });
            }
        }

        if formats.is_empty() {
            return Err(SnapSaveError::ExtractionFailed(
                "Could not find video URL in TikTok page. The page structure may have changed.".into()
            ));
        }

        Ok(formats)
    }
}

#[async_trait::async_trait]
impl Extractor for TikTokExtractor {
    fn platform(&self) -> Platform {
        Platform::TikTok
    }

    fn can_handle(&self, url: &str) -> bool {
        let lower = url.to_lowercase();
        lower.contains("tiktok.com")
    }

    async fn extract(&self, client: &Client, url: &str) -> Result<MediaInfo> {
        // 1. Resolve short URLs
        let resolved = self.resolve_short_url(client, url).await?;

        // 2. Get basic info via oembed
        let mut info = self.try_oembed(client, &resolved).await.unwrap_or(MediaInfo {
            platform: Platform::TikTok,
            original_url: resolved.clone(),
            title: "TikTok Video".to_string(),
            thumbnail: None,
            author: None,
            duration: None,
            formats: vec![],
        });

        // 3. Scrape the page for actual download URLs
        match self.scrape_page(client, &resolved).await {
            Ok(formats) => info.formats = formats,
            Err(e) => {
                tracing::warn!("TikTok page scraping failed: {e}. Formats will be empty; backend fallback needed.");
                // Return info with empty formats — the Android layer can try the backend
            }
        }

        Ok(info)
    }
}

/// Extract JSON object from a script tag that assigns to a variable name
fn extract_json_from_script(html: &str, var_name: &str) -> Option<Value> {
    let pattern = format!(r#"<script[^>]*>\s*window\[['"]{}['"]\]\s*=\s*"#, regex::escape(var_name));
    let re = regex::Regex::new(&pattern).ok()?;

    if let Some(m) = re.find(html) {
        let rest = &html[m.end()..];
        // Find the matching closing of the JSON object
        let mut depth = 0;
        let mut in_string = false;
        let mut escape = false;
        let mut end_idx = 0;

        for (i, ch) in rest.char_indices() {
            if escape {
                escape = false;
                continue;
            }
            match ch {
                '\\' if in_string => escape = true,
                '"' => in_string = !in_string,
                '{' | '[' if !in_string => depth += 1,
                '}' | ']' if !in_string => {
                    depth -= 1;
                    if depth == 0 {
                        end_idx = i + 1;
                        break;
                    }
                }
                _ => {}
            }
        }

        if end_idx > 0 {
            return serde_json::from_str(&rest[..end_idx]).ok();
        }
    }

    None
}

fn extract_video_from_universal_data(data: &Value) -> Option<Vec<MediaFormat>> {
    // Navigate the __UNIVERSAL_DATA_FOR_REHYDRATION__ structure
    let default_scope = data.get("__DEFAULT_SCOPE__")?;
    let detail = default_scope.get("webapp.video-detail")
        .or_else(|| default_scope.get("webapp.video.detail"))?;
    let item_info = detail.get("itemInfo")?.get("itemStruct")?;
    let video = item_info.get("video")?;

    let mut formats = Vec::new();

    // No-watermark download URL
    if let Some(play_addr) = video.get("playAddr").and_then(|v| v.as_str()) {
        formats.push(MediaFormat {
            format_id: "video_hd".to_string(),
            url: play_addr.to_string(),
            quality: format!("{}p", video.get("height").and_then(|h| h.as_u64()).unwrap_or(720)),
            media_type: MediaType::Video,
            file_ext: "mp4".to_string(),
            file_size: None,
            width: video.get("width").and_then(|w| w.as_u64()).map(|w| w as u32),
            height: video.get("height").and_then(|h| h.as_u64()).map(|h| h as u32),
            bitrate: None,
        });
    }

    // Download URL (sometimes different quality)
    if let Some(download_addr) = video.get("downloadAddr").and_then(|v| v.as_str()) {
        formats.push(MediaFormat {
            format_id: "video_download".to_string(),
            url: download_addr.to_string(),
            quality: "original".to_string(),
            media_type: MediaType::Video,
            file_ext: "mp4".to_string(),
            file_size: None,
            width: None,
            height: None,
            bitrate: None,
        });
    }

    // Music/audio track
    if let Some(music) = item_info.get("music") {
        if let Some(play_url) = music.get("playUrl").and_then(|v| v.as_str()) {
            formats.push(MediaFormat {
                format_id: "audio".to_string(),
                url: play_url.to_string(),
                quality: "128kbps".to_string(),
                media_type: MediaType::Audio,
                file_ext: "m4a".to_string(),
                file_size: None,
                width: None,
                height: None,
                bitrate: Some(128),
            });
        }
    }

    if formats.is_empty() { None } else { Some(formats) }
}

fn extract_video_from_sigi_state(data: &Value) -> Option<Vec<MediaFormat>> {
    let items = data.get("ItemModule")?;
    let first_item = items.as_object()?.values().next()?;
    let video = first_item.get("video")?;

    let mut formats = Vec::new();

    if let Some(play_addr) = video.get("playAddr").and_then(|v| v.as_str()) {
        formats.push(MediaFormat {
            format_id: "video_hd".to_string(),
            url: play_addr.to_string(),
            quality: "720p".to_string(),
            media_type: MediaType::Video,
            file_ext: "mp4".to_string(),
            file_size: None,
            width: Some(720),
            height: Some(1280),
            bitrate: None,
        });
    }

    if formats.is_empty() { None } else { Some(formats) }
}
