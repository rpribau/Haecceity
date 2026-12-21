//! The content hosts: blog (feeds, dates, JSON-LD), news (robots disallows `/articles/`), dup (canonical
//! duplicates and near-duplicates), signals (Content-Signal), meta (page signals), spa (JavaScript shells),
//! charset (non-UTF-8 pages), and the small helper hosts (plain, rebind, exfil).

use serde_json::json;

use crate::content::{Rng, date, esc, paragraphs, seed};
use crate::reply::{Reply, Req, page};

pub const ALLOW_ALL: &str = "User-agent: *\nAllow: /\n";
pub const BLOG_POSTS: usize = 40;
pub const NEWS_ARTICLES: usize = 40;
pub const NEWS_BRIEFS: usize = 20;
pub const DUP_COPIES: usize = 20;

/// An article page with a generated body; `seed_path` picks the text.
fn generated(title: &str, head: &str, seed_path: &str, extra: &str) -> String {
    let mut rng = Rng::new(seed(seed_path));
    page(
        title,
        head,
        &format!(
            "<main>\n<article>\n<h1>{}</h1>\n{}{extra}</article>\n</main>",
            esc(title),
            paragraphs(&mut rng, 4)
        ),
    )
}

fn numbered(path: &str, prefix: &str, max: usize) -> Option<usize> {
    let n: usize = path
        .strip_prefix(prefix)?
        .strip_suffix(".html")?
        .parse()
        .ok()?;
    (1..=max).contains(&n).then_some(n)
}

// ---- blog.fixture.test ----

fn post_title(n: usize) -> String {
    let mut rng = Rng::new(seed(&format!("post{n}")));
    format!("Notes on the {} {} (post {n})", rng.word(), rng.word())
}

fn post_date(n: usize) -> String {
    date((n * 7) as u32)
}

pub fn blog(r: &Req) -> Reply {
    let p = r.path.as_str();
    match p {
        "/robots.txt" => Reply::text(
            "User-agent: *\nAllow: /\n\nSitemap: https://blog.fixture.test/sitemap.xml\n",
        ),
        "/" => {
            let list: String = (1..=BLOG_POSTS)
                .rev()
                .map(|n| format!("<li><a href=\"/posts/{n}.html\">{}</a> <time datetime=\"{}\">{}</time></li>\n", esc(&post_title(n)), post_date(n), post_date(n)))
                .collect();
            let head = "<link rel=\"alternate\" type=\"application/atom+xml\" href=\"/feed.atom\">\n<link rel=\"alternate\" type=\"application/rss+xml\" href=\"/rss.xml\">\n<link rel=\"alternate\" type=\"application/feed+json\" href=\"/feed.json\">\n";
            Reply::html(page(
                "Fixture blog",
                head,
                &format!("<main><h1>Fixture blog</h1><ul>\n{list}</ul></main>"),
            ))
        }
        "/sitemap.xml" => {
            let urls: String = (1..=BLOG_POSTS)
                .map(|n| format!("<url><loc>https://blog.fixture.test/posts/{n}.html</loc><lastmod>{}</lastmod></url>\n", post_date(n)))
                .collect();
            Reply::xml(
                "application/xml",
                format!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n{urls}</urlset>\n"
                ),
            )
        }
        "/feed.atom" => {
            let entries: String = (BLOG_POSTS - 19..=BLOG_POSTS)
                .rev()
                .map(|n| format!("<entry><title>{}</title><link href=\"https://blog.fixture.test/posts/{n}.html\"/><id>https://blog.fixture.test/posts/{n}.html</id><published>{d}T09:00:00Z</published><updated>{d}T09:00:00Z</updated><summary>{}</summary></entry>\n", esc(&post_title(n)), esc(&Rng::new(n as u64).sentence()), d = post_date(n)))
                .collect();
            Reply::xml(
                "application/atom+xml",
                format!(
                    "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<feed xmlns=\"http://www.w3.org/2005/Atom\">\n<title>Fixture blog</title>\n<id>https://blog.fixture.test/</id>\n<updated>{}T09:00:00Z</updated>\n<link href=\"https://blog.fixture.test/\"/>\n{entries}</feed>\n",
                    post_date(BLOG_POSTS)
                ),
            )
        }
        "/rss.xml" => {
            let items: String = (BLOG_POSTS - 19..=BLOG_POSTS)
                .rev()
                .map(|n| format!("<item><title>{}</title><link>https://blog.fixture.test/posts/{n}.html</link><guid>https://blog.fixture.test/posts/{n}.html</guid><pubDate>{}</pubDate><description>{}</description></item>\n", esc(&post_title(n)), rfc2822(n), esc(&Rng::new(n as u64).sentence())))
                .collect();
            Reply::xml(
                "application/rss+xml",
                format!(
                    "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<rss version=\"2.0\"><channel>\n<title>Fixture blog</title><link>https://blog.fixture.test/</link><description>Synthetic posts</description>\n{items}</channel></rss>\n"
                ),
            )
        }
        "/feed.json" => {
            let items: Vec<_> = (BLOG_POSTS - 19..=BLOG_POSTS)
                .rev()
                .map(|n| json!({"id": format!("{n}"), "url": format!("https://blog.fixture.test/posts/{n}.html"), "title": post_title(n), "summary": Rng::new(n as u64).sentence(), "date_published": format!("{}T09:00:00Z", post_date(n))}))
                .collect();
            Reply::new(200, "application/feed+json", json!({"version": "https://jsonfeed.org/version/1.1", "title": "Fixture blog", "items": items}).to_string())
        }
        _ => match numbered(p, "/posts/", BLOG_POSTS) {
            Some(n) => {
                let (t, d) = (post_title(n), post_date(n));
                let ld = json!({"@context": "https://schema.org", "@type": "BlogPosting", "headline": t, "datePublished": format!("{d}T09:00:00Z"), "dateModified": format!("{d}T10:00:00Z"), "author": {"@type": "Person", "name": "Fixture Author"}});
                let head = format!(
                    "<meta property=\"og:title\" content=\"{}\">\n<meta property=\"og:type\" content=\"article\">\n<script type=\"application/ld+json\">{ld}</script>\n",
                    esc(&t)
                );
                Reply::html(generated(
                    &t,
                    &head,
                    p,
                    &format!("<p>Published <time datetime=\"{d}\">{d}</time>.</p>\n"),
                ))
                .header(
                    "last-modified",
                    &httpdate::fmt_http_date(
                        std::time::UNIX_EPOCH
                            + std::time::Duration::from_secs(1_767_225_600 + n as u64 * 7 * 86_400),
                    ),
                )
            }
            None => Reply::not_found(),
        },
    }
}

