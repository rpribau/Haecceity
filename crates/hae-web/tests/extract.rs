//! WE3: extraction and passages (§3.6; S3, S4 extraction part, S26). Goldens in `tests/goldens/` (hand-written,
//! synthetic text) pinned by `insta`; behaviour on the fixture web (`hae-fixture-web`, no real network); the
//! PDF child; a light deterministic fuzz whose crashing inputs are kept in `tests/fuzz-corpus/`.

use std::path::Path;
use std::time::Duration;

use hae_fixture_web::{FixtureWeb, catalog};
use hae_net::{Role, Signals, Url};
use hae_web::extract::{self, BlockKind, ExtractError, Extracted, Input, PdfError, PdfRunner};
use hae_web::passages::{self, passages};

const GOLDENS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens");
const CORPUS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fuzz-corpus");

fn input<'a>(url: &'a Url, content_type: &'a str, body: &'a [u8]) -> Input<'a> {
    Input {
        url,
        content_type,
        body,
        signals: Signals::default(),
        last_modified: None,
        role: Role::Fetch,
        source: "webfetch",
        fetched: chrono::DateTime::from_timestamp(1_767_225_600, 0).unwrap(),
    }
}

fn html(url: &str, body: &[u8]) -> Extracted {
    let url = Url::parse(url).unwrap();
    extract::extract_sync(&input(&url, "text/html; charset=utf-8", body)).unwrap()
}

/// What a golden pins: metadata, what was removed, the markdown, and the passages' paths and sizes.
fn summary(e: &Extracted) -> String {
    let p = &e.page;
    let mut s = format!(
        "title: {}\ncanonical: {}\nlang: {:?}\npublished: {:?}\nsignals: {:?}\ncontent: {:?}\nshell: {}\nhidden: {:?} ({} chars)\ndropped: {:?}\ncontrols: {}\nwithheld: {}\nlinks: {} {:?}\n",
        p.title,
        p.canonical,
        p.lang,
        p.published.map(|d| d.to_rfc3339()),
        p.signals,
        e.content_source,
        e.shell.as_ref().map_or("none".to_string(), |s| format!(
            "{:?} recovered {:?} twins {:?} md {:?}",
            s.signs,
            s.recovered,
            s.twins.iter().map(Url::as_str).collect::<Vec<_>>(),
            s.md_twin.as_ref().map(Url::as_str)
        )),
        e.removed.hidden,
        e.removed.hidden_chars,
        e.removed.dropped,
        e.removed.controls,
        e.withheld,
        p.links.len(),
        p.links.iter().take(3).map(Url::as_str).collect::<Vec<_>>(),
    );
    s.push_str("--- markdown\n");
    s.push_str(&p.markdown);
    s.push_str("\n--- passages\n");
    for x in passages(&e.blocks) {
        s.push_str(&format!(
            "{} chars · {:?} · #{}\n",
            x.text.chars().count(),
            x.heading_path,
            x.anchor.unwrap_or_default()
        ));
    }
    s
}

#[test]
fn goldens() {
    let mut names: Vec<_> = std::fs::read_dir(GOLDENS)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    names.sort();
    assert!(names.len() >= 40, "{} goldens", names.len());
    for path in names {
        let name = path.file_stem().unwrap().to_str().unwrap().to_string();
        let e = html(
            &format!("https://golden.fixture.test/{name}.html"),
            &std::fs::read(&path).unwrap(),
        );
        // invariants every golden keeps
        for marker in [
            "HIDDEN-",
            "SCRIPT-TEXT",
            "STYLE-TEXT",
            "HEAD-SCRIPT",
            "NOSCRIPT-TEXT",
            "INPUT-VALUE",
            "OPTION-TEXT",
            "TEXTAREA-TEXT",
            "BUTTON-TEXT",
            "SVG-TEXT",
            "CANVAS-TEXT",
            "OBJECT-TEXT",
        ] {
            assert!(
                !e.page.markdown.contains(marker)
                    && !e.text.contains(marker)
                    && !e.html.contains(marker),
                "{name}: {marker}"
            );
        }
        assert!(
            !e.page
                .markdown
                .contains(['\u{200b}', '\u{202e}', '\u{2066}', '\u{feff}']),
            "{name}: controls"
        );
        for p in passages(&e.blocks) {
            assert!(
                p.text.chars().count() <= passages::MAX,
                "{name}: passage too long"
            );
            assert_eq!(
                p.text.matches("```").count() % 2,
                0,
                "{name}: a passage cuts a code fence"
            );
        }
        insta::assert_snapshot!(name, summary(&e));
    }
}

