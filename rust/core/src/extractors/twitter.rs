use reqwest::Client;
use serde_json::Value;
use crate::models::*;
use super::Extractor;

pub struct TwitterExtractor;

impl TwitterExtractor {
    pub fn new() -> Self {
        Self
    }

    const UA: &'static str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";

    /// Extract the tweet ID from various URL formats
    /// e.g. https://twitter.com/user/status/1234567890
    ///      https://x.com/user/status/1234567890
    fn extract_tweet_id(url: &str) -> Option<String> {
        let re = regex::Regex::new(r"(?:twitter\.com|x\.com)/[^/]+/status/(\d+)").ok()?;
        re.captures(url).and_then(|c| c.get(1)).map(|m| m.as_str().to_string())
    }

    /// Generate a syndication API token from a tweet ID
    /// The token is a simple transformation of the tweet ID
    fn generate_token(tweet_id: &str) -> String {
        let _id: u64 = tweet_id.parse().unwrap_or(0);
        // The token algorithm used by the syndication API
        let token_parts: Vec<String> = tweet_id
            .chars()
            .enumerate()
            .map(|(i, c)| {
                let digit = c.to_digit(10).unwrap_or(0);
                let shifted = (digit + (i as u32 + 1)) % 10;
                shifted.to_string()
            })
            .collect();
        token_parts.join("")
    }

