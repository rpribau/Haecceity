//! Path ↔ `file://` URI with percent-encoding (RFC 3986 unreserved characters and `/` kept).

use std::path::{Path, PathBuf};

/// `None` for a relative or non-UTF-8 path.
pub fn path_to_uri(path: &Path) -> Option<String> {
    if !path.is_absolute() {
        return None;
    }
    let mut uri = String::from("file://");
    for b in path.to_str()?.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
            uri.push(b as char);
        } else {
            uri.push_str(&format!("%{b:02X}"));
        }
    }
    Some(uri)
}

/// `None` unless `uri` is a `file://` URI with an absolute path and valid escapes.
pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    // `file://host/path`: only an empty host (or `localhost`) names this machine.
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    if !rest.starts_with('/') {
        return None;
    }
    let mut bytes = Vec::with_capacity(rest.len());
    let mut it = rest.bytes();
    while let Some(b) = it.next() {
        if b == b'%' {
            let hex = [it.next()?, it.next()?];
            bytes.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
        } else {
            bytes.push(b);
        }
    }
    String::from_utf8(bytes).ok().map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_with_spaces_and_non_ascii() {
        let path = Path::new("/tmp/my project/ñandú/src/lib (1).rs");
        let uri = path_to_uri(path).unwrap();
        assert_eq!(
            uri,
            "file:///tmp/my%20project/%C3%B1and%C3%BA/src/lib%20%281%29.rs"
        );
        assert_eq!(uri_to_path(&uri).unwrap(), path);
    }

    #[test]
    fn server_spellings_decode_to_the_same_path() {
        let want = Path::new("/a b/c:d.rs");
        assert_eq!(uri_to_path("file:///a%20b/c:d.rs").unwrap(), want);
        assert_eq!(uri_to_path("file:///a%20b/c%3ad.rs").unwrap(), want);
        assert_eq!(
            uri_to_path("file://localhost/a%20b/c%3Ad.rs").unwrap(),
            want
        );
    }

    #[test]
    fn invalid_inputs_are_none() {
        assert_eq!(path_to_uri(Path::new("src/lib.rs")), None);
        assert_eq!(uri_to_path("http:///a"), None);
        assert_eq!(uri_to_path("file://host/a"), None);
        assert_eq!(uri_to_path("file:///a%2"), None);
        assert_eq!(uri_to_path("file:///a%zz"), None);
        assert_eq!(uri_to_path("file:///a%FF"), None);
    }
}