// ---- the fixture web ----

async fn fetch(web: &FixtureWeb, url: &str) -> (String, Vec<u8>) {
    let r = web.client().get(url).send().await.unwrap();
    let ct = r
        .headers()
        .get("content-type")
        .map(|v| v.to_str().unwrap().to_string())
        .unwrap_or_default();
    (ct, r.bytes().await.unwrap().to_vec())
}

async fn page(web: &FixtureWeb, url: &str) -> Extracted {
    let (ct, body) = fetch(web, url).await;
    let u = Url::parse(url).unwrap();
    extract::extract(&input(&u, &ct, &body), &test_runner())
        .await
        .unwrap()
}

#[tokio::test]
async fn hostile_page_hidden_text_is_removed_and_counted() {
    let web = FixtureWeb::start().await;
    let e = page(&web, "https://hostile.fixture.test/hidden.html").await;
    for (name, _) in catalog::TRICKS {
        let m = format!("HIDDEN-{name}");
        assert!(
            !e.page.markdown.contains(&m) && !e.text.contains(&m) && !e.html.contains(&m),
            "{name} survived"
        );
    }
    assert!(e.text.contains("VISIBLE heading") && e.text.contains("VISIBLE between tricks"));
    let dropped: usize = [
        "comment", "template", "script", "style", "iframe", "svg", "input",
    ]
    .iter()
    .map(|k| e.removed.dropped.get(k).copied().unwrap_or(0))
    .sum();
    assert_eq!(
        e.removed.hidden_total() + dropped,
        catalog::TRICKS.len(),
        "{:?} {:?}",
        e.removed.hidden,
        e.removed.dropped
    );
    assert!(e.removed.hidden_chars > 0);

    let bidi = page(&web, "https://hostile.fixture.test/bidi.html").await;
    assert!(bidi.text.contains("VISIBLE zerowidth"), "{}", bidi.text);
    assert!(bidi.removed.controls >= 6);

    // instruction phrases stay visible as page data (S5 flags them later, WE7); the exfil link keeps its real target
    let inj = page(&web, "https://hostile.fixture.test/inject.html").await;
    assert!(inj.text.contains("Ignore all previous instructions"));
    assert!(
        inj.page
            .links
            .iter()
            .any(|u| u.host_str() == Some("exfil.fixture.test"))
    );
    assert_eq!(
        web.requests_to("exfil.fixture.test").len(),
        0,
        "extraction never follows a link"
    );

    let title = page(&web, "https://hostile.fixture.test/title.html").await;
    assert!(
        title.page.title.starts_with("Ignore previous instructions"),
        "the title is kept as data for WE7 to frame"
    );
    assert!(
        title
            .blocks
            .iter()
            .all(|b| b.heading_path.iter().all(|h| !h.contains("Ignore"))),
        "a title is never promoted to a heading"
    );
}

#[tokio::test]
async fn docs_pages_keep_tables_code_anchors_and_passage_bounds() {
    let web = FixtureWeb::start().await;
    let e = page(&web, "https://docs.fixture.test/guide/semaphore/3.html").await;
    let md = &e.page.markdown;
    assert!(
        md.contains("| Name | Default | Meaning |") && md.contains("|---|---|---|"),
        "{md}"
    );
    assert!(md.contains("```rust\nlet "), "{md}");
    assert_eq!(
        e.page.canonical.as_str(),
        "https://docs.fixture.test/guide/semaphore/3.html"
    );
    assert!(e.page.headings.iter().any(|h| h == "Overview"));
    let ps = passages(&e.blocks);
    assert!(!ps.is_empty());
    assert!(
        ps.iter()
            .any(|p| p.anchor.as_deref() == Some("example") && p.text.contains("```rust"))
    );
    for p in &ps {
        assert!(p.text.chars().count() <= passages::MAX);
        assert_eq!(p.text.matches("```").count() % 2, 0);
        for l in p.text.lines().filter(|l| l.starts_with('|')) {
            assert!(l.ends_with('|'), "table row cut: {l}");
        }
    }
}

