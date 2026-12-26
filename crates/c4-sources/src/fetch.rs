//! Fetching a picture a driver names by address: http or https only, read no further than a
//! size limit, and kept only when the bytes are a picture. Run from the computer openComposer is
//! on (a Roku's app icons are on the Roku, on the LAN), never by a UI's web view.

use url::Url;

use crate::ArtError;

/// An address a picture may be fetched from: http(s), with a host, of a sane length.
pub fn check_url(s: &str) -> Result<Url, ArtError> {
    let s = s.trim();
    let bad = || ArtError::BadUrl(s.chars().take(200).collect());
    if s.len() > 2048 {
        return Err(bad());
    }
    let u = Url::parse(s).map_err(|_| bad())?;
    if !matches!(u.scheme(), "http" | "https") || u.host_str().is_none_or(str::is_empty) {
        return Err(bad());
    }
    Ok(u)
}

/// GET `url` with `client` and return the picture, refusing anything over `max` bytes (by its
/// declared length first, then as it arrives) or that isn't a picture.
pub async fn fetch_image(
    client: &reqwest::Client,
    url: &Url,
    max: u64,
) -> Result<Vec<u8>, ArtError> {
    let mut r = client
        .get(url.clone())
        .send()
        .await
        .map_err(|e| ArtError::Http(e.to_string()))?;
    if !r.status().is_success() {
        return Err(ArtError::Http(format!("HTTP {}", r.status().as_u16())));
    }
    if r.content_length().is_some_and(|n| n > max) {
        return Err(ArtError::TooBig { limit: max });
    }
    let mut out = Vec::new();
    while let Some(chunk) = r.chunk().await.map_err(|e| ArtError::Http(e.to_string()))? {
        if (out.len() + chunk.len()) as u64 > max {
            return Err(ArtError::TooBig { limit: max });
        }
        out.extend_from_slice(&chunk);
    }
    crate::cache::sniff(&out).ok_or(ArtError::NotAnImage)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_http_addresses_with_a_host() {
        assert!(check_url("http://192.168.1.20:8060/query/icon/12").is_ok());
        assert!(check_url("https://example.com/a.png").is_ok());
        for bad in [
            "file:///etc/passwd",
            "ftp://x/y.png",
            "javascript:alert(1)",
            "data:image/png;base64,AAAA",
            "http://",
            "not a url",
            "",
        ] {
            assert!(check_url(bad).is_err(), "{bad}");
        }
        assert!(check_url(&format!("http://x/{}", "a".repeat(3000))).is_err());
    }
}
