//! Bytes → text (§3.6): BOM, then the `Content-Type` charset, then `<meta charset>` / `http-equiv` in the first
//! 1,024 bytes, then `chardetng`. Decoding never fails: invalid sequences become U+FFFD.

use encoding_rs::Encoding;

/// The label of `charset=` in a `Content-Type` value.
fn header_label(content_type: &str) -> Option<&str> {
    content_type.split(';').skip(1).find_map(|p| {
        let (k, v) = p.split_once('=')?;
        k.trim()
            .eq_ignore_ascii_case("charset")
            .then(|| v.trim().trim_matches(['"', '\'']))
    })
}

/// The charset an HTML `<meta>` declares in the first 1,024 bytes (a simplified prescan).
fn meta_label(bytes: &[u8]) -> Option<&'static Encoding> {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]).to_ascii_lowercase();
    let mut rest = head.as_str();
    while let Some(i) = rest.find("charset") {
        rest = &rest[i + 7..];
        let after = rest.trim_start();
        if let Some(v) = after.strip_prefix('=') {
            let v = v.trim_start().trim_start_matches(['"', '\'']);
            let end = v
                .find(|c: char| !(c.is_ascii_alphanumeric() || "-_:.".contains(c)))
                .unwrap_or(v.len());
            if let Some(e) = Encoding::for_label(&v.as_bytes()[..end]) {
                // a page cannot declare itself UTF-16 from inside its own bytes (HTML spec)
                return Some(
                    if e == encoding_rs::UTF_16LE || e == encoding_rs::UTF_16BE {
                        encoding_rs::UTF_8
                    } else {
                        e
                    },
                );
            }
        }
    }
    None
}

/// Decodes `bytes`; `html` enables the `<meta>` prescan. Returns the text and the encoding used.
pub fn decode(bytes: &[u8], content_type: &str, html: bool) -> (String, &'static Encoding) {
    let enc = Encoding::for_bom(bytes)
        .map(|(e, _)| e)
        .or_else(|| header_label(content_type).and_then(|l| Encoding::for_label(l.as_bytes())))
        .or_else(|| html.then(|| meta_label(bytes)).flatten())
        .unwrap_or_else(|| {
            let mut d = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
            d.feed(
                &bytes[..bytes.len().min(64 * 1024)],
                bytes.len() <= 64 * 1024,
            );
            d.guess(None, chardetng::Utf8Detection::Allow)
        });
    // `decode` sniffs a BOM again and strips it
    let (text, used, _) = enc.decode(bytes);
    (text.into_owned(), used)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_bom_header_meta_guess() {
        let sjis = encoding_rs::SHIFT_JIS
            .encode("日本語のテストです。日本語のテストです。")
            .0;
        assert_eq!(
            decode(&sjis, "text/html; charset=Shift_JIS", true).1,
            encoding_rs::SHIFT_JIS
        );
        let mut meta = b"<meta charset=\"shift_jis\">".to_vec();
        meta.extend_from_slice(&sjis);
        assert_eq!(decode(&meta, "text/html", true).1, encoding_rs::SHIFT_JIS);
        assert_eq!(
            decode(&sjis, "text/html", true).0,
            "日本語のテストです。日本語のテストです。"
        );
        let bom = [&b"\xEF\xBB\xBF"[..], b"caf\xC3\xA9"].concat();
        assert_eq!(
            decode(&bom, "text/html; charset=windows-1252", true).0,
            "café"
        );
        assert_eq!(
            decode(b"caf\xE9", "text/plain; charset=utf-8", false).0,
            "caf\u{fffd}"
        );
    }
}
