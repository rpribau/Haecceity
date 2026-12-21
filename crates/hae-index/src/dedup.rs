//! Duplicate detection (§3.11): canonical URL keys and SimHash near-duplicates.

use url::Url;

/// The matching key of a URL: fragment dropped, `utm_*`/`fbclid`/`gclid` dropped, a trailing `index.html` dropped,
/// host lower-cased (the `url` crate already does) with a leading `www.` folded.
pub fn key(url: &Url) -> String {
    let host = url.host_str().unwrap_or("");
    let host = fold_host(host);
    let port = url.port().map(|p| format!(":{p}")).unwrap_or_default();
    let mut path = url.path().to_string();
    if path.ends_with("/index.html") {
        path.truncate(path.len() - "index.html".len());
    }
    let query: Vec<String> = url
        .query_pairs()
        .filter(|(k, _)| !(k.starts_with("utm_") || k == "fbclid" || k == "gclid"))
        .map(|(k, v)| {
            url::form_urlencoded::Serializer::new(String::new())
                .append_pair(&k, &v)
                .finish()
        })
        .collect();
    let query = if query.is_empty() {
        String::new()
    } else {
        format!("?{}", query.join("&"))
    };
    format!("{}://{host}{port}{path}{query}", url.scheme())
}

/// A host for matching and for the `host` field: lower case, `www.` folded.
pub fn fold_host(host: &str) -> String {
    let host = host.to_ascii_lowercase();
    host.strip_prefix("www.")
        .map(str::to_string)
        .unwrap_or(host)
}

/// SimHash distance ≤ 3 (§3.11).
pub fn near(a: u64, b: u64) -> bool {
    (a ^ b).count_ones() <= 3
}

/// The four 16-bit bands, tagged with their index. Two hashes within distance 3 share at least one band
/// (pigeonhole: 3 differing bits touch at most 3 of the 4 bands), so candidates are found by term lookup.
pub fn bands(h: u64) -> [u64; 4] {
    std::array::from_fn(|i| ((i as u64) << 16) | ((h >> (16 * i)) & 0xffff))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_fold_tracking_and_www() {
        let k = |s: &str| key(&Url::parse(s).unwrap());
        assert_eq!(
            k("https://WWW.Example.com/a/index.html?utm_source=x&b=1&fbclid=2#top"),
            "https://example.com/a/?b=1"
        );
        assert_eq!(
            k("https://example.com/a/"),
            k("https://www.example.com/a/index.html")
        );
        assert_ne!(k("http://example.com/"), k("https://example.com/"));
        assert_eq!(
            k("https://example.com:8443/x?gclid=1"),
            "https://example.com:8443/x"
        );
    }

    #[test]
    fn near_duplicates_share_a_band() {
        let a = 0x1234_5678_9abc_def0u64;
        for flips in [0b1u64, 1 << 17 | 1 << 40, 1 << 3 | 1 << 20 | 1 << 63] {
            let b = a ^ flips;
            assert!(near(a, b));
            assert!(bands(a).iter().any(|x| bands(b).contains(x)));
        }
        assert!(!near(a, a ^ 0b1111));
    }
}