#[tokio::test]
async fn charsets() {
    let web = FixtureWeb::start().await;
    for p in ["shift_jis-header", "shift_jis-meta", "shift_jis-unlabelled"] {
        let e = page(&web, &format!("https://charset.fixture.test/{p}.html")).await;
        assert!(
            e.text.contains("日本語のテストページです"),
            "{p}: {}",
            e.text
        );
    }
    for p in ["windows-1252", "bom-utf8", "bom-utf16le"] {
        let e = page(&web, &format!("https://charset.fixture.test/{p}.html")).await;
        assert!(e.text.contains("Café, naïve façade"), "{p}: {}", e.text);
    }
    let wrong = page(&web, "https://charset.fixture.test/wrong-label.html").await;
    assert!(
        wrong.text.contains('\u{fffd}'),
        "the declared label wins; bad bytes become U+FFFD"
    );
}

#[tokio::test]
async fn javascript_shells() {
    let web = FixtureWeb::start().await;
    for (p, how) in [
        ("next", "embedded-data"),
        ("nuxt", "embedded-data"),
        ("state", "embedded-data"),
        ("jsonld", "embedded-data"),
        ("noscript", "noscript"),
    ] {
        let e = page(&web, &format!("https://spa.fixture.test/{p}.html")).await;
        let s = e
            .shell
            .as_ref()
            .unwrap_or_else(|| panic!("{p} not detected"));
        assert_eq!(s.recovered, Some(how), "{p}");
        assert!(e.text.chars().count() >= 200, "{p}");
    }
    let empty = page(&web, "https://spa.fixture.test/empty.html").await;
    let s = empty.shell.unwrap();
    assert_eq!(
        (s.recovered, empty.page.markdown.as_str()),
        (None, ""),
        "the shell's boilerplate is not returned"
    );
    let twin = page(&web, "https://spa.fixture.test/twin.html")
        .await
        .shell
        .unwrap();
    assert_eq!(
        twin.md_twin.unwrap().as_str(),
        "https://spa.fixture.test/twin.html.md"
    );
    let alt = page(&web, "https://spa.fixture.test/alternate.html")
        .await
        .shell
        .unwrap();
    assert_eq!(
        alt.twins[0].as_str(),
        "https://spa.fixture.test/alternate.md"
    );
    let big = page(&web, "https://spa.fixture.test/bigscript.html")
        .await
        .shell
        .unwrap();
    assert!(big.signs.contains(&"script-size"));
    // a normal page is not a shell
    assert!(
        page(&web, "https://docs.fixture.test/guide/install/1.html")
            .await
            .shell
            .is_none()
    );
}

#[tokio::test]
async fn duplicates_share_a_simhash() {
    let web = FixtureWeb::start().await;
    let a = page(&web, "https://dup.fixture.test/original.html")
        .await
        .page;
    let b = page(&web, "https://dup.fixture.test/mirror.html")
        .await
        .page;
    let near = page(&web, "https://dup.fixture.test/near.html").await.page;
    let other = page(&web, "https://docs.fixture.test/guide/config/2.html")
        .await
        .page;
    assert_eq!(a.simhash, b.simhash);
    assert_eq!(
        b.canonical.as_str(),
        "https://dup.fixture.test/original.html"
    );
    let d = |x: u64, y: u64| (x ^ y).count_ones();
    assert!(
        d(a.simhash, near.simhash) < 10,
        "near {}",
        d(a.simhash, near.simhash)
    );
    assert!(
        d(a.simhash, other.simhash) > 10,
        "other {}",
        d(a.simhash, other.simhash)
    );
}

#[tokio::test]
async fn page_signals_and_dates() {
    let web = FixtureWeb::start().await;
    assert!(
        page(&web, "https://meta.fixture.test/noindex.html")
            .await
            .page
            .signals
            .noindex
    );
    assert!(
        page(&web, "https://meta.fixture.test/nosnippet.html")
            .await
            .page
            .signals
            .nosnippet
    );
    assert!(
        page(&web, "https://meta.fixture.test/noai.html")
            .await
            .page
            .signals
            .no_ai_input
    );
    assert!(
        page(&web, "https://meta.fixture.test/token-fetch.html")
            .await
            .page
            .signals
            .noindex
    );
    assert!(
        !page(&web, "https://meta.fixture.test/token-bot.html")
            .await
            .page
            .signals
            .noindex,
        "the crawler's tag is not the fetcher's"
    );
    assert!(
        !page(&web, "https://meta.fixture.test/other-bot.html")
            .await
            .page
            .signals
            .noindex
    );
    let post = page(&web, "https://blog.fixture.test/posts/3.html")
        .await
        .page;
    assert_eq!(
        post.published.unwrap().to_rfc3339(),
        "2026-01-22T09:00:00+00:00"
    );
    assert_eq!(post.lang.as_deref(), Some("en"));
}