    /// Resolve t.co short URLs
    async fn resolve_url(&self, client: &Client, url: &str) -> Result<String> {
        if url.contains("t.co/") {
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

    /// Try the syndication/embed API for tweet data
    async fn try_syndication_api(&self, client: &Client, tweet_id: &str) -> Result<(MediaInfo, Vec<MediaFormat>)> {
        let token = Self::generate_token(tweet_id);
        let api_url = format!(
            "https://cdn.syndication.twimg.com/tweet-result?id={}&token={}",
            tweet_id, token
        );

        let resp = client
            .get(&api_url)
            .header("User-Agent", Self::UA)
            .header("Accept", "application/json")
            .header("Referer", "https://platform.twitter.com/")
            .header("Origin", "https://platform.twitter.com")
            .send()
            .await?
            .json::<Value>()
            .await
            .map_err(|e| SnapSaveError::ExtractionFailed(e.to_string()))?;

        let text = resp["text"].as_str().unwrap_or("Twitter Post").to_string();
        let author = resp["user"]["name"].as_str().map(|s| s.to_string());
        let screen_name = resp["user"]["screen_name"].as_str().unwrap_or("unknown");

        let title = if let Some(ref name) = author {
            format!("{} (@{}): {}", name, screen_name, truncate_str(&text, 80))
        } else {
            text.clone()
        };

        let mut formats = Vec::new();

        // Extract video variants from the syndication response
        if let Some(video) = resp.pointer("/mediaDetails/0/video_info/variants")
            .or_else(|| resp.pointer("/video/variants"))
        {
            if let Some(variants) = video.as_array() {
                for (i, variant) in variants.iter().enumerate() {
                    let content_type = variant["content_type"].as_str().unwrap_or("");
                    if let Some(url) = variant["url"].as_str() {
                        if content_type == "video/mp4" {
                            let bitrate = variant["bitrate"].as_u64().unwrap_or(0);
                            let quality = match bitrate {
                                0..=300_000 => "360p",
                                300_001..=800_000 => "480p",
                                800_001..=2_000_000 => "720p",
                                _ => "1080p",
                            };
                            formats.push(MediaFormat {
                                format_id: format!("video_{}", i),
                                url: url.to_string(),
                                quality: quality.to_string(),
                                media_type: MediaType::Video,
                                file_ext: "mp4".to_string(),
                                file_size: None,
                                width: None,
                                height: None,
                                bitrate: Some(bitrate as u32 / 1000),
                            });
                        } else if content_type == "application/x-mpegURL" {
                            formats.push(MediaFormat {
                                format_id: format!("hls_{}", i),
                                url: url.to_string(),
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
            }
        }

        // If no video, check for images (photos in tweets)
        if formats.is_empty() {
            if let Some(media_details) = resp["mediaDetails"].as_array() {
                for (i, media) in media_details.iter().enumerate() {
                    if let Some(url) = media["media_url_https"].as_str() {
                        // Get the original quality image
                        let orig_url = format!("{}?format=jpg&name=orig", url);
                        formats.push(MediaFormat {
                            format_id: format!("photo_{}", i),
                            url: orig_url,
                            quality: "original".to_string(),
                            media_type: MediaType::Photo,
                            file_ext: "jpg".to_string(),
                            file_size: None,
                            width: media["original_info"]["width"].as_u64().map(|v| v as u32),
                            height: media["original_info"]["height"].as_u64().map(|v| v as u32),
                            bitrate: None,
                        });
                    }
                }
            }
        }

        // Sort video formats by bitrate (highest first)
        formats.sort_by(|a, b| b.bitrate.unwrap_or(0).cmp(&a.bitrate.unwrap_or(0)));

        let thumbnail = resp.pointer("/mediaDetails/0/media_url_https")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        let info = MediaInfo {
            platform: Platform::Twitter,
            original_url: format!("https://twitter.com/i/status/{}", tweet_id),
            title,
            thumbnail,
            author,
            duration: None,
            formats: vec![], // Filled by caller
        };

        Ok((info, formats))
    }

    /// Fallback: scrape the page for video URLs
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

        // Look for video_url in the page JSON
        let video_re = regex::Regex::new(r#""video_url"\s*:\s*"([^"]+)""#).unwrap();
        for (i, caps) in video_re.captures_iter(&resp).enumerate() {
            if let Some(url_match) = caps.get(1) {
                let video_url = url_match.as_str()
                    .replace("\\/", "/")
                    .replace("\\u0026", "&");
                formats.push(MediaFormat {
                    format_id: format!("video_{}", i),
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

        // Look for variant stream URLs
        if formats.is_empty() {
            let stream_re = regex::Regex::new(r#"https?://video\.twimg\.com/[^"'\s]+"#).unwrap();
            for cap in stream_re.find_iter(&resp) {
                let video_url = cap.as_str()
                    .replace("\\/", "/")
                    .replace("\\u0026", "&");
                if video_url.ends_with(".mp4") || video_url.contains(".mp4?") {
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
        }

        // og:video fallback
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
        }

        Ok(formats)
    }
}

#[async_trait::async_trait]
impl Extractor for TwitterExtractor {
    fn platform(&self) -> Platform {
        Platform::Twitter
    }

    fn can_handle(&self, url: &str) -> bool {
        let lower = url.to_lowercase();
        lower.contains("twitter.com")
            || lower.contains("x.com")
            || lower.contains("t.co/")
    }

    async fn extract(&self, client: &Client, url: &str) -> Result<MediaInfo> {
        // 1. Resolve short URLs
        let resolved = self.resolve_url(client, url).await?;

        // 2. Extract tweet ID
        let tweet_id = Self::extract_tweet_id(&resolved);

        // 3. Try the syndication API first (most reliable)
        if let Some(ref id) = tweet_id {
            match self.try_syndication_api(client, id).await {
                Ok((mut info, formats)) => {
                    if !formats.is_empty() {
                        info.formats = formats;
                        return Ok(info);
                    }
                    // Got metadata but no formats; try page scraping
                    info.original_url = resolved.clone();
                    match self.scrape_page(client, &resolved).await {
                        Ok(scraped) if !scraped.is_empty() => {
                            info.formats = scraped;
                        }
                        _ => {
                            tracing::warn!("Twitter: syndication had no formats and page scraping also failed for tweet {id}");
                        }
                    }
                    return Ok(info);
                }
                Err(e) => {
                    tracing::warn!("Twitter syndication API failed for tweet {id}: {e}");
                }
            }
        }

        // 4. Fallback: scrape the page directly
        let mut info = MediaInfo {
            platform: Platform::Twitter,
            original_url: resolved.clone(),
            title: "Twitter Post".to_string(),
            thumbnail: None,
            author: None,
            duration: None,
            formats: vec![],
        };

        match self.scrape_page(client, &resolved).await {
            Ok(formats) => info.formats = formats,
            Err(e) => {
                tracing::warn!("Twitter page scraping failed: {e}. Formats will be empty; backend fallback needed.");
            }
        }

        Ok(info)
    }
}

/// Truncate a string to a maximum length, appending "..." if truncated
fn truncate_str(s: &str, max: usize) -> String {
    if s.len() <= max {
        s.to_string()
    } else {
        format!("{}...", &s[..max.min(s.len())])
    }
}
