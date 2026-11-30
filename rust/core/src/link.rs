use url::Url;
use regex::Regex;
use crate::models::Platform;

/// True when `host` is exactly `domain` or a subdomain of it.
///
/// A plain `contains` check is wrong here: `box.com` and `linux.com` both contain
/// `x.com` and were being classified as Twitter/X.
fn host_is(host: &str, domain: &str) -> bool {
    host == domain || host.ends_with(&format!(".{domain}"))
}

/// Detect which platform a URL belongs to and clean it
pub fn detect_platform(input: &str) -> (Platform, String) {
    let cleaned = clean_url(input);

    let platform = match parse_host(&cleaned) {
        Some(host) => {
            let host = host.to_lowercase();
            if host_is(&host, "tiktok.com") || host_is(&host, "vm.tiktok.com") {
                Platform::TikTok
            } else if host_is(&host, "instagram.com") || host_is(&host, "instagr.am") {
                Platform::Instagram
            } else if host_is(&host, "facebook.com")
                || host_is(&host, "fb.watch")
                || host_is(&host, "fb.com")
            {
                Platform::Facebook
            } else if host_is(&host, "twitter.com")
                || host_is(&host, "x.com")
                || host_is(&host, "t.co")
            {
                Platform::Twitter
            } else if host_is(&host, "pinterest.com") || host_is(&host, "pin.it") {
                Platform::Pinterest
            } else if host_is(&host, "reddit.com")
                || host_is(&host, "redd.it")
                || host_is(&host, "v.redd.it")
            {
                Platform::Reddit
            } else if host_is(&host, "youtube.com") || host_is(&host, "youtu.be") {
                Platform::YouTube
            } else if host_is(&host, "snapchat.com") {
                Platform::Snapchat
            } else if host_is(&host, "likee.video") || host_is(&host, "likee.com") {
                Platform::Likee
            } else {
                Platform::Unknown
            }
        }
        None => Platform::Unknown,
    };

    (platform, cleaned)
}

/// Bare `youtube.com/watch?v=…` (no scheme) is what people actually paste.
fn looks_like_bare_domain(s: &str) -> bool {
    if s.chars().any(|c| c.is_whitespace()) {
        return false;
    }
    let host_part = s.split(['/', '?', '#']).next().unwrap_or("");
    if host_part.is_empty() || host_part.starts_with('.') {
        return false;
    }
    match host_part.rsplit_once('.') {
        Some((name, tld)) => {
            !name.is_empty()
                && tld.len() >= 2
                && tld.chars().all(|c| c.is_ascii_alphabetic())
        }
        None => false,
    }
}

/// Strip tracking parameters and normalize the URL
fn clean_url(input: &str) -> String {
    let trimmed = input.trim();

    // Accept scheme-less links and give them a scheme so the host parses.
    let candidate = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else if looks_like_bare_domain(trimmed) {
        format!("https://{trimmed}")
    } else {
        trimmed.to_string()
    };

    // Try to parse as URL
    if let Ok(mut url) = Url::parse(&candidate) {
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

    #[test]
    fn test_host_matching_is_not_substring() {
        // These used to match `x.com` as a substring and be labelled Twitter.
        for host in ["https://box.com/f/abc", "https://www.linux.com/x", "https://test.com/v/1"] {
            let (platform, _) = detect_platform(host);
            assert_eq!(platform, Platform::Unknown, "{host} should not be Twitter");
        }
        assert_eq!(detect_platform("https://x.com/user/status/1").0, Platform::Twitter);
        assert_eq!(detect_platform("https://mobile.twitter.com/a").0, Platform::Twitter);
        assert_eq!(detect_platform("https://t.co/abc").0, Platform::Twitter);
    }

    #[test]
    fn test_scheme_less_url_is_detected() {
        let (platform, cleaned) = detect_platform("youtube.com/watch?v=dQw4w9WgXcQ");
        assert_eq!(platform, Platform::YouTube);
        assert!(cleaned.starts_with("https://"));

        let (platform, _) = detect_platform("vm.tiktok.com/ZMabcdef/");
        assert_eq!(platform, Platform::TikTok);
    }
}
