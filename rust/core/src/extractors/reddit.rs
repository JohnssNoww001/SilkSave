use reqwest::Client;
use serde_json::Value;
use crate::models::*;
use super::Extractor;

pub struct RedditExtractor;

impl RedditExtractor {
    pub fn new() -> Self {
        Self
    }

    const UA: &'static str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";

    /// Resolve redd.it / v.redd.it short URLs to canonical reddit URLs
    async fn resolve_url(&self, client: &Client, url: &str) -> Result<String> {
        if url.contains("redd.it") && !url.contains("reddit.com") {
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

    /// Convert a reddit post URL to its .json API endpoint
    fn to_json_url(url: &str) -> String {
        let mut clean = url.trim_end_matches('/').to_string();
        // Remove query params
        if let Some(idx) = clean.find('?') {
            clean.truncate(idx);
        }
        // Append .json
        format!("{}.json", clean)
    }

    /// Fetch the post data from Reddit's JSON API
    async fn fetch_post_data(&self, client: &Client, url: &str) -> Result<Value> {
        let json_url = Self::to_json_url(url);

        let resp = client
            .get(&json_url)
            .header("User-Agent", Self::UA)
            .header("Accept", "application/json")
            .send()
            .await?
            .json::<Value>()
            .await
            .map_err(|e| SnapSaveError::ExtractionFailed(e.to_string()))?;

        Ok(resp)
    }

    /// Extract formats from the Reddit JSON response
    fn extract_formats(data: &Value) -> (MediaInfo, Vec<MediaFormat>) {
        let mut formats = Vec::new();

        // Reddit JSON is an array: [listing, comments]
        let post = data.as_array()
            .and_then(|arr| arr.first())
            .and_then(|listing| listing.pointer("/data/children/0/data"));

        let post = match post {
            Some(p) => p,
            None => {
                return (MediaInfo {
                    platform: Platform::Reddit,
                    original_url: String::new(),
                    title: "Reddit Post".to_string(),
                    thumbnail: None,
                    author: None,
                    duration: None,
                    formats: vec![],
                }, vec![]);
            }
        };

        let title = post["title"].as_str().unwrap_or("Reddit Post").to_string();
        let author = post["author"].as_str().map(|s| format!("u/{}", s));
        let thumbnail = post["thumbnail"].as_str()
            .filter(|t| t.starts_with("http"))
            .map(|s| s.to_string());
        let original_url = post["url"].as_str().unwrap_or("").to_string();

        // Check for Reddit-hosted video (v.redd.it)
        if let Some(media) = post.get("media").and_then(|m| m.get("reddit_video")) {
            // The main video stream (no audio)
            if let Some(fallback) = media["fallback_url"].as_str() {
                let height = media["height"].as_u64().map(|v| v as u32);
                let width = media["width"].as_u64().map(|v| v as u32);
                formats.push(MediaFormat {
                    format_id: "video_hd".to_string(),
                    url: fallback.to_string(),
                    quality: format!("{}p", height.unwrap_or(720)),
                    media_type: MediaType::Video,
                    file_ext: "mp4".to_string(),
                    file_size: None,
                    width,
                    height,
                    bitrate: None,
                });

                // Reddit stores audio separately at the DASH audio URL
                // Replace DASH_<quality> with DASH_audio in the URL
                let audio_url = regex::Regex::new(r"DASH_\d+")
                    .ok()
                    .and_then(|re| {
                        Some(re.replace(fallback, "DASH_audio").to_string())
                    });

                if let Some(audio) = audio_url {
                    // Strip query params from audio URL
                    let audio_clean = if let Some(idx) = audio.find('?') {
                        audio[..idx].to_string()
                    } else {
                        audio
                    };
                    formats.push(MediaFormat {
                        format_id: "audio".to_string(),
                        url: audio_clean,
                        quality: "audio".to_string(),
                        media_type: MediaType::Audio,
                        file_ext: "mp4".to_string(),
                        file_size: None,
                        width: None,
                        height: None,
                        bitrate: Some(128),
                    });
                }

                // Also add lower quality DASH variants
                if let Some(h) = height {
                    let lower_qualities: Vec<u32> = vec![1080, 720, 480, 360, 240]
                        .into_iter()
                        .filter(|q| *q < h)
                        .collect();
                    for q in lower_qualities {
                        let lower_url = regex::Regex::new(r"DASH_\d+")
                            .ok()
                            .map(|re| re.replace(fallback, &format!("DASH_{}", q)).to_string());
                        if let Some(url) = lower_url {
                            formats.push(MediaFormat {
                                format_id: format!("video_{}p", q),
                                url,
                                quality: format!("{}p", q),
                                media_type: MediaType::Video,
                                file_ext: "mp4".to_string(),
                                file_size: None,
                                width: None,
                                height: Some(q),
                                bitrate: None,
                            });
                        }
                    }
                }

                // HLS stream if available
                if let Some(hls) = media["hls_url"].as_str() {
                    formats.push(MediaFormat {
                        format_id: "hls".to_string(),
                        url: hls.to_string(),
                        quality: "adaptive".to_string(),
                        media_type: MediaType::Video,
                        file_ext: "m3u8".to_string(),
                        file_size: None,
                        width: None,
                        height: None,
                        bitrate: None,
                    });
                }

                // DASH manifest if available
                if let Some(dash) = media["dash_url"].as_str() {
                    formats.push(MediaFormat {
                        format_id: "dash".to_string(),
                        url: dash.to_string(),
                        quality: "adaptive".to_string(),
                        media_type: MediaType::Video,
                        file_ext: "mpd".to_string(),
                        file_size: None,
                        width: None,
                        height: None,
                        bitrate: None,
                    });
                }
            }
        }

        // Check for crossposted video
        if formats.is_empty() {
            if let Some(crossposts) = post["crosspost_parent_list"].as_array() {
                if let Some(first) = crossposts.first() {
                    if let Some(media) = first.get("media").and_then(|m| m.get("reddit_video")) {
                        if let Some(fallback) = media["fallback_url"].as_str() {
                            formats.push(MediaFormat {
                                format_id: "crosspost_video".to_string(),
                                url: fallback.to_string(),
                                quality: format!("{}p", media["height"].as_u64().unwrap_or(720)),
                                media_type: MediaType::Video,
                                file_ext: "mp4".to_string(),
                                file_size: None,
                                width: media["width"].as_u64().map(|v| v as u32),
                                height: media["height"].as_u64().map(|v| v as u32),
                                bitrate: None,
                            });
                        }
                    }
                }
            }
        }

        // Check for image/gif posts (i.redd.it links)
        if formats.is_empty() {
            let url_str = post["url"].as_str().unwrap_or("");

            if url_str.contains("i.redd.it") || url_str.contains("i.imgur.com") {
                let ext = if url_str.ends_with(".gif") { "gif" }
                    else if url_str.ends_with(".png") { "png" }
                    else if url_str.ends_with(".gifv") { "mp4" }
                    else { "jpg" };

                let media_type = if ext == "gif" || ext == "mp4" {
                    // .gifv is actually an mp4 video
                    if ext == "mp4" { MediaType::Video } else { MediaType::Photo }
                } else {
                    MediaType::Photo
                };

                let actual_url = if url_str.ends_with(".gifv") {
                    url_str.replace(".gifv", ".mp4")
                } else {
                    url_str.to_string()
                };

                formats.push(MediaFormat {
                    format_id: "image_0".to_string(),
                    url: actual_url,
                    quality: "original".to_string(),
                    media_type,
                    file_ext: ext.to_string(),
                    file_size: None,
                    width: None,
                    height: None,
                    bitrate: None,
                });
            }

            // Check for gallery (multiple images)
            if let Some(gallery_data) = post.get("gallery_data").and_then(|g| g.get("items")).and_then(|i| i.as_array()) {
                if let Some(media_metadata) = post.get("media_metadata").and_then(|m| m.as_object()) {
                    for (i, item) in gallery_data.iter().enumerate() {
                        if let Some(media_id) = item["media_id"].as_str() {
                            if let Some(media) = media_metadata.get(media_id) {
                                // Get the source (original) image
                                if let Some(source) = media.pointer("/s/u").and_then(|u| u.as_str()) {
                                    let img_url = source.replace("&amp;", "&");
                                    formats.push(MediaFormat {
                                        format_id: format!("gallery_{}", i),
                                        url: img_url,
                                        quality: "original".to_string(),
                                        media_type: MediaType::Photo,
                                        file_ext: media["m"].as_str()
                                            .and_then(|m| m.split('/').last())
                                            .unwrap_or("jpg")
                                            .to_string(),
                                        file_size: None,
                                        width: media.pointer("/s/x").and_then(|v| v.as_u64()).map(|v| v as u32),
                                        height: media.pointer("/s/y").and_then(|v| v.as_u64()).map(|v| v as u32),
                                        bitrate: None,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }

        // Check for external video embeds (YouTube, etc.) — just get the embed URL
        if formats.is_empty() {
            if let Some(embed) = post.pointer("/media/oembed/url").and_then(|v| v.as_str()) {
                formats.push(MediaFormat {
                    format_id: "embed_0".to_string(),
                    url: embed.to_string(),
                    quality: "external".to_string(),
                    media_type: MediaType::Video,
                    file_ext: "mp4".to_string(),
                    file_size: None,
                    width: None,
                    height: None,
                    bitrate: None,
                });
            }
        }

        let info = MediaInfo {
            platform: Platform::Reddit,
            original_url: original_url,
            title,
            thumbnail,
            author,
            duration: None,
            formats: vec![],
        };

        (info, formats)
    }
}

#[async_trait::async_trait]
impl Extractor for RedditExtractor {
    fn platform(&self) -> Platform {
        Platform::Reddit
    }

    fn can_handle(&self, url: &str) -> bool {
        let lower = url.to_lowercase();
        lower.contains("reddit.com")
            || lower.contains("redd.it")
            || lower.contains("v.redd.it")
    }

    async fn extract(&self, client: &Client, url: &str) -> Result<MediaInfo> {
        // 1. Resolve short URLs
        let resolved = self.resolve_url(client, url).await?;

        // 2. Fetch the JSON data
        let data = self.fetch_post_data(client, &resolved).await?;

        // 3. Extract formats
        let (mut info, formats) = Self::extract_formats(&data);
        info.formats = formats;
        info.original_url = resolved;

        if info.formats.is_empty() {
            tracing::warn!("Reddit: no downloadable media found for {url}. The post may be a text post or use an unsupported embed.");
        }

        Ok(info)
    }
}