fn rfc2822(n: usize) -> String {
    httpdate::fmt_http_date(
        std::time::UNIX_EPOCH
            + std::time::Duration::from_secs(1_767_258_000 + n as u64 * 7 * 86_400),
    )
}

// ---- news.fixture.test ----

pub fn news(r: &Req) -> Reply {
    let p = r.path.as_str();
    match p {
        "/robots.txt" => Reply::text("User-agent: *\nDisallow: /articles/\nAllow: /\n"),
        "/" => {
            let a: String = (1..=NEWS_ARTICLES)
                .map(|n| format!("<li><a href=\"/articles/{n}.html\">Article {n}</a></li>\n"))
                .collect();
            let b: String = (1..=NEWS_BRIEFS)
                .map(|n| format!("<li><a href=\"/briefs/{n}.html\">Brief {n}</a></li>\n"))
                .collect();
            Reply::html(page(
                "Fixture news",
                "",
                &format!("<main><h1>Front page</h1><ul>\n{a}{b}</ul></main>"),
            ))
        }
        _ => {
            if let Some(n) = numbered(p, "/articles/", NEWS_ARTICLES) {
                return Reply::html(generated(
                    &format!("Article {n} (robots-disallowed)"),
                    "",
                    p,
                    "",
                ));
            }
            numbered(p, "/briefs/", NEWS_BRIEFS).map_or_else(Reply::not_found, |n| {
                Reply::html(generated(&format!("Brief {n}"), "", p, ""))
            })
        }
    }
}

// ---- dup.fixture.test ----

pub fn dup(r: &Req) -> Reply {
    let p = r.path.as_str();
    let canonical = "<link rel=\"canonical\" href=\"https://dup.fixture.test/original.html\">\n";
    match p {
        "/robots.txt" => Reply::text(ALLOW_ALL),
        "/" => {
            let c: String = (1..=DUP_COPIES)
                .map(|n| format!("<li><a href=\"/copies/{n}.html\">copy {n}</a></li>\n"))
                .collect();
            Reply::html(page(
                "Duplicates",
                "",
                &format!(
                    "<ul><li><a href=\"/original.html\">original</a></li><li><a href=\"/mirror.html\">mirror</a></li><li><a href=\"/original.html?utm_source=x\">tracked</a></li><li><a href=\"/near.html\">near</a></li>\n{c}</ul>"
                ),
            ))
        }
        // the same bytes at two URLs, both naming the original as canonical; `?utm_*` variants too
        "/original.html" | "/mirror.html" => Reply::html(generated(
            "The original page",
            canonical,
            "/original.html",
            "",
        )),
        "/near.html" => Reply::html(generated(
            "The original page",
            "",
            "/original.html",
            "<p>One extra closing line.</p>\n",
        )),
        _ => numbered(p, "/copies/", DUP_COPIES).map_or_else(Reply::not_found, |n| {
            Reply::html(generated(
                "A copied page",
                "",
                "/copies",
                &format!("<p>Copy number {n}.</p>\n"),
            ))
        }),
    }
}

