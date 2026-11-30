pub mod youtube;
pub mod tiktok;
pub mod instagram;
pub mod facebook;
pub mod twitter;
pub mod pinterest;
pub mod reddit;
pub mod generic;

use crate::models::{MediaInfo, Platform, SnapSaveError, Result};
use reqwest::Client;

/// Trait that every platform extractor must implement
#[async_trait::async_trait]
pub trait Extractor: Send + Sync {
    /// Which platform this extractor handles
    fn platform(&self) -> Platform;

    /// Extract media info (title, thumbnail, download URLs) from a link
    async fn extract(&self, client: &Client, url: &str) -> Result<MediaInfo>;

    /// Whether this extractor can handle the given URL
    fn can_handle(&self, url: &str) -> bool;
}

/// Registry of all extractors
pub struct ExtractorRegistry {
    extractors: Vec<Box<dyn Extractor>>,
}

impl ExtractorRegistry {
    pub fn new() -> Self {
        Self {
            extractors: vec![
                Box::new(youtube::YouTubeExtractor::new()),
                Box::new(tiktok::TikTokExtractor::new()),
                Box::new(instagram::InstagramExtractor::new()),
                Box::new(facebook::FacebookExtractor::new()),
                Box::new(twitter::TwitterExtractor::new()),
                Box::new(pinterest::PinterestExtractor::new()),
                Box::new(reddit::RedditExtractor::new()),
                Box::new(generic::GenericExtractor::new()),
            ],
        }
    }

    /// Find the right extractor and extract media info
    pub async fn extract(&self, client: &Client, url: &str) -> Result<MediaInfo> {
        for extractor in &self.extractors {
            if extractor.can_handle(url) {
                return extractor.extract(client, url).await;
            }
        }
        Err(SnapSaveError::UnsupportedLink(url.to_string()))
    }
}

impl Default for ExtractorRegistry {
    fn default() -> Self {
        Self::new()
    }
}