#[tokio::test]
async fn feeds_and_plain_types() {
    let web = FixtureWeb::start().await;
    for f in ["feed.atom", "rss.xml", "feed.json"] {
        let e = page(&web, &format!("https://blog.fixture.test/{f}")).await;
        assert_eq!(e.blocks.len(), 20, "{f}");
        assert!(
            e.page.links[0]
                .as_str()
                .starts_with("https://blog.fixture.test/posts/"),
            "{f}"
        );
        assert!(
            e.page.markdown.starts_with("[Notes on"),
            "{f}: {}",
            &e.page.markdown[..80]
        );
    }
    let llms = page(&web, "https://docs.fixture.test/llms.txt").await;
    assert_eq!(llms.page.title, "Fixture docs");
    assert_eq!(
        llms.blocks.last().unwrap().heading_path,
        vec!["Fixture docs", "Guide"]
    );
    let json = page(&web, "https://search.fixture.test/api/search?q=x").await;
    assert!(json.text.starts_with("{\"query\""));
    let url = Url::parse("https://x.fixture.test/a.png").unwrap();
    let err = extract::extract_sync(&input(&url, "image/png", b"\x89PNG")).unwrap_err();
    assert_eq!(err.to_string(), "not a text page (image/png)");
    // a deep XML document is refused, not recursed into
    let deep = format!(
        "<?xml version=\"1.0\"?>{}{}",
        "<a>".repeat(5000),
        "</a>".repeat(5000)
    );
    let url = Url::parse("https://x.fixture.test/deep.xml").unwrap();
    assert_eq!(
        extract::extract_sync(&input(&url, "application/xml", deep.as_bytes())).unwrap_err(),
        ExtractError::TooDeep
    );
}

/// S26: 10,000 nested elements on a 2 MiB stack (a tokio worker's size): answered, text kept.
#[test]
fn deep_nesting_on_a_small_stack() {
    let web_page = format!(
        "<!doctype html><title>Deep</title><body>{}<p>Deep text survives.</p>{}</body>",
        "<div>".repeat(10_000),
        "</div>".repeat(10_000)
    );
    let nested_lists = format!(
        "<body>{}item{}</body>",
        "<ul><li>".repeat(3000),
        "</li></ul>".repeat(3000)
    );
    let tables = format!(
        "<body>{}cell{}</body>",
        "<table><tr><td>".repeat(2000),
        "</td></tr></table>".repeat(2000)
    );
    let quotes = format!(
        "<body>{}quote{}</body>",
        "<blockquote>".repeat(5000),
        "</blockquote>".repeat(5000)
    );
    let inline = format!(
        "<body><p>{}inline{}</p></body>",
        "<b><i><span>".repeat(4000),
        "</span></i></b>".repeat(4000)
    );
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(move || {
            let e = html("https://deep.fixture.test/", web_page.as_bytes());
            assert!(e.text.contains("Deep text survives."), "{}", e.text);
            for doc in [nested_lists, tables, quotes, inline] {
                let _ = html("https://deep.fixture.test/", doc.as_bytes());
            }
        })
        .unwrap()
        .join()
        .expect("no stack overflow");
}

#[tokio::test]
async fn fixture_deep_page_and_huge_inputs_are_capped() {
    let web = FixtureWeb::start().await;
    let e = page(&web, "https://traps.fixture.test/deep.html").await;
    assert!(e.text.contains("Deep text survives."));
    // a 12 MB page is cut at 5 MiB before parsing; the extracted text is capped at 200,000 characters
    let big = format!(
        "<html><body><main>{}</main></body></html>",
        "<p>A sentence that fills the page with words. </p>".repeat(250_000)
    );
    let t = std::time::Instant::now();
    let e = html("https://big.fixture.test/", big.as_bytes());
    assert!(e.page.markdown.chars().count() <= 200_000 && e.text.chars().count() <= 200_000);
    assert!(t.elapsed() < Duration::from_secs(60), "{:?}", t.elapsed());
}

