use reqwest::Client;
use serde_json::Value;
use crate::models::*;
use super::Extractor;

pub struct PinterestExtractor;

impl PinterestExtractor {
    pub fn new() -> Self {
        Self
    }

    const UA: &'static str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";

    /// Resolve pin.it short URLs
    async fn resolve_url(&self, client: &Client, url: &str) -> Result<String> {
        if url.contains("pin.it") {
            let resp = client
                .head(url)
                .header("User-Agent", Self::UA)
                .send()
                .await?;
            Ok(resp.url().to_string())
        } else {
            Ok(url.to_string())
        }
    }

    /// Extract pin ID from URL
    fn extract_pin_id(url: &str) -> Option<String> {
        let re = regex::Regex::new(r"pinterest\.com/pin/(\d+)").ok()?;
        re.captures(url).and_then(|c| c.get(1)).map(|m| m.as_str().to_string())
    }

    /// Scrape the pin page for video and image data
    async fn scrape_page(&self, client: &Client, url: &str) -> Result<(MediaInfo, Vec<MediaFormat>)> {
        let resp = client
            .get(url)
            .header("User-Agent", Self::UA)
            .header("Accept", "text/html,application/xhtml+xml")
            .header("Accept-Language", "en-US,en;q=0.9")
            .send()
            .await?
            .text()
            .await
            .map_err(|e| SnapSaveError::ExtractionFailed(e.to_string()))?;

        let mut formats = Vec::new();
        let mut title = "Pinterest Pin".to_string();
        let mut thumbnail = None;
        let mut author = None;

        // Try to extract the initial pin data from __PWS_DATA__ or similar script tags
        if let Some(data) = extract_pws_data(&resp) {
            if let Some(pin_data) = find_pin_data(&data) {
                // Extract metadata
                title = pin_data["title"].as_str()
                    .or_else(|| pin_data["grid_title"].as_str())
                    .or_else(|| pin_data["description"].as_str())
                    .unwrap_or("Pinterest Pin")
                    .to_string();

                author = pin_data.pointer("/pinner/full_name")
                    .or_else(|| pin_data.pointer("/pinner/username"))
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());

                // Check for video content
                if let Some(video_data) = pin_data.get("videos") {
                    if let Some(video_list) = video_data.get("video_list").and_then(|v| v.as_object()) {
                        for (key, video) in video_list {
                            if let Some(video_url) = video["url"].as_str() {
                                let width = video["width"].as_u64().map(|v| v as u32);
                                let height = video["height"].as_u64().map(|v| v as u32);
                                let quality = match height {
                                    Some(h) => format!("{}p", h),
                                    None => key.clone(),
                                };
                                formats.push(MediaFormat {
                                    format_id: format!("video_{}", key),
                                    url: video_url.to_string(),
                                    quality,
                                    media_type: MediaType::Video,
                                    file_ext: "mp4".to_string(),
                                    file_size: None,
                                    width,
                                    height,
                                    bitrate: None,
                                });
                            }
                        }
                    }
                }

                // Extract the highest resolution image
                if let Some(images) = pin_data.get("images").and_then(|i| i.as_object()) {
                    // Try to get the "orig" key first (highest resolution)
                    let best_image = images.get("orig")
                        .or_else(|| images.get("1200x"))
                        .or_else(|| images.get("736x"))
                        .or_else(|| images.values().last());

                    if let Some(img) = best_image {
                        if let Some(img_url) = img["url"].as_str() {
                            thumbnail = Some(img_url.to_string());
                            // For image pins (no video), add the image as a format
                            if formats.is_empty() {
                                formats.push(MediaFormat {
                                    format_id: "image_orig".to_string(),
                                    url: img_url.to_string(),
                                    quality: "original".to_string(),
                                    media_type: MediaType::Photo,
                                    file_ext: infer_image_ext(img_url),
                                    file_size: None,
                                    width: img["width"].as_u64().map(|v| v as u32),
                                    height: img["height"].as_u64().map(|v| v as u32),
                                    bitrate: None,
                                });
                            }
                        }
                    }
                }

                // Also try the "image_signature" to build a pinimg URL for original
                if formats.is_empty() {
                    if let Some(sig) = pin_data["image_signature"].as_str() {
                        let orig_url = format!("https://i.pinimg.com/originals/{}/{}/{}/{}.jpg",
                            &sig[0..2], &sig[2..4], &sig[4..6], sig);
                        formats.push(MediaFormat {
                            format_id: "image_sig".to_string(),
                            url: orig_url,
                            quality: "original".to_string(),
                            media_type: MediaType::Photo,
                            file_ext: "jpg".to_string(),
                            file_size: None,
                            width: None,
                            height: None,
                            bitrate: None,
                        });
                    }
                }
            }
        }

