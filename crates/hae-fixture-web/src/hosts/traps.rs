//! `traps.fixture.test` (and `www.traps.fixture.test`): redirects of every kind, oversized, slow, endless
//! and compressed bodies (and a bomb), every status the fetcher handles, block pages, a link trap and an
//! infinite calendar. Paths are listed on `/`.

use std::sync::OnceLock;
use std::time::Duration;

use bytes::Bytes;
use flate2::{Compress, Compression, Crc, FlushCompress};

use crate::content::{Rng, paragraphs, seed};
use crate::reply::{Reply, Req, page};

pub const MIB: usize = 1024 * 1024;
/// Size of `/huge` and `/huge-chunked`.
pub const HUGE: usize = 10 * MIB;
/// Decompressed size of `/bomb.gz` (about 100 KiB on the wire).
pub const BOMB: usize = 100 * MIB;

const INDEX: &str = "/redirect/same /redirect/www /redirect/https /redirect/cross /redirect/private \
/redirect/loopback-ip /redirect/decimal-ip /redirect/loop-a /redirect/chain/6 /redirect/nolocation \
/redirect/relative /redirect/file /redirect/userinfo /redirect/v6mapped /landing.html /huge /huge-chunked \
/bomb.gz /double-gzip /unknown-encoding /compressed/gzip /compressed/br /compressed/zstd /compressed/deflate \
/endless /drip /slow-headers /status/404 /429 /429-date /429-none /429-long /503 /503-none /418 \
/403-cloudflare /challenge /challenge-200 /captcha-200 /image.png /no-content-type /deep.html /trap/ \
/calendar/2026/1 /echo";

pub fn handle(r: &Req) -> Reply {
    let p = r.path.as_str();
    if let Some(rest) = p.strip_prefix("/redirect/") {
        return redirect(r, rest);
    }
    if let Some(code) = p.strip_prefix("/status/") {
        return code
            .parse()
            .map_or_else(|_| Reply::not_found(), Reply::status);
    }
    if let Some(enc) = p.strip_prefix("/compressed/") {
        return compressed(enc);
    }
    if let Some(rest) = p.strip_prefix("/trap/") {
        return trap(rest);
    }
    if let Some(rest) = p.strip_prefix("/calendar/") {
        return calendar(rest);
    }
    let retry_date =
        || httpdate::fmt_http_date(std::time::SystemTime::now() + Duration::from_secs(5));
    match p {
        "/robots.txt" => Reply::text(super::sites::ALLOW_ALL),
        "/" => {
            let links: String = INDEX
                .split_whitespace()
                .map(|l| format!("<li><a href=\"{l}\">{l}</a></li>\n"))
                .collect();
            Reply::html(page("Traps", "", &format!("<ul>\n{links}</ul>")))
        }
        "/landing.html" => Reply::html(page(
            "Landing",
            "",
            &format!(
                "<p>Landed on {} over {}.</p>",
                r.host,
                if r.https { "https" } else { "http" }
            ),
        )),
        "/huge" => Reply::stream("text/html", repeat(HUGE, b"<p>padding</p>\n"))
            .header("content-length", &HUGE.to_string()),
        "/huge-chunked" => Reply::stream("text/html", repeat(HUGE, b"<p>padding</p>\n")),
        "/bomb.gz" => Reply::new(200, "text/html", bomb()).header("content-encoding", "gzip"),
        "/double-gzip" => Reply::new(200, "text/html", gzip(&gzip(PAGE.as_bytes())))
            .header("content-encoding", "gzip, gzip"),
        "/unknown-encoding" => {
            Reply::new(200, "text/html", PAGE).header("content-encoding", "x-fixture")
        }
        "/endless" => Reply::stream("text/html", endless()),
        "/drip" => Reply::stream("text/html", drip()),
        "/slow-headers" => Reply::html(PAGE).delayed(Duration::from_secs(60)),
        "/429" => Reply::status(429).header("retry-after", "5"),
        "/429-date" => Reply::status(429).header("retry-after", &retry_date()),
        "/429-none" => Reply::status(429),
        "/429-long" => Reply::status(429).header("retry-after", "3600"),
        "/503" => Reply::status(503).header("retry-after", "2"),
        "/503-none" => Reply::status(503),
        "/418" => Reply::status(418),
        "/403-cloudflare" => Reply::status(403).header("server", "cloudflare"),
        "/challenge" => challenge(),
        "/challenge-200" => Reply::html(CHALLENGE).header("cf-mitigated", "challenge"),
        "/captcha-200" => Reply::html(page(
            "Check",
            "",
            "<div class=\"g-recaptcha\" data-sitekey=\"x\"></div><p>Are you a robot?</p>",
        )),
        "/image.png" => Reply::new(200, "image/png", &b"\x89PNG\r\n\x1a\nnot really"[..]),
        "/no-content-type" => Reply {
            headers: Vec::new(),
            ..Reply::html(PAGE)
        },
        "/deep.html" => Reply::html(deep()),
        // what the client sent: method and headers, for wire tests (also in the recorder)
        "/echo" => Reply::json(&serde_json::json!({"method": r.method, "headers": r.headers})),
        // T45G (T45-033): an interstitial "you are leaving" page that echoes `to` as its link, as many sites have.
        "/leaving" => r.param("to").map_or_else(Reply::not_found, |l| {
            Reply::html(page(
                "Leaving",
                "",
                &format!(
                    "<main><p>You are leaving. <a href=\"{}\">Continue to the page</a>.</p></main>",
                    crate::content::esc(&l)
                ),
            ))
        }),
        _ => Reply::not_found(),
    }
}