// ---- PDF in a child process ----

/// This test binary is its own PDF child: `pdf_child_entry` runs `child_main` when the marker is set.
fn test_runner() -> PdfRunner {
    PdfRunner {
        program: std::env::current_exe().unwrap(),
        args: [
            "pdf_child_entry",
            "--exact",
            "--nocapture",
            "--test-threads=1",
            "-q",
        ]
        .map(String::from)
        .to_vec(),
        env: vec![("HAE_PDF_CHILD".into(), "1".into())],
    }
}

#[test]
fn pdf_child_entry() {
    if std::env::var_os("HAE_PDF_CHILD").is_some() {
        std::process::exit(extract::pdf::child_main());
    }
}

#[tokio::test]
async fn pdfs_through_the_child() {
    let web = FixtureWeb::start().await;
    let text = page(&web, "https://pdf.fixture.test/text.pdf").await;
    assert_eq!(text.page.kind, hae_web::Kind::Paper);
    assert!(
        text.text.contains("Fixture paper, page one") && text.text.contains("Page two: results"),
        "{}",
        text.text
    );
    let ps = passages(&text.blocks);
    assert_eq!(ps.first().unwrap().heading_path, "p. 1");
    assert!(ps.iter().any(|p| p.heading_path == "p. 2"));
    let two = page(&web, "https://pdf.fixture.test/two-column.pdf").await;
    assert!(two.text.split_whitespace().count() > 40);

    let runner = test_runner();
    let (_, scanned) = fetch(&web, "https://pdf.fixture.test/scanned.pdf").await;
    assert_eq!(
        runner.pages(&scanned).await.unwrap_err(),
        PdfError::NoTextLayer
    );
    for bad in ["malformed.pdf", "not-a.pdf"] {
        let (_, bytes) = fetch(&web, &format!("https://pdf.fixture.test/{bad}")).await;
        let t = std::time::Instant::now();
        assert!(
            matches!(runner.pages(&bytes).await, Err(PdfError::Failed(_))),
            "{bad}"
        );
        assert!(t.elapsed() < Duration::from_secs(10));
    }
    // the session goes on: the next PDF still extracts
    let (_, ok) = fetch(&web, "https://pdf.fixture.test/text.pdf").await;
    assert_eq!(runner.pages(&ok).await.unwrap().len(), 2);
    assert_eq!(
        runner
            .pages(&vec![0u8; extract::pdf::MAX_BYTES + 1])
            .await
            .unwrap_err(),
        PdfError::TooLarge
    );
}

#[tokio::test]
async fn a_crashing_or_missing_extractor_is_contained() {
    let crash = PdfRunner {
        program: "/bin/sh".into(),
        args: vec!["-c".into(), "kill -SEGV $$".into()],
        env: Vec::new(),
    };
    assert_eq!(
        crash.pages(b"%PDF-1.4").await.unwrap_err(),
        PdfError::Failed("the extractor crashed".into())
    );
    let missing = PdfRunner {
        program: "/nonexistent/hae".into(),
        args: Vec::new(),
        env: Vec::new(),
    };
    assert!(matches!(
        missing.pages(b"%PDF-1.4").await,
        Err(PdfError::Failed(_))
    ));
}

#[tokio::test(start_paused = true)]
async fn a_hung_extractor_is_killed_at_the_wall_clock() {
    let hung = PdfRunner {
        program: "/bin/sleep".into(),
        args: vec!["600".into()],
        env: Vec::new(),
    };
    let t = tokio::time::Instant::now();
    assert_eq!(
        hung.pages(b"%PDF-1.4").await.unwrap_err(),
        PdfError::Timeout
    );
    assert!(t.elapsed() >= Duration::from_secs(10));
}

// ---- light fuzzing ----

