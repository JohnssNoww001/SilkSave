use reqwest::Client;
use serde_json::Value;
use crate::models::*;
use super::Extractor;

pub struct InstagramExtractor;

impl InstagramExtractor {
    pub fn new() -> Self {
        Self
    }

    const UA: &'static str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";

    /// Try the oembed endpoint for basic metadata
    async fn try_oembed(&self, client: &Client, url: &str) -> Result<MediaInfo> {
        let oembed_url = format!(
            "https://api.instagram.com/oembed/?url={}",
            urlencoding::encode(url)
        );

        let resp = client
            .get(&oembed_url)
            .header("User-Agent", Self::UA)
            .send()
            .await?
            .json::<Value>()
            .await
            .map_err(|e| SnapSaveError::ExtractionFailed(e.to_string()))?;

        let title = resp["title"].as_str().unwrap_or("Instagram Post").to_string();
        let thumbnail = resp["thumbnail_url"].as_str().map(|s| s.to_string());
        let author = resp["author_name"].as_str().map(|s| s.to_string());

        Ok(MediaInfo {
            platform: Platform::Instagram,
            original_url: url.to_string(),
            title,
            thumbnail,
            author,
            duration: None,
            formats: vec![],
        })
    }

    /// Extract the shortcode from an Instagram URL
    fn extract_shortcode(url: &str) -> Option<String> {
        // Handles /p/CODE/, /reel/CODE/, /tv/CODE/, /reels/CODE/
        let re = regex::Regex::new(r"(?:instagram\.com|instagr\.am)/(?:p|reel|reels|tv)/([A-Za-z0-9_-]+)").ok()?;
        re.captures(url).and_then(|c| c.get(1)).map(|m| m.as_str().to_string())
    }

    /// Scrape the page looking for embedded JSON data
    async fn scrape_page(&self, client: &Client, url: &str) -> Result<Vec<MediaFormat>> {
        let resp = client
            .get(url)
            .header("User-Agent", Self::UA)
            .header("Accept", "text/html,application/xhtml+xml")
            .header("Accept-Language", "en-US,en;q=0.9")
            .header("Cookie", "ig_cb=1")
            .send()
            .await?
            .text()
            .await
            .map_err(|e| SnapSaveError::ExtractionFailed(e.to_string()))?;

        let mut formats = Vec::new();

        // Strategy 1: Look for window._sharedData JSON
        if let Some(data) = extract_shared_data(&resp) {
            if let Some(media_formats) = extract_formats_from_shared_data(&data) {
                formats.extend(media_formats);
            }
        }

        // Strategy 2: Look for window.__additionalDataLoaded JSON
        if formats.is_empty() {
            if let Some(data) = extract_additional_data(&resp) {
                if let Some(media_formats) = extract_formats_from_graphql(&data) {
                    formats.extend(media_formats);
                }
            }
        }

        // Strategy 3: Try the graphql query API for the shortcode
        if formats.is_empty() {
            if let Some(shortcode) = Self::extract_shortcode(url) {
                if let Ok(graphql_formats) = self.try_graphql_query(client, &shortcode).await {
                    formats.extend(graphql_formats);
                }
            }
        }

        // Strategy 4: Look for og:video meta tag
        if formats.is_empty() {
            if let Some(og_formats) = extract_og_video(&resp) {
                formats.extend(og_formats);
            }
        }

        // Strategy 5: Direct video URL regex fallback
        if formats.is_empty() {
            let video_re = regex::Regex::new(r#"https?://[^"'\s]*?(?:cdninstagram|fbcdn)[^"'\s]*?\.mp4[^"'\s]*"#).unwrap();
            for cap in video_re.find_iter(&resp) {
                let video_url = cap.as_str()
                    .replace("\\u0026", "&")
                    .replace("\\/", "/")
                    .replace("\\\\u0026", "&");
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
                "Could not find media URL in Instagram page. The content may be private or the page structure changed.".into()
            ));
        }

        Ok(formats)
    }