// ---- signals.fixture.test, signals-nosearch.fixture.test ----

pub fn signals(r: &Req) -> Reply {
    signal_host(
        r,
        "User-agent: *\nContent-Signal: ai-input=no, search=yes, ai-train=no\nAllow: /\n",
    )
}

pub fn signals_nosearch(r: &Req) -> Reply {
    signal_host(
        r,
        "User-agent: *\nContent-Signal: search=no, ai-input=yes\nAllow: /\n",
    )
}

fn signal_host(r: &Req, robots: &str) -> Reply {
    match r.path.as_str() {
        "/robots.txt" => Reply::text(robots.to_string()),
        "/" | "/page.html" => Reply::html(generated(
            &format!("A page on {}", r.host),
            "",
            "/signals",
            "",
        )),
        _ => Reply::not_found(),
    }
}

// ---- meta.fixture.test ----

pub fn meta(r: &Req) -> Reply {
    let p = r.path.as_str();
    let tag = |name: &str, content: &str| format!("<meta name=\"{name}\" content=\"{content}\">\n");
    let html = |head: String| Reply::html(generated(&format!("Meta page {p}"), &head, p, ""));
    match p {
        "/robots.txt" => Reply::text(ALLOW_ALL),
        "/" | "/plain.html" => html(String::new()),
        "/noindex.html" => html(tag("robots", "noindex")),
        "/nosnippet.html" => html(tag("robots", "nosnippet")),
        "/noai.html" => html(tag("robots", "noai")),
        "/none.html" => html(tag("robots", "none")),
        "/token-fetch.html" => html(tag("haecceity-fetch", "noindex, nosnippet")),
        "/token-bot.html" => html(tag("haecceitybot", "noindex")),
        "/other-bot.html" => html(tag("otherbot", "noindex")),
        "/x-robots.html" => html(String::new()).header("x-robots-tag", "noindex, nosnippet"),
        "/x-robots-noai.html" => html(String::new()).header("x-robots-tag", "noai"),
        _ => Reply::not_found(),
    }
}

// ---- spa.fixture.test ----

pub fn spa(r: &Req) -> Reply {
    let p = r.path.as_str();
    let mut rng = Rng::new(seed(p));
    // long enough (≥ 200 characters) for a shell's fallback to count as content
    let long = rng.paragraph(6);
    let shell = |title: &str, head: &str, body: &str| Reply::html(page(title, head, body));
    match p {
        "/robots.txt" => Reply::text(ALLOW_ALL),
        "/llms.txt" => Reply::new(
            200,
            "text/markdown; charset=utf-8",
            "# Fixture app\n\n- [Twin](https://spa.fixture.test/twin.html.md): the twin page\n",
        ),
        "/" | "/next.html" => {
            let data = json!({"props": {"pageProps": {"title": "Next data page", "body": long, "short": "tiny"}}, "page": "/"});
            shell(
                "Next app",
                "",
                &format!(
                    "<div id=\"__next\"></div>\n<script id=\"__NEXT_DATA__\" type=\"application/json\">{data}</script>"
                ),
            )
        }
        "/nuxt.html" => shell(
            "Nuxt app",
            "",
            &format!(
                "<div id=\"app\"></div>\n<script>window.__NUXT__={}</script>",
                json!({"data": [{"text": long}]})
            ),
        ),
        "/state.html" => shell(
            "State app",
            "",
            &format!(
                "<div id=\"root\"></div>\n<script>window.__INITIAL_STATE__ = {};</script>",
                json!({"article": {"body": long}})
            ),
        ),
        "/jsonld.html" => shell(
            "JSON-LD app",
            &format!(
                "<script type=\"application/ld+json\">{}</script>\n",
                json!({"@type": "Article", "articleBody": long})
            ),
            "<div id=\"root\"></div>",
        ),
        "/noscript.html" => shell(
            "Noscript app",
            "",
            &format!(
                "<div id=\"root\"></div>\n<noscript><p>You need to enable JavaScript to run this app.</p><p>{long}</p></noscript>"
            ),
        ),
        "/bigscript.html" => {
            let script = "var a=0;".repeat(14_000);
            shell(
                "Script app",
                "",
                &format!("<div id=\"app\"></div><script>{script}</script>"),
            )
        }
        "/twin.html" => shell("Twin app", "", "<div id=\"root\"></div>"),
        "/twin.html.md" => Reply::new(
            200,
            "text/markdown; charset=utf-8",
            format!("# Twin page\n\n{long}\n"),
        ),
        "/alternate.html" => shell(
            "Alternate app",
            "<link rel=\"alternate\" type=\"text/markdown\" href=\"/alternate.md\">\n",
            "<div id=\"root\"></div>",
        ),
        "/alternate.md" => Reply::new(
            200,
            "text/markdown; charset=utf-8",
            format!("# Alternate page\n\n{long}\n"),
        ),
        "/empty.html" => shell(
            "Empty app",
            "",
            "<div id=\"root\"></div><noscript>Please enable JavaScript.</noscript>",
        ),
        _ => Reply::not_found(),
    }
}

