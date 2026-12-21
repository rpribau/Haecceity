//! Content types, size caps and decompression (§3.1 "Content types", "Sizes", "Decompression" \[A14\], S4, S22).
//!
//! `reqwest`'s automatic decoders are off; the body arrives as sent, its compressed size is counted, and one
//! `Content-Encoding` layer is decoded here with a cap on the decoded size and a 100:1 ratio limit.

use std::io::Read;

use crate::{Accept, NetError, Refusal};

pub(crate) const MIB: u64 = 1 << 20;
/// HTML, text, JSON.
pub(crate) const CAP_PAGE: u64 = 5 * MIB;
/// Feeds, sitemaps, XML.
pub(crate) const CAP_XML: u64 = 10 * MIB;
pub(crate) const CAP_PDF: u64 = 20 * MIB;
/// RFC 9309: parse at least 500 KiB; the rest is cut, not an error.
pub(crate) const CAP_ROBOTS: u64 = 500 * 1024;
pub(crate) const MAX_RATIO: u64 = 100;

/// The `Accept` header for each kind.
pub(crate) fn accept_header(accept: Accept) -> &'static str {
    match accept {
        Accept::Page => {
            "text/html,application/xhtml+xml,text/plain;q=0.9,text/markdown;q=0.9,application/pdf;q=0.8"
        }
        Accept::Json => "application/json",
        Accept::Xml => "application/xml,text/xml;q=0.9",
        Accept::Feed => {
            "application/rss+xml,application/atom+xml,application/feed+json,application/xml;q=0.9,text/xml;q=0.8"
        }
        Accept::Robots => "text/plain",
    }
}

/// The cap for this response, or a refusal when the type is not one we read. `robots.txt` takes any type.
pub(crate) fn cap_for(accept: Accept, content_type: &str) -> Result<u64, Refusal> {
    if accept == Accept::Robots {
        return Ok(CAP_ROBOTS);
    }
    let mime = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match mime.as_str() {
        "text/html"
        | "application/xhtml+xml"
        | "text/plain"
        | "text/markdown"
        | "application/json"
        | "application/feed+json" => Ok(CAP_PAGE),
        "application/xml" | "text/xml" | "application/rss+xml" | "application/atom+xml" => {
            Ok(CAP_XML)
        }
        "application/pdf" => Ok(CAP_PDF),
        // WE6 discovery: an OpenSearch description, and a Sphinx `searchindex.js` (JSON inside
        // `Search.setIndex(...)`, parsed as data only); a script is never a page.
        "application/opensearchdescription+xml" => Ok(CAP_XML),
        "application/javascript" | "text/javascript" if accept == Accept::Json => Ok(CAP_PAGE),
        _ => Err(Refusal::ContentType(if mime.is_empty() {
            "no content type".into()
        } else {
            mime
        })),
    }
}

/// The one encoding layer to undo. Two or more layers, or an unknown token, refuse the body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Encoding {
    Identity,
    Gzip,
    Deflate,
    Brotli,
    Zstd,
}

pub(crate) fn encoding(header: Option<&str>) -> Result<Encoding, NetError> {
    let mut found = Encoding::Identity;
    for token in header
        .unwrap_or("")
        .split(',')
        .map(|t| t.trim().to_ascii_lowercase())
    {
        let e = match token.as_str() {
            "" | "identity" => continue,
            "gzip" | "x-gzip" => Encoding::Gzip,
            "deflate" => Encoding::Deflate,
            "br" => Encoding::Brotli,
            "zstd" => Encoding::Zstd,
            other => {
                return Err(NetError::Io(format!(
                    "unknown content encoding {other:?}; body refused"
                )));
            }
        };
        if found != Encoding::Identity {
            return Err(NetError::Io(
                "more than one content encoding; body refused".into(),
            ));
        }
        found = e;
    }
    Ok(found)
}