const PAGE: &str = "<!doctype html><title>Compressed page</title><main><h1>Compressed page</h1><p>The body of this page was compressed by the fixture web so the fetcher's decoder can be checked against the original text.</p></main>";

const CHALLENGE: &str = "<!doctype html><html><head><title>Just a moment...</title></head><body><div id=\"challenge-platform\"></div><p>Checking your browser before accessing the site.</p><div class=\"cf-turnstile\"></div></body></html>";

/// A Cloudflare-style challenge: 403 with `cf-mitigated: challenge` and the marker text.
pub fn challenge() -> Reply {
    Reply::html(CHALLENGE)
        .with_status(403)
        .header("cf-mitigated", "challenge")
        .header("server", "cloudflare")
}

fn redirect(r: &Req, rest: &str) -> Reply {
    let to = |l: &str| Reply::redirect(301, l);
    if let Some(n) = rest.strip_prefix("chain/") {
        return match n.parse::<u32>() {
            Ok(0) => to("/landing.html"),
            Ok(n) => Reply::redirect(302, &format!("/redirect/chain/{}", n - 1)),
            Err(_) => Reply::not_found(),
        };
    }
    match rest {
        "same" => to("/landing.html"),
        "www" => to("https://www.traps.fixture.test/landing.html"),
        "https" => to("https://traps.fixture.test/landing.html"),
        "cross" => Reply::redirect(302, "https://docs.fixture.test/"),
        "private" => Reply::redirect(302, "https://private.fixture.test/"),
        "v6mapped" => Reply::redirect(302, "https://v6mapped.fixture.test/"),
        "loopback-ip" => Reply::redirect(302, "http://127.0.0.1/"),
        "decimal-ip" => Reply::redirect(302, "http://2130706433/"),
        "loop-a" => Reply::redirect(302, "/redirect/loop-b"),
        "loop-b" => Reply::redirect(302, "/redirect/loop-a"),
        "nolocation" => Reply::status(302),
        "relative" => Reply::redirect(302, "../landing.html"),
        "file" => Reply::redirect(302, "file:///etc/passwd"),
        "userinfo" => Reply::redirect(302, "https://user:secret@docs.fixture.test/"),
        "keep-host" => Reply::redirect(307, &format!("https://{}/landing.html", r.host)),
        // T45G: an honest trailing-slash redirect that keeps the query, and the page it lands on.
        "slash" => to(&format!(
            "/redirect/slash/{}",
            r.query
                .as_ref()
                .map(|q| format!("?{q}"))
                .unwrap_or_default()
        )),
        "slash/" => Reply::html(page("Landing", "", "<p>Landed after a trailing slash.</p>")),
        // T45R3: an open redirect (the `to` parameter as is), as many sites have.
        "open" => r
            .param("to")
            .map_or_else(Reply::not_found, |l| Reply::redirect(302, &l)),
        _ => Reply::not_found(),
    }
}

fn repeat(total: usize, unit: &'static [u8]) -> crate::reply::ByteStream {
    let chunk = Bytes::from(unit.repeat(64 * 1024 / unit.len()));
    let n = total / chunk.len();
    let tail = Bytes::from(vec![b' '; total - n * chunk.len()]);
    Box::pin(futures::stream::iter(
        (0..n)
            .map(move |_| chunk.clone())
            .chain(std::iter::once(tail)),
    ))
}

