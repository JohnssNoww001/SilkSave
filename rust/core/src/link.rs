use url::Url;
use regex::Regex;
use crate::models::Platform;

/// Detect which platform a URL belongs to and clean it
pub fn detect_platform(input: &str) -> (Platform, String) {
    let cleaned = clean_url(input);

    let platform = match parse_host(&cleaned) {
        Some(host) => {
            let host = host.to_lowercase();
            if host.contains("tiktok.com") || host.contains("vm.tiktok.com") {
                Platform::TikTok
            } else if host.contains("instagram.com") || host.contains("instagr.am") {
                Platform::Instagram
            } else if host.contains("facebook.com") || host.contains("fb.watch") || host.contains("fb.com") {
                Platform::Facebook
            } else if host.contains("twitter.com") || host.contains("x.com") || host.contains("t.co") {
                Platform::Twitter
            } else if host.contains("pinterest.com") || host.contains("pin.it") {
                Platform::Pinterest
            } else if host.contains("reddit.com") || host.contains("redd.it") || host.contains("v.redd.it") {
                Platform::Reddit
            } else if host.contains("youtube.com") || host.contains("youtu.be") {
                Platform::YouTube
            } else if host.contains("snapchat.com") {
                Platform::Snapchat
            } else if host.contains("likee.video") || host.contains("likee.com") {
                Platform::Likee
            } else {
                Platform::Unknown
            }
        }
        None => Platform::Unknown,
    };

    (platform, cleaned)
}

/// Strip tracking parameters and normalize the URL
fn clean_url(input: &str) -> String {
    let trimmed = input.trim();

    // Try to parse as URL
    if let Ok(mut url) = Url::parse(trimmed) {
        // Remove common tracking params
        let tracking_params = [
            "utm_source", "utm_medium", "utm_campaign", "utm_term", "utm_content",
            "igshid", "igsh", "fbclid", "ref", "ref_src", "ref_url",
            "si", "feature", "app", "sender_device", "sender_web_id",
        ];

        let pairs: Vec<(String, String)> = url.query_pairs()
            .filter(|(key, _)| !tracking_params.contains(&key.as_ref()))
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();

        if pairs.is_empty() {
            url.set_query(None);
        } else {
            url.query_pairs_mut().clear().extend_pairs(&pairs);
        }

        url.to_string()
    } else {
        trimmed.to_string()
    }
}

fn parse_host(url_str: &str) -> Option<String> {
    Url::parse(url_str).ok().and_then(|u| u.host_str().map(|s| s.to_string()))
}

/// Check if a string looks like a URL
pub fn is_url(input: &str) -> bool {
    let trimmed = input.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return Url::parse(trimmed).is_ok();
    }
    // Handle URLs without scheme
    let re = Regex::new(r"^[\w.-]+\.\w{2,}(/.*)?$").unwrap();
    re.is_match(trimmed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_detect_tiktok() {
        let (platform, _) = detect_platform("https://www.tiktok.com/@user/video/123?utm_source=copy");
        assert_eq!(platform, Platform::TikTok);
    }

    #[test]
    fn test_detect_instagram() {
        let (platform, _) = detect_platform("https://www.instagram.com/reel/ABC123/?igshid=xyz");
        assert_eq!(platform, Platform::Instagram);
    }

    #[test]
    fn test_detect_twitter() {
        let (platform, _) = detect_platform("https://x.com/user/status/123456");
        assert_eq!(platform, Platform::Twitter);
    }

    #[test]
    fn test_clean_tracking_params() {
        let (_, cleaned) = detect_platform("https://www.tiktok.com/@user/video/123?utm_source=copy&utm_medium=share");
        assert!(!cleaned.contains("utm_source"));
    }

    #[test]
    fn test_unknown_platform() {
        let (platform, _) = detect_platform("https://example.com/video");
        assert_eq!(platform, Platform::Unknown);
    }

    #[test]
    fn test_is_url() {
        assert!(is_url("https://tiktok.com/video/123"));
        assert!(is_url("http://instagram.com/reel/abc"));
        assert!(!is_url("not a url"));
    }
}