        // Fallback: og:video and og:image meta tags
        if formats.is_empty() {
            let document = scraper::Html::parse_document(&resp);
            if let Ok(sel) = scraper::Selector::parse(r#"meta[property="og:video"]"#) {
                for el in document.select(&sel) {
                    if let Some(content) = el.value().attr("content") {
                        formats.push(MediaFormat {
                            format_id: format!("og_video_{}", formats.len()),
                            url: content.to_string(),
                            quality: "unknown".to_string(),
                            media_type: MediaType::Video,
                            file_ext: "mp4".to_string(),
                            file_size: None,
                            width: None,
                            height: None,
                            bitrate: None,
                        });
                    }
                }
            }

            if formats.is_empty() {
                if let Ok(sel) = scraper::Selector::parse(r#"meta[property="og:image"]"#) {
                    if let Some(el) = document.select(&sel).next() {
                        if let Some(content) = el.value().attr("content") {
                            thumbnail = Some(content.to_string());
                            formats.push(MediaFormat {
                                format_id: "og_image_0".to_string(),
                                url: content.to_string(),
                                quality: "original".to_string(),
                                media_type: MediaType::Photo,
                                file_ext: infer_image_ext(content),
                                file_size: None,
                                width: None,
                                height: None,
                                bitrate: None,
                            });
                        }
                    }
                }
            }

            // Extract title from og:title
            if let Ok(sel) = scraper::Selector::parse(r#"meta[property="og:title"]"#) {
                if let Some(el) = document.select(&sel).next() {
                    if let Some(content) = el.value().attr("content") {
                        title = content.to_string();
                    }
                }
            }
        }

        // Sort video formats by height descending (highest quality first)
        formats.sort_by(|a, b| b.height.unwrap_or(0).cmp(&a.height.unwrap_or(0)));

        let info = MediaInfo {
            platform: Platform::Pinterest,
            original_url: url.to_string(),
            title,
            thumbnail,
            author,
            duration: None,
            formats: vec![],
        };

        Ok((info, formats))
    }
}

#[async_trait::async_trait]
impl Extractor for PinterestExtractor {
    fn platform(&self) -> Platform {
        Platform::Pinterest
    }

    fn can_handle(&self, url: &str) -> bool {
        let lower = url.to_lowercase();
        lower.contains("pinterest.com") || lower.contains("pin.it")
    }

    async fn extract(&self, client: &Client, url: &str) -> Result<MediaInfo> {
        let resolved = self.resolve_url(client, url).await?;

        match self.scrape_page(client, &resolved).await {
            Ok((mut info, formats)) => {
                info.formats = formats;
                if info.formats.is_empty() {
                    tracing::warn!("Pinterest: no formats extracted for {url}. Backend fallback may be needed.");
                }
                Ok(info)
            }
            Err(e) => {
                tracing::warn!("Pinterest page scraping failed: {e}");
                Ok(MediaInfo {
                    platform: Platform::Pinterest,
                    original_url: url.to_string(),
                    title: "Pinterest Pin".to_string(),
                    thumbnail: None,
                    author: None,
                    duration: None,
                    formats: vec![],
                })
            }
        }
    }
}

/// Extract __PWS_DATA__ or similar initial state JSON from the page
fn extract_pws_data(html: &str) -> Option<Value> {
    // Try __PWS_DATA__
    let re = regex::Regex::new(r#"<script[^>]*id="__PWS_DATA__"[^>]*>(.+?)</script>"#).ok()?;
    if let Some(caps) = re.captures(html) {
        if let Ok(val) = serde_json::from_str::<Value>(caps.get(1)?.as_str()) {
            return Some(val);
        }
    }

    // Try initial-state script
    let re2 = regex::Regex::new(r#"<script[^>]*id="initial-state"[^>]*>(.+?)</script>"#).ok()?;
    if let Some(caps) = re2.captures(html) {
        if let Ok(val) = serde_json::from_str::<Value>(caps.get(1)?.as_str()) {
            return Some(val);
        }
    }

    // Generic: look for large JSON objects in script tags
    let re3 = regex::Regex::new(r#"<script[^>]*>\s*window\.__INITIAL_STATE__\s*=\s*(\{.+?\});\s*</script>"#).ok()?;
    if let Some(caps) = re3.captures(html) {
        if let Ok(val) = serde_json::from_str::<Value>(caps.get(1)?.as_str()) {
            return Some(val);
        }
    }

    None
}

/// Recursively find pin data inside a nested JSON structure
fn find_pin_data(data: &Value) -> Option<&Value> {
    // Direct access patterns
    if let Some(pin) = data.pointer("/props/initialReduxState/pins") {
        if let Some(obj) = pin.as_object() {
            return obj.values().next();
        }
    }

    // Newer structure
    if let Some(resources) = data.pointer("/resourceResponses") {
        if let Some(arr) = resources.as_array() {
            for resource in arr {
                if let Some(pin) = resource.pointer("/response/data") {
                    if pin.get("videos").is_some() || pin.get("images").is_some() {
                        return Some(pin);
                    }
                }
            }
        }
    }

    // Try to find any object with an "images" key by walking the tree (limited depth)
    find_pin_node(data, 0)
}

fn find_pin_node(data: &Value, depth: usize) -> Option<&Value> {
    if depth > 6 { return None; }

    if let Some(obj) = data.as_object() {
        // If this object has "images" and optionally "videos", it's likely pin data
        if obj.contains_key("images") && (obj.contains_key("id") || obj.contains_key("title") || obj.contains_key("description")) {
            return Some(data);
        }
        for (_, v) in obj {
            if let Some(found) = find_pin_node(v, depth + 1) {
                return Some(found);
            }
        }
    } else if let Some(arr) = data.as_array() {
        for v in arr {
            if let Some(found) = find_pin_node(v, depth + 1) {
                return Some(found);
            }
        }
    }

    None
}

/// Infer image file extension from URL
fn infer_image_ext(url: &str) -> String {
    if url.contains(".png") { "png".to_string() }
    else if url.contains(".gif") { "gif".to_string() }
    else if url.contains(".webp") { "webp".to_string() }
    else { "jpg".to_string() }
}