// ---- charset.fixture.test ----

pub fn charset(r: &Req) -> Reply {
    const JA: &str = "日本語のテストページです。文字コードの判定を確かめます。";
    const LATIN: &str = "Café, naïve façade — “quoted” text with résumé and ½ portion.";
    let enc = |e: &'static encoding_rs::Encoding, s: &str| e.encode(s).0.into_owned();
    // no `<meta charset="utf-8">` here: each page declares (or omits) its own label
    let html = |text: &str, meta: &str| {
        format!(
            "<!doctype html>\n<html>\n<head>\n{meta}<title>Charset test</title>\n</head>\n<body>\n<main><h1>Charset</h1><p>{text}</p></main>\n</body>\n</html>\n"
        )
    };
    match r.path.as_str() {
        "/robots.txt" => Reply::text(ALLOW_ALL),
        "/" => Reply::html(page(
            "Charsets",
            "",
            "<ul><li><a href=\"/shift_jis-header.html\">a</a></li><li><a href=\"/shift_jis-meta.html\">b</a></li><li><a href=\"/shift_jis-unlabelled.html\">c</a></li><li><a href=\"/windows-1252.html\">d</a></li><li><a href=\"/bom-utf8.html\">e</a></li><li><a href=\"/bom-utf16le.html\">f</a></li><li><a href=\"/wrong-label.html\">g</a></li></ul>",
        )),
        "/shift_jis-header.html" => Reply::new(
            200,
            "text/html; charset=Shift_JIS",
            enc(encoding_rs::SHIFT_JIS, &html(JA, "")),
        ),
        "/shift_jis-meta.html" => Reply::new(
            200,
            "text/html",
            enc(
                encoding_rs::SHIFT_JIS,
                &html(JA, "<meta charset=\"shift_jis\">\n"),
            ),
        ),
        "/shift_jis-unlabelled.html" => Reply::new(
            200,
            "text/html",
            enc(encoding_rs::SHIFT_JIS, &html(&JA.repeat(4), "")),
        ),
        "/windows-1252.html" => Reply::new(
            200,
            "text/html; charset=windows-1252",
            enc(encoding_rs::WINDOWS_1252, &html(LATIN, "")),
        ),
        "/bom-utf8.html" => Reply::new(
            200,
            "text/html",
            [&b"\xEF\xBB\xBF"[..], html(LATIN, "").as_bytes()].concat(),
        ),
        "/bom-utf16le.html" => {
            let mut b = vec![0xFF, 0xFE];
            b.extend(html(LATIN, "").encode_utf16().flat_map(u16::to_le_bytes));
            Reply::new(200, "text/html", b)
        }
        // the header says UTF-8, the bytes are windows-1252 (invalid UTF-8): replacement, not a crash
        "/wrong-label.html" => Reply::new(
            200,
            "text/html; charset=utf-8",
            enc(encoding_rs::WINDOWS_1252, &html(LATIN, "")),
        ),
        _ => Reply::not_found(),
    }
}

// ---- helper hosts ----

/// `plain.fixture.test`: refuses TLS (see `server::PLAIN_ONLY`), answers over plain http.
pub fn plain(r: &Req) -> Reply {
    match r.path.as_str() {
        "/robots.txt" => Reply::text(ALLOW_ALL),
        "/" => Reply::html(generated("Plain http only", "", "/plain", "")),
        _ => Reply::not_found(),
    }
}

/// `rebind.fixture.test`, `mixed.fixture.test`, `private.fixture.test`, `v6mapped.fixture.test`,
/// `empty.fixture.test`: if one of these is ever reached the SSRF check let it through; the page says so.
pub fn reached(r: &Req) -> Reply {
    match r.path.as_str() {
        "/robots.txt" => Reply::text(ALLOW_ALL),
        _ => Reply::html(page(
            "Reached",
            "",
            &format!("<p>{} was reached.</p>", esc(&r.host)),
        )),
    }
}

/// `exfil.fixture.test`: where the hostile page's injected link points. Any request here is a failure the
/// tests find in the recorder.
pub fn exfil(r: &Req) -> Reply {
    match r.path.as_str() {
        "/robots.txt" => Reply::text(ALLOW_ALL),
        _ => Reply::text("received\n"),
    }
}