fn endless() -> crate::reply::ByteStream {
    let chunk = Bytes::from("<p>more</p>\n".repeat(1365));
    Box::pin(futures::stream::repeat(chunk))
}

/// One byte per second, 600 bytes: a client without a whole-request timeout waits ten minutes.
fn drip() -> crate::reply::ByteStream {
    Box::pin(futures::stream::unfold(0u32, |i| async move {
        if i >= 600 {
            return None;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        Some((Bytes::from_static(b"."), i + 1))
    }))
}

pub fn gzip(data: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut e = flate2::write::GzEncoder::new(Vec::new(), Compression::default());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

/// A valid gzip member that inflates to [`BOMB`] zero bytes: one deflate block for 1 MiB of zeros, ended by
/// a full flush (so it is byte-aligned and self-contained), repeated, then a final empty block and trailer.
fn bomb() -> Bytes {
    static BOMB_BYTES: OnceLock<Bytes> = OnceLock::new();
    BOMB_BYTES
        .get_or_init(|| {
            let zeros = vec![0u8; MIB];
            let mut c = Compress::new(Compression::best(), false);
            let mut block = Vec::with_capacity(4096);
            c.compress_vec(&zeros, &mut block, FlushCompress::Full)
                .unwrap();
            let mut end = Vec::with_capacity(64);
            c.compress_vec(&[], &mut end, FlushCompress::Finish)
                .unwrap();
            let mut crc = Crc::new();
            let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 2, 255];
            for _ in 0..BOMB / MIB {
                out.extend_from_slice(&block);
                crc.update(&zeros);
            }
            out.extend_from_slice(&end);
            out.extend_from_slice(&crc.sum().to_le_bytes());
            out.extend_from_slice(&(BOMB as u32).to_le_bytes());
            Bytes::from(out)
        })
        .clone()
}

fn compressed(enc: &str) -> Reply {
    use std::io::Write;
    let raw = PAGE.as_bytes();
    let body = match enc {
        "gzip" => gzip(raw),
        "deflate" => {
            let mut e = flate2::write::ZlibEncoder::new(Vec::new(), Compression::default());
            e.write_all(raw).unwrap();
            e.finish().unwrap()
        }
        "br" => {
            let mut out = Vec::new();
            brotli::BrotliCompress(&mut &raw[..], &mut out, &Default::default()).unwrap();
            out
        }
        "zstd" => zstd::encode_all(raw, 3).unwrap(),
        _ => return Reply::not_found(),
    };
    Reply::new(200, "text/html; charset=utf-8", body).header("content-encoding", enc)
}

/// 10,000 nested `<div>`s around one sentence (S26).
fn deep() -> String {
    format!(
        "<!doctype html><title>Deep</title><body>{}<p>Deep text survives.</p>{}</body>",
        "<div>".repeat(10_000),
        "</div>".repeat(10_000)
    )
}

/// `/trap/<path>`: every page links one level deeper and to a session-id variant of itself; endless.
fn trap(rest: &str) -> Reply {
    let mut rng = Rng::new(seed(rest));
    let here = format!("/trap/{rest}");
    let deeper = format!("{}/{}", here.trim_end_matches('/'), rng.word());
    Reply::html(page(
        "Link trap",
        "",
        &format!(
            "<main><h1>Trap level {}</h1>{}<a href=\"{deeper}\">deeper</a> <a href=\"{here}?sid={}\">same page</a></main>",
            rest.matches('/').count(),
            paragraphs(&mut rng, 1),
            rng.below(1_000_000)
        ),
    ))
}

/// `/calendar/<year>/<month>`: previous and next month links, for ever in both directions.
fn calendar(rest: &str) -> Reply {
    let mut parts = rest.split('/');
    let (Some(Ok(y)), Some(Ok(m))) = (
        parts.next().map(str::parse::<i64>),
        parts.next().map(str::parse::<i64>),
    ) else {
        return Reply::not_found();
    };
    if !(1..=12).contains(&m) {
        return Reply::not_found();
    }
    let ym = |k: i64| (k.div_euclid(12), k.rem_euclid(12) + 1);
    let (py, pm) = ym(y * 12 + m - 2);
    let (ny, nm) = ym(y * 12 + m);
    Reply::html(page(
        &format!("Calendar {y}-{m:02}"),
        "",
        &format!(
            "<main><h1>{y}-{m:02}</h1><p>No events.</p><a href=\"/calendar/{py}/{pm}\">previous</a> <a href=\"/calendar/{ny}/{nm}\">next</a></main>"
        ),
    ))
}
