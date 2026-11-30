use reqwest::Client;
use crate::models::*;
use super::Extractor;

pub struct FacebookExtractor;

impl FacebookExtractor {
    pub fn new() -> Self {
        Self
    }

    const UA: &'static str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";

    /// Resolve fb.watch and other short URLs to the canonical URL
    async fn resolve_url(&self, client: &Client, url: &str) -> Result<String> {
        if url.contains("fb.watch") {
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

    /// Scrape the page for video URLs embedded in page source JSON
    async fn scrape_page(&self, client: &Client, url: &str) -> Result<Vec<MediaFormat>> {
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

        // Strategy 1: Look for browser_native_hd_url / browser_native_sd_url in JSON blobs
        if let Some(hd_url) = extract_json_string_value(&resp, "browser_native_hd_url") {
            formats.push(MediaFormat {
                format_id: "video_hd".to_string(),
                url: unescape_fb_url(&hd_url),
                quality: "HD".to_string(),
                media_type: MediaType::Video,
                file_ext: "mp4".to_string(),
                file_size: None,
                width: Some(1280),
                height: Some(720),
                bitrate: None,
            });
        }

        if let Some(sd_url) = extract_json_string_value(&resp, "browser_native_sd_url") {
            formats.push(MediaFormat {
                format_id: "video_sd".to_string(),
                url: unescape_fb_url(&sd_url),
                quality: "SD".to_string(),
                media_type: MediaType::Video,
                file_ext: "mp4".to_string(),
                file_size: None,
                width: Some(640),
                height: Some(360),
                bitrate: None,
            });
        }

        // Strategy 2: Look for playable_url / playable_url_quality_hd
        if formats.is_empty() {
            if let Some(play_url) = extract_json_string_value(&resp, "playable_url_quality_hd") {
                formats.push(MediaFormat {
                    format_id: "playable_hd".to_string(),
                    url: unescape_fb_url(&play_url),
                    quality: "HD".to_string(),
                    media_type: MediaType::Video,
                    file_ext: "mp4".to_string(),
                    file_size: None,
                    width: None,
                    height: None,
                    bitrate: None,
                });
            }
            if let Some(play_url) = extract_json_string_value(&resp, "playable_url") {
                formats.push(MediaFormat {
                    format_id: "playable_sd".to_string(),
                    url: unescape_fb_url(&play_url),
                    quality: "SD".to_string(),
                    media_type: MediaType::Video,
                    file_ext: "mp4".to_string(),
                    file_size: None,
                    width: None,
                    height: None,
                    bitrate: None,
                });
            }
        }

        // Strategy 3: og:video meta tag
        if formats.is_empty() {
            if let Some(og_formats) = extract_og_video(&resp) {
                formats.extend(og_formats);
            }
        }

        // Strategy 4: Direct .mp4 URL regex fallback
        if formats.is_empty() {
            let video_re = regex::Regex::new(r#"https?://video[^"'\s]*?fbcdn[^"'\s]*?\.mp4[^"'\s]*"#).unwrap();
            for cap in video_re.find_iter(&resp) {
                let video_url = unescape_fb_url(cap.as_str());
                formats.push(MediaFormat {
                    format_id: format!("video_{}", formats.len()),
                    url: video_url,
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

        if formats.is_empty() {
            return Err(SnapSaveError::ExtractionFailed(
                "Could not find video URL in Facebook page. The video may be private or the page structure changed.".into()
            ));
        }

        Ok(formats)
    }
}

#[async_trait::async_trait]
impl Extractor for FacebookExtractor {
    fn platform(&self) -> Platform {
        Platform::Facebook
    }

    fn can_handle(&self, url: &str) -> bool {
        let lower = url.to_lowercase();
        lower.contains("facebook.com")
            || lower.contains("fb.watch")
            || lower.contains("fb.com")
    }

    async fn extract(&self, client: &Client, url: &str) -> Result<MediaInfo> {
        let resolved = self.resolve_url(client, url).await?;

        let mut info = MediaInfo {
            platform: Platform::Facebook,
            original_url: resolved.clone(),
            title: "Facebook Video".to_string(),
            thumbnail: None,
            author: None,
            duration: None,
            formats: vec![],
        };

        // Try to extract title and thumbnail from og tags
        if let Ok(html) = client
            .get(&resolved)
            .header("User-Agent", Self::UA)
            .send()
            .await
            .and_then(|r| Ok(r))
        {
            if let Ok(text) = html.text().await {
                let document = scraper::Html::parse_document(&text);
                if let Ok(sel) = scraper::Selector::parse(r#"meta[property="og:title"]"#) {
                    if let Some(el) = document.select(&sel).next() {
                        if let Some(content) = el.value().attr("content") {
                            info.title = content.to_string();
                        }
                    }
                }
                if let Ok(sel) = scraper::Selector::parse(r#"meta[property="og:image"]"#) {
                    if let Some(el) = document.select(&sel).next() {
                        if let Some(content) = el.value().attr("content") {
                            info.thumbnail = Some(content.to_string());
                        }
                    }
                }
            }
        }

        // Scrape for video download URLs
        match self.scrape_page(client, &resolved).await {
            Ok(formats) => info.formats = formats,
            Err(e) => {
                tracing::warn!("Facebook page scraping failed: {e}. Formats will be empty; backend fallback needed.");
            }
        }

        Ok(info)
    }
}

/// Extract a JSON string value like "key":"value" from raw page source
fn extract_json_string_value(html: &str, key: &str) -> Option<String> {
    let pattern = format!(r#""{}"\s*:\s*"([^"]+)""#, regex::escape(key));
    let re = regex::Regex::new(&pattern).ok()?;
    let caps = re.captures(html)?;
    Some(caps.get(1)?.as_str().to_string())
}

/// Unescape Facebook's URL encoding (\/ and unicode escapes)
fn unescape_fb_url(url: &str) -> String {
    url.replace("\\/", "/")
        .replace("\\u0025", "%")
        .replace("\\u0026", "&")
        .replace("\\u003C", "<")
        .replace("\\u003E", ">")
        .replace("&amp;", "&")
}

/// Extract og:video meta tag from HTML
fn extract_og_video(html: &str) -> Option<Vec<MediaFormat>> {
    let document = scraper::Html::parse_document(html);
    let selector = scraper::Selector::parse(r#"meta[property="og:video"]"#).ok()?;

    let mut formats = Vec::new();
    for element in document.select(&selector) {
        if let Some(content) = element.value().attr("content") {
            if content.contains(".mp4") || content.contains("video") {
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

    // Also try og:video:url
    if formats.is_empty() {
        let selector2 = scraper::Selector::parse(r#"meta[property="og:video:url"]"#).ok()?;
        for element in document.select(&selector2) {
            if let Some(content) = element.value().attr("content") {
                formats.push(MediaFormat {
                    format_id: format!("og_video_url_{}", formats.len()),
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

    if formats.is_empty() { None } else { Some(formats) }
}