/// Decode `raw` (already capped at `cap` compressed bytes) into at most `cap` bytes and at most
/// `MAX_RATIO` × `raw.len()`. `truncate` cuts at the cap instead of failing (`robots.txt`).
pub(crate) fn decode(
    raw: &[u8],
    enc: Encoding,
    cap: u64,
    truncate: bool,
) -> Result<Vec<u8>, NetError> {
    let limit = match enc {
        Encoding::Identity => cap,
        _ => cap.min((raw.len() as u64).saturating_mul(MAX_RATIO).max(1)),
    };
    let reader: Box<dyn Read + '_> = match enc {
        Encoding::Identity => Box::new(raw),
        Encoding::Gzip => Box::new(flate2::read::MultiGzDecoder::new(raw)),
        // HTTP `deflate` is zlib-wrapped (RFC 9110); many servers send raw deflate, so look at the header byte.
        Encoding::Deflate if raw.first().is_some_and(|b| b & 0x0f == 8) => {
            Box::new(flate2::read::ZlibDecoder::new(raw))
        }
        Encoding::Deflate => Box::new(flate2::read::DeflateDecoder::new(raw)),
        Encoding::Brotli => Box::new(brotli::Decompressor::new(raw, 8192)),
        Encoding::Zstd => Box::new(
            zstd::stream::read::Decoder::new(raw)
                .map_err(|e| NetError::Io(format!("zstd: {e}")))?,
        ),
    };
    let mut out = Vec::new();
    reader
        .take(limit + 1)
        .read_to_end(&mut out)
        .map_err(|e| NetError::Io(format!("cannot decode the body: {e}")))?;
    if out.len() as u64 > limit {
        if truncate && limit == cap {
            out.truncate(cap as usize);
        } else {
            return Err(NetError::TooLarge);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn gz(data: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }

    #[test]
    fn encodings_and_layers() {
        assert_eq!(encoding(None).unwrap(), Encoding::Identity);
        assert_eq!(encoding(Some("GZIP")).unwrap(), Encoding::Gzip);
        assert_eq!(encoding(Some("identity, br")).unwrap(), Encoding::Brotli);
        assert!(encoding(Some("gzip, gzip")).is_err());
        assert!(encoding(Some("compress")).is_err());
    }

    #[test]
    fn ratio_is_enforced_on_real_byte_counts() {
        let text = "a".repeat(1_000_000);
        let packed = gz(text.as_bytes());
        assert!(packed.len() * 100 < text.len());
        assert!(matches!(
            decode(&packed, Encoding::Gzip, CAP_PAGE, false),
            Err(NetError::TooLarge)
        ));
        let normal = "The quick brown fox jumps over the lazy dog. ".repeat(10);
        assert_eq!(
            decode(&gz(normal.as_bytes()), Encoding::Gzip, CAP_PAGE, false).unwrap(),
            normal.as_bytes()
        );
    }

    #[test]
    fn types() {
        assert_eq!(
            cap_for(Accept::Page, "text/html; charset=utf-8").unwrap(),
            CAP_PAGE
        );
        assert_eq!(
            cap_for(Accept::Feed, "application/atom+xml").unwrap(),
            CAP_XML
        );
        assert_eq!(cap_for(Accept::Page, "application/pdf").unwrap(), CAP_PDF);
        assert!(cap_for(Accept::Page, "image/png").is_err());
        assert!(cap_for(Accept::Page, "").is_err());
        assert_eq!(cap_for(Accept::Robots, "").unwrap(), CAP_ROBOTS);
    }

    #[test]
    fn discovery_types_we6() {
        assert_eq!(
            cap_for(Accept::Xml, "application/opensearchdescription+xml").unwrap(),
            CAP_XML
        );
        for js in ["application/javascript", "text/javascript; charset=utf-8"] {
            assert_eq!(cap_for(Accept::Json, js).unwrap(), CAP_PAGE);
            for other in [Accept::Page, Accept::Xml, Accept::Feed] {
                assert!(cap_for(other, js).is_err(), "{other:?} {js}");
            }
        }
    }
}
