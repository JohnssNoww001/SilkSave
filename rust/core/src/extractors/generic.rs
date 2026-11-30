use reqwest::Client;
use crate::models::*;
use super::Extractor;

pub struct GenericExtractor;

impl GenericExtractor {
    pub fn new() -> Self {
        Self
    }

    const UA: &'static str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";

    /// Scrape the page for any downloadable media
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

        let document = scraper::Html::parse_document(&resp);
        let mut formats = Vec::new();
        let mut title = "Media".to_string();
        let mut thumbnail = None;

        // Extract title from og:title or <title>
        if let Ok(sel) = scraper::Selector::parse(r#"meta[property="og:title"]"#) {
            if let Some(el) = document.select(&sel).next() {
                if let Some(content) = el.value().attr("content") {
                    title = content.to_string();
                }
            }
        }
        if title == "Media" {
            if let Ok(sel) = scraper::Selector::parse("title") {
                if let Some(el) = document.select(&sel).next() {
                    let text = el.text().collect::<String>();
                    if !text.is_empty() {
                        title = text;
                    }
                }
            }
        }

        // Strategy 1: og:video meta tag
        if let Ok(sel) = scraper::Selector::parse(r#"meta[property="og:video"], meta[property="og:video:url"], meta[property="og:video:secure_url"]"#) {
            for el in document.select(&sel) {
                if let Some(content) = el.value().attr("content") {
                    if !content.is_empty() && !is_duplicate_url(&formats, content) {
                        let ext = infer_video_ext(content);
                        formats.push(MediaFormat {
                            format_id: format!("og_video_{}", formats.len()),
                            url: content.to_string(),
                            quality: "unknown".to_string(),
                            media_type: MediaType::Video,
                            file_ext: ext,
                            file_size: None,
                            width: None,
                            height: None,
                            bitrate: None,
                        });
                    }
                }
            }
        }

        // Strategy 2: <video> and <source> elements
        if let Ok(sel) = scraper::Selector::parse("video source[src], video[src]") {
            for el in document.select(&sel) {
                if let Some(src) = el.value().attr("src") {
                    if !src.is_empty() && !is_duplicate_url(&formats, src) {
                        let ext = infer_video_ext(src);
                        formats.push(MediaFormat {
                            format_id: format!("source_{}", formats.len()),
                            url: resolve_relative_url(url, src),
                            quality: "unknown".to_string(),
                            media_type: MediaType::Video,
                            file_ext: ext,
                            file_size: None,
                            width: None,
                            height: None,
                            bitrate: None,
                        });
                    }
                }
            }
        }

        // Strategy 3: Direct .mp4 / .m3u8 URLs in page source
        let mp4_re = regex::Regex::new(r#"(https?://[^\s"'<>]+\.mp4(?:\?[^\s"'<>]*)?)"#).unwrap();
        for cap in mp4_re.captures_iter(&resp) {
            if let Some(m) = cap.get(1) {
                let video_url = m.as_str().replace("\\/", "/").replace("\\u0026", "&");
                if !is_duplicate_url(&formats, &video_url) {
                    formats.push(MediaFormat {
                        format_id: format!("direct_mp4_{}", formats.len()),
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
        }

        let m3u8_re = regex::Regex::new(r#"(https?://[^\s"'<>]+\.m3u8(?:\?[^\s"'<>]*)?)"#).unwrap();
        for cap in m3u8_re.captures_iter(&resp) {
            if let Some(m) = cap.get(1) {
                let hls_url = m.as_str().replace("\\/", "/").replace("\\u0026", "&");
                if !is_duplicate_url(&formats, &hls_url) {
                    formats.push(MediaFormat {
                        format_id: format!("hls_{}", formats.len()),
                        url: hls_url,
                        quality: "adaptive".to_string(),
                        media_type: MediaType::Video,
                        file_ext: "m3u8".to_string(),
                        file_size: None,
                        width: None,
                        height: None,
                        bitrate: None,
                    });
                }
            }
        }

        // Strategy 4: og:image (if no video found, provide image as fallback)
        if let Ok(sel) = scraper::Selector::parse(r#"meta[property="og:image"]"#) {
            if let Some(el) = document.select(&sel).next() {
                if let Some(content) = el.value().attr("content") {
                    thumbnail = Some(content.to_string());
                    if formats.is_empty() {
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

        let info = MediaInfo {
            platform: Platform::Unknown,
            original_url: url.to_string(),
            title,
            thumbnail,
            author: None,
            duration: None,
            formats: vec![],
        };

        Ok((info, formats))
    }
}

#[async_trait::async_trait]
impl Extractor for GenericExtractor {
    fn platform(&self) -> Platform {
        Platform::Unknown
    }

    fn can_handle(&self, _url: &str) -> bool {
        // Generic extractor handles everything as a fallback
        true
    }

    async fn extract(&self, client: &Client, url: &str) -> Result<MediaInfo> {
        let (mut info, formats) = self.scrape_page(client, url).await?;
        info.formats = formats;

        if info.formats.is_empty() {
            return Err(SnapSaveError::ExtractionFailed(
                format!("No downloadable media found on {}", url)
            ));
        }

        Ok(info)
    }
}

/// Check if a URL is already in the formats list (dedup)
fn is_duplicate_url(formats: &[MediaFormat], url: &str) -> bool {
    formats.iter().any(|f| f.url == url)
}

/// Infer video file extension from URL
fn infer_video_ext(url: &str) -> String {
    if url.contains(".m3u8") { "m3u8".to_string() }
    else if url.contains(".webm") { "webm".to_string() }
    else if url.contains(".mkv") { "mkv".to_string() }
    else if url.contains(".flv") { "flv".to_string() }
    else { "mp4".to_string() }
}

/// Infer image file extension from URL
fn infer_image_ext(url: &str) -> String {
    if url.contains(".png") { "png".to_string() }
    else if url.contains(".gif") { "gif".to_string() }
    else if url.contains(".webp") { "webp".to_string() }
    else if url.contains(".svg") { "svg".to_string() }
    else { "jpg".to_string() }
}

/// Resolve a relative URL against a base URL
fn resolve_relative_url(base: &str, relative: &str) -> String {
    if relative.starts_with("http://") || relative.starts_with("https://") {
        return relative.to_string();
    }

    if relative.starts_with("//") {
        return format!("https:{}", relative);
    }

    // Extract scheme + host from base
    if let Some(idx) = base.find("://") {
        let after_scheme = &base[idx + 3..];
        let host_end = after_scheme.find('/').unwrap_or(after_scheme.len());
        let base_origin = &base[..idx + 3 + host_end];

        if relative.starts_with('/') {
            format!("{}{}", base_origin, relative)
        } else {
            // Find last slash in the base path
            let path_end = base.rfind('/').unwrap_or(base.len());
            format!("{}/{}", &base[..path_end], relative)
        }
    } else {
        relative.to_string()
    }
}