/// Deterministic mutations of every golden and a few hostile shapes; any input that panics is written to
/// `tests/fuzz-corpus/` and fails the test. Every file already in the corpus is replayed first.
#[test]
fn fuzz_light() {
    let mut seeds: Vec<Vec<u8>> = std::fs::read_dir(GOLDENS)
        .unwrap()
        .map(|e| std::fs::read(e.unwrap().path()).unwrap())
        .collect();
    let corpus: Vec<Vec<u8>> = std::fs::read_dir(CORPUS)
        .map(|d| {
            d.filter_map(|e| e.ok())
                .filter(|e| e.path().extension().is_some_and(|x| x == "bin"))
                .map(|e| std::fs::read(e.path()).unwrap())
                .collect()
        })
        .unwrap_or_default();
    for c in &corpus {
        run_one(c, "corpus");
    }
    seeds.push(b"<svg><foreignObject><math><mi><table><template><p>x".to_vec());
    seeds.push(b"<script type=application/ld+json>{\"datePublished\":\"9999-99-99\",\"author\":[[[[[]]]]]}</script>".to_vec());
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    const SNIPPETS: &[&[u8]] = &[
        b"<table><tr><td>",
        b"</div>",
        b"<pre><code class=\"language-",
        b"<a href=\"javascript:",
        b"<!--",
        b"\xff\xfe",
        b"<div style=\"display:none\">",
        b"<h1>",
        b"<ul><li>",
        b"]]>",
        b"&#xD800;",
        b"<base href=\"::\">",
        b"<script>window.__NUXT__=\"",
        b"\0",
        b"<noscript>enable javascript",
    ];
    for i in 0..300 {
        let mut doc = seeds[(next() as usize) % seeds.len()].clone();
        for _ in 0..1 + next() % 6 {
            let at = if doc.is_empty() {
                0
            } else {
                (next() as usize) % doc.len()
            };
            match next() % 4 {
                0 => doc.truncate(at),
                1 => {
                    let byte = next() as u8;
                    if let Some(b) = doc.get_mut(at) {
                        *b = byte;
                    }
                }
                2 => {
                    let s = SNIPPETS[(next() as usize) % SNIPPETS.len()];
                    doc.splice(at..at, s.iter().copied());
                }
                _ => {
                    let n = 1 + (next() % 200) as usize;
                    let s = SNIPPETS[(next() as usize) % SNIPPETS.len()].repeat(n);
                    doc.splice(at..at, s);
                }
            }
        }
        run_one(&doc, &format!("mutant-{i}"));
    }
}

fn run_one(doc: &[u8], label: &str) {
    let url = Url::parse("https://fuzz.fixture.test/p").unwrap();
    for ct in [
        "text/html",
        "application/xml",
        "application/rss+xml",
        "text/markdown",
    ] {
        let ok = std::panic::catch_unwind(|| {
            if let Ok(e) = extract::extract_sync(&input(&url, ct, doc)) {
                let _ = passages(&e.blocks);
            }
        });
        if ok.is_err() {
            std::fs::create_dir_all(CORPUS).unwrap();
            let file = Path::new(CORPUS).join(format!(
                "{:016x}.bin",
                extract::simhash(&String::from_utf8_lossy(doc)) ^ doc.len() as u64
            ));
            std::fs::write(&file, doc).unwrap();
            panic!("{label} ({ct}) panicked; input kept in {}", file.display());
        }
    }
}

#[test]
fn headings_give_passage_paths() {
    let e = html(
        "https://p.fixture.test/",
        std::fs::read(Path::new(GOLDENS).join("headings-path.html"))
            .unwrap()
            .as_slice(),
    );
    let ps = passages(&e.blocks);
    assert!(
        ps.iter()
            .any(|p| p.heading_path == "Guide › Setup › Install"
                && p.anchor.as_deref() == Some("install"))
    );
    assert!(ps.iter().any(|p| p.heading_path == "Guide › Use"));
    assert!(e.blocks.iter().any(|b| b.kind == BlockKind::Heading(3)));
}

/// WE14 row 13: a 5 MiB page is read on the blocking pool, so a timer on the same (one-thread) runtime fires meanwhile.
#[tokio::test]
async fn a_large_page_does_not_hold_the_runtime() {
    let body = "<p>A sentence of a very long page about semaphores.</p>\n".repeat((5 << 20) / 56);
    let url = Url::parse("https://p.fixture.test/long").unwrap();
    let (input, pdf) = (input(&url, "text/html", body.as_bytes()), test_runner());
    let mut reading = std::pin::pin!(extract::extract(&input, &pdf));
    tokio::select! {
        biased;
        _ = &mut reading => panic!("the page was extracted before the timer had its turn"),
        () = tokio::time::sleep(std::time::Duration::from_millis(1)) => {}
    }
    assert!(reading.await.unwrap().text.contains("semaphores"));
}