    /// Try fetching via Instagram's graphql shortcode endpoint
    async fn try_graphql_query(&self, client: &Client, shortcode: &str) -> Result<Vec<MediaFormat>> {
        let query_url = format!(
            "https://www.instagram.com/graphql/query/?query_hash=b3055c01b4b222b8a47dc12b090e4e64&variables={}",
            urlencoding::encode(&format!(r#"{{"shortcode":"{}","child_comment_count":0,"fetch_comment_count":0,"parent_comment_count":0,"has_threaded_comments":false}}"#, shortcode))
        );

        let resp = client
            .get(&query_url)
            .header("User-Agent", Self::UA)
            .header("X-Requested-With", "XMLHttpRequest")
            .send()
            .await?
            .json::<Value>()
            .await
            .map_err(|e| SnapSaveError::ExtractionFailed(e.to_string()))?;

        let media = resp.pointer("/data/shortcode_media")
            .ok_or_else(|| SnapSaveError::ExtractionFailed("No shortcode_media in graphql response".into()))?;

        extract_formats_from_media_node(media)
            .ok_or_else(|| SnapSaveError::ExtractionFailed("No formats found in graphql data".into()))
    }
}

#[async_trait::async_trait]
impl Extractor for InstagramExtractor {
    fn platform(&self) -> Platform {
        Platform::Instagram
    }

    fn can_handle(&self, url: &str) -> bool {
        let lower = url.to_lowercase();
        lower.contains("instagram.com") || lower.contains("instagr.am")
    }

    async fn extract(&self, client: &Client, url: &str) -> Result<MediaInfo> {
        // 1. Try oembed for basic metadata
        let mut info = self.try_oembed(client, url).await.unwrap_or(MediaInfo {
            platform: Platform::Instagram,
            original_url: url.to_string(),
            title: "Instagram Post".to_string(),
            thumbnail: None,
            author: None,
            duration: None,
            formats: vec![],
        });

        // 2. Scrape the page for download URLs
        match self.scrape_page(client, url).await {
            Ok(formats) => info.formats = formats,
            Err(e) => {
                tracing::warn!("Instagram page scraping failed: {e}. Formats will be empty; backend fallback needed.");
            }
        }

        Ok(info)
    }
}

/// Extract window._sharedData JSON from the HTML
fn extract_shared_data(html: &str) -> Option<Value> {
    let re = regex::Regex::new(r#"window\._sharedData\s*=\s*(\{.+?\});\s*</script>"#).ok()?;
    let caps = re.captures(html)?;
    serde_json::from_str(caps.get(1)?.as_str()).ok()
}

/// Extract window.__additionalDataLoaded JSON
fn extract_additional_data(html: &str) -> Option<Value> {
    let re = regex::Regex::new(r#"window\.__additionalDataLoaded\s*\(\s*['"][^'"]*['"]\s*,\s*(\{.+?\})\s*\)\s*;"#).ok()?;
    let caps = re.captures(html)?;
    serde_json::from_str(caps.get(1)?.as_str()).ok()
}

/// Extract formats from _sharedData structure
fn extract_formats_from_shared_data(data: &Value) -> Option<Vec<MediaFormat>> {
    let media = data.pointer("/entry_data/PostPage/0/graphql/shortcode_media")?;
    extract_formats_from_media_node(media)
}

/// Extract formats from additionalDataLoaded structure
fn extract_formats_from_graphql(data: &Value) -> Option<Vec<MediaFormat>> {
    let media = data.pointer("/graphql/shortcode_media")
        .or_else(|| data.pointer("/shortcode_media"))?;
    extract_formats_from_media_node(media)
}

/// Extract all formats from a shortcode_media node (handles carousels, videos, images)
fn extract_formats_from_media_node(media: &Value) -> Option<Vec<MediaFormat>> {
    let mut formats = Vec::new();
    let typename = media["__typename"].as_str().unwrap_or("");

    match typename {
        "GraphSidecar" => {
            // Carousel post — multiple items
            if let Some(edges) = media.pointer("/edge_sidecar_to_children/edges").and_then(|e| e.as_array()) {
                for (i, edge) in edges.iter().enumerate() {
                    let node = &edge["node"];
                    if node["is_video"].as_bool().unwrap_or(false) {
                        if let Some(url) = node["video_url"].as_str() {
                            formats.push(MediaFormat {
                                format_id: format!("video_{}", i),
                                url: url.to_string(),
                                quality: format!("{}p", node["dimensions"]["height"].as_u64().unwrap_or(720)),
                                media_type: MediaType::Video,
                                file_ext: "mp4".to_string(),
                                file_size: None,
                                width: node["dimensions"]["width"].as_u64().map(|v| v as u32),
                                height: node["dimensions"]["height"].as_u64().map(|v| v as u32),
                                bitrate: None,
                            });
                        }
                    } else {
                        if let Some(url) = node["display_url"].as_str() {
                            formats.push(MediaFormat {
                                format_id: format!("photo_{}", i),
                                url: url.to_string(),
                                quality: "original".to_string(),
                                media_type: MediaType::Photo,
                                file_ext: "jpg".to_string(),
                                file_size: None,
                                width: node["dimensions"]["width"].as_u64().map(|v| v as u32),
                                height: node["dimensions"]["height"].as_u64().map(|v| v as u32),
                                bitrate: None,
                            });
                        }
                    }
                }
            }
        }
        "GraphVideo" | _ if media["is_video"].as_bool().unwrap_or(false) => {
            // Video post (Reel, IGTV, regular video)
            if let Some(url) = media["video_url"].as_str() {
                formats.push(MediaFormat {
                    format_id: "video_0".to_string(),
                    url: url.to_string(),
                    quality: format!("{}p", media["dimensions"]["height"].as_u64().unwrap_or(720)),
                    media_type: MediaType::Video,
                    file_ext: "mp4".to_string(),
                    file_size: None,
                    width: media["dimensions"]["width"].as_u64().map(|v| v as u32),
                    height: media["dimensions"]["height"].as_u64().map(|v| v as u32),
                    bitrate: None,
                });
            }
        }
        _ => {
            // Image post
            if let Some(url) = media["display_url"].as_str() {
                formats.push(MediaFormat {
                    format_id: "photo_0".to_string(),
                    url: url.to_string(),
                    quality: "original".to_string(),
                    media_type: MediaType::Photo,
                    file_ext: "jpg".to_string(),
                    file_size: None,
                    width: media["dimensions"]["width"].as_u64().map(|v| v as u32),
                    height: media["dimensions"]["height"].as_u64().map(|v| v as u32),
                    bitrate: None,
                });
            }
        }
    }

    if formats.is_empty() { None } else { Some(formats) }
}

/// Extract og:video meta tag content
fn extract_og_video(html: &str) -> Option<Vec<MediaFormat>> {
    let document = scraper::Html::parse_document(html);
    let selector = scraper::Selector::parse(r#"meta[property="og:video"]"#).ok()?;

    let mut formats = Vec::new();
    for element in document.select(&selector) {
        if let Some(content) = element.value().attr("content") {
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

    // Also grab og:image as a photo fallback
    if formats.is_empty() {
        let img_selector = scraper::Selector::parse(r#"meta[property="og:image"]"#).ok()?;
        for element in document.select(&img_selector) {
            if let Some(content) = element.value().attr("content") {
                formats.push(MediaFormat {
                    format_id: format!("og_image_{}", formats.len()),
                    url: content.to_string(),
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

    if formats.is_empty() { None } else { Some(formats) }
}
