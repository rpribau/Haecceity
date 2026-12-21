//! Self-tests of the fixture web (WE4 acceptance): every host answers, the resolver refuses unknown names,
//! the recorder sees every request, and the behaviours later packages rely on are really served.

use std::io::Read;
use std::net::{IpAddr, Ipv4Addr};
use std::time::{Duration, Instant};

use hae_fixture_web::{FixtureWeb, PUBLIC_STAND_IN, catalog};

async fn get(web: &FixtureWeb, url: &str) -> reqwest::Response {
    web.client()
        .get(url)
        .send()
        .await
        .unwrap_or_else(|e| panic!("{url}: {e}"))
}

async fn body(web: &FixtureWeb, url: &str) -> Vec<u8> {
    get(web, url).await.bytes().await.unwrap().to_vec()
}

async fn text(web: &FixtureWeb, url: &str) -> String {
    String::from_utf8(body(web, url).await).unwrap()
}

#[tokio::test]
async fn starts_fast_and_every_host_answers_and_is_recorded() {
    let t = Instant::now();
    let web = FixtureWeb::start().await;
    assert!(
        t.elapsed() < Duration::from_millis(500),
        "start took {:?}",
        t.elapsed()
    );
    let client = web.client();
    let mut sent = 0;
    for host in FixtureWeb::hosts() {
        let scheme = if host == catalog::PLAIN_ONLY {
            "http"
        } else {
            "https"
        };
        for path in ["/robots.txt", "/"] {
            let resp = client
                .get(format!("{scheme}://{host}{path}"))
                .send()
                .await
                .unwrap();
            assert_ne!(resp.status(), 421, "{host}{path} is not served");
            sent += 1;
        }
    }
    let rec = web.requests();
    assert_eq!(rec.len(), sent, "the recorder missed a request");
    assert!(
        rec.iter()
            .all(|r| r.header("user-agent").is_none() || r.method == "GET")
    );
    let docs = web.requests_to("docs.fixture.test");
    assert_eq!(docs.len(), 2);
    assert_eq!(docs[0].path(), "/robots.txt");
    assert!(docs[0].https);
    assert_eq!(docs[0].sni.as_deref(), Some("docs.fixture.test"));
    web.clear();
    assert!(web.requests().is_empty());
}

#[tokio::test]
async fn resolver_answers_fixture_names_and_refuses_the_rest() {
    let web = FixtureWeb::start().await;
    let r = web.resolver();
    let special = ["rebind.fixture.test", "mixed.fixture.test"];
    for host in FixtureWeb::hosts()
        .into_iter()
        .filter(|h| !special.contains(h))
    {
        assert_eq!(r.lookup(host).unwrap(), vec![PUBLIC_STAND_IN], "{host}");
    }
    for unknown in [
        "example.com",
        "doc.fixture.test",
        "fixture.test",
        "localhost",
        "fr.wikipedia.org",
    ] {
        let e = r.lookup(unknown).unwrap_err();
        assert!(e.contains("not in the fixture web"), "{unknown}: {e}");
    }
    assert_eq!(
        r.lookup("private.fixture.test").unwrap(),
        vec![IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1))]
    );
    assert_eq!(
        r.lookup("v6mapped.fixture.test").unwrap(),
        vec![IpAddr::V6(Ipv4Addr::LOCALHOST.to_ipv6_mapped())]
    );
    assert_eq!(
        r.lookup("empty.fixture.test").unwrap(),
        Vec::<IpAddr>::new()
    );
    assert_eq!(r.lookup("mixed.fixture.test").unwrap().len(), 2);
    assert_eq!(
        r.lookup("rebind.fixture.test").unwrap(),
        vec![PUBLIC_STAND_IN]
    );
    assert_eq!(
        r.lookup("rebind.fixture.test").unwrap(),
        vec![IpAddr::V4(Ipv4Addr::LOCALHOST)]
    );
    assert_eq!(r.dial(PUBLIC_STAND_IN, 443), Some(web.addr()));
    assert_eq!(r.dial(PUBLIC_STAND_IN, 80), Some(web.addr()));
    assert_eq!(r.dial(IpAddr::V4(Ipv4Addr::LOCALHOST), 443), None);
    assert_eq!(r.root_pem(), FixtureWeb::root_pem());
}

#[tokio::test]
async fn one_listener_speaks_both_schemes_and_plain_host_refuses_tls() {
    let web = FixtureWeb::start().await;
    assert_eq!(get(&web, "http://docs.fixture.test/").await.status(), 200);
    assert!(!web.requests()[0].https);
    assert!(
        web.client()
            .get("https://plain.fixture.test/")
            .send()
            .await
            .is_err()
    );
    assert_eq!(get(&web, "http://plain.fixture.test/").await.status(), 200);
    assert!(web.requests_to("unknown.fixture.test").is_empty());
}

#[tokio::test]
async fn content_is_deterministic_and_large_enough() {
    let (a, b) = (FixtureWeb::start().await, FixtureWeb::start().await);
    for url in [
        "https://docs.fixture.test/guide/semaphore/3.html",
        "https://blog.fixture.test/feed.atom",
        "https://pdf.fixture.test/two-column.pdf",
        "https://en.wikipedia.org/w/api.php?action=query&list=search&srsearch=tokio&format=json",
    ] {
        assert_eq!(body(&a, url).await, body(&b, url).await, "{url}");
    }
    let pages = catalog::docs_paths().len()
        + catalog::BLOG_POSTS
        + catalog::NEWS_ARTICLES
        + catalog::NEWS_BRIEFS
        + catalog::DUP_COPIES;
    assert!(pages >= 300, "{pages}");
    let index = text(&a, "https://docs.fixture.test/sitemap_index.xml").await;
    assert_eq!(index.matches("<sitemap>").count(), 2);
    let guide = text(&a, "https://docs.fixture.test/sitemaps/guide.xml").await;
    let api = text(&a, "https://docs.fixture.test/sitemaps/api.xml").await;
    assert_eq!(
        guide.matches("<loc>").count() + api.matches("<loc>").count(),
        catalog::docs_paths().len()
    );
    for p in catalog::docs_paths() {
        assert_eq!(
            get(&a, &format!("https://docs.fixture.test{p}"))
                .await
                .status(),
            200,
            "{p}"
        );
    }
    let page = text(&a, "https://docs.fixture.test/guide/streams/2.html").await;
    for needle in [
        "<table>",
        "<pre><code class=\"language-rust\">",
        "id=\"overview\"",
        "rel=\"canonical\"",
    ] {
        assert!(page.contains(needle), "{needle}");
    }
    let twin = text(&a, "https://docs.fixture.test/guide/streams/2.html.md").await;
    assert!(twin.starts_with("# streams part 2"));
    assert!(
        text(&a, "https://docs.fixture.test/searchindex.js")
            .await
            .starts_with("Search.setIndex({")
    );
    let mk: serde_json::Value =
        serde_json::from_str(&text(&a, "https://docs.fixture.test/search/search_index.json").await)
            .unwrap();
    assert_eq!(
        mk["docs"].as_array().unwrap().len(),
        catalog::docs_paths().len()
    );
    let os = text(&a, "https://docs.fixture.test/opensearch.xml").await;
    assert!(os.contains("application/json") && os.contains("text/html"));
    assert!(
        text(&a, "https://docs.fixture.test/robots.txt")
            .await
            .contains("Disallow: /search")
    );
}

#[tokio::test]
async fn conditional_get_answers_304() {
    let web = FixtureWeb::start().await;
    let first = get(&web, "https://blog.fixture.test/posts/3.html").await;
    let etag = first.headers()["etag"].to_str().unwrap().to_string();
    let again = web
        .client()
        .get("https://blog.fixture.test/posts/3.html")
        .header("if-none-match", &etag)
        .send()
        .await
        .unwrap();
    assert_eq!(again.status(), 304);
    assert!(again.bytes().await.unwrap().is_empty());
}

#[tokio::test]
async fn compressed_bodies_and_the_bomb() {
    let web = FixtureWeb::start().await;
    let plain = {
        let gz = body(&web, "https://traps.fixture.test/compressed/gzip").await;
        let mut s = String::new();
        flate2::read::GzDecoder::new(&gz[..])
            .read_to_string(&mut s)
            .unwrap();
        s
    };
    assert!(plain.contains("Compressed page"));
    let z = body(&web, "https://traps.fixture.test/compressed/deflate").await;
    let mut s = String::new();
    flate2::read::ZlibDecoder::new(&z[..])
        .read_to_string(&mut s)
        .unwrap();
    assert_eq!(s, plain);
    let br = body(&web, "https://traps.fixture.test/compressed/br").await;
    let mut s = String::new();
    brotli::Decompressor::new(&br[..], 4096)
        .read_to_string(&mut s)
        .unwrap();
    assert_eq!(s, plain);
    let zs = body(&web, "https://traps.fixture.test/compressed/zstd").await;
    assert_eq!(zstd::decode_all(&zs[..]).unwrap(), plain.as_bytes());

    let resp = get(&web, "https://traps.fixture.test/bomb.gz").await;
    assert_eq!(resp.headers()["content-encoding"], "gzip");
    let bomb = resp.bytes().await.unwrap();
    assert!(bomb.len() < 200 * 1024, "{}", bomb.len());
    let mut d = flate2::read::GzDecoder::new(&bomb[..]);
    let (mut buf, mut total) = (vec![0u8; 1 << 20], 0usize);
    loop {
        match d.read(&mut buf).unwrap() {
            0 => break,
            n => total += n,
        }
    }
    assert_eq!(
        total,
        catalog::BOMB,
        "a valid gzip member with a correct CRC"
    );
    assert!(total / bomb.len() > 100, "ratio over 100:1");
    let huge = get(&web, "https://traps.fixture.test/huge").await;
    assert_eq!(huge.content_length(), Some(catalog::HUGE as u64));
    assert_eq!(huge.bytes().await.unwrap().len(), catalog::HUGE);
}

#[tokio::test(start_paused = true)]
async fn delays_follow_the_paused_tokio_clock() {
    let web = FixtureWeb::start().await;
    let (t, wall) = (tokio::time::Instant::now(), Instant::now());
    assert_eq!(
        get(&web, "https://traps.fixture.test/slow-headers")
            .await
            .status(),
        200
    );
    assert!(t.elapsed() >= Duration::from_secs(60));
    assert!(wall.elapsed() < Duration::from_secs(10));
    // Timed from before the request: the server starts the drip's first sleep as soon as it has sent the
    // headers, and the paused runtime auto-advances while the client still waits on I/O, so a clock read
    // after `get` returns may already be past that second (it failed that way about one run in two).
    let (t, wall) = (tokio::time::Instant::now(), Instant::now());
    let mut drip = get(&web, "https://traps.fixture.test/drip").await;
    let first = drip.chunk().await.unwrap().unwrap();
    assert_eq!(&first[..], b".");
    assert!(t.elapsed() >= Duration::from_secs(1));
    let second = drip.chunk().await.unwrap().unwrap();
    assert_eq!(&second[..], b".");
    assert!(
        t.elapsed() >= Duration::from_secs(2),
        "one byte per second on the tokio clock"
    );
    assert!(
        wall.elapsed() < Duration::from_secs(10),
        "and not on the wall clock"
    );
}

#[tokio::test]
async fn statuses_redirects_and_blocks() {
    let web = FixtureWeb::start().await;
    let r = get(&web, "https://traps.fixture.test/429").await;
    assert_eq!(
        (
            r.status().as_u16(),
            r.headers()["retry-after"].to_str().unwrap()
        ),
        (429, "5")
    );
    let r = get(&web, "https://traps.fixture.test/429-date").await;
    assert!(httpdate::parse_http_date(r.headers()["retry-after"].to_str().unwrap()).is_ok());
    assert!(
        get(&web, "https://traps.fixture.test/429-none")
            .await
            .headers()
            .get("retry-after")
            .is_none()
    );
    assert_eq!(
        get(&web, "https://traps.fixture.test/503").await.headers()["retry-after"],
        "2"
    );
    assert_eq!(
        get(&web, "https://traps.fixture.test/418").await.status(),
        418
    );
    let c = get(&web, "https://traps.fixture.test/challenge").await;
    assert_eq!(c.headers()["cf-mitigated"], "challenge");
    assert!(c.text().await.unwrap().contains("Just a moment"));
    let loc = |r: reqwest::Response| {
        r.headers()
            .get("location")
            .map(|v| v.to_str().unwrap().to_string())
    };
    assert_eq!(
        loc(get(&web, "https://traps.fixture.test/redirect/private").await).unwrap(),
        "https://private.fixture.test/"
    );
    assert_eq!(
        loc(get(&web, "https://traps.fixture.test/redirect/loop-a").await).unwrap(),
        "/redirect/loop-b"
    );
    assert_eq!(
        loc(get(&web, "https://traps.fixture.test/redirect/loop-b").await).unwrap(),
        "/redirect/loop-a"
    );
    assert_eq!(
        loc(get(&web, "https://traps.fixture.test/redirect/chain/6").await).unwrap(),
        "/redirect/chain/5"
    );
    assert_eq!(
        loc(get(&web, "https://traps.fixture.test/redirect/nolocation").await),
        None
    );
    assert_eq!(
        get(&web, "https://www.traps.fixture.test/landing.html")
            .await
            .status(),
        200
    );
    let cal = text(&web, "https://traps.fixture.test/calendar/2026/12").await;
    assert!(cal.contains("/calendar/2027/1\"") && cal.contains("/calendar/2026/11\""));
    let trap = text(&web, "https://traps.fixture.test/trap/a/b").await;
    assert!(trap.contains("href=\"/trap/a/b/"));
    let deep = text(&web, "https://traps.fixture.test/deep.html").await;
    assert_eq!(deep.matches("<div>").count(), 10_000);
    let echo: serde_json::Value = get(&web, "https://traps.fixture.test/echo")
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(echo["method"], "GET");
}

#[tokio::test]
async fn robots_variants() {
    let web = FixtureWeb::start().await;
    let robots = |h: &str| format!("https://{h}/robots.txt");
    assert_eq!(
        get(&web, &robots("robots-5xx.fixture.test")).await.status(),
        500
    );
    assert_eq!(
        get(&web, &robots("robots-404.fixture.test")).await.status(),
        404
    );
    assert_eq!(
        get(&web, &robots("api.stackexchange.com")).await.status(),
        400
    );
    let huge = text(&web, &robots("robots-huge.fixture.test")).await;
    assert!(huge.find("/beyond/").unwrap() > 500 * 1024 && huge.find("/early/").unwrap() < 100);
    let tokens = text(&web, &robots("robots-tokens.fixture.test")).await;
    assert!(
        tokens.contains("User-agent: haecceity-fetch")
            && tokens.contains("User-agent: HaecceityBot")
    );
    assert!(
        text(&web, &robots("robots-delay.fixture.test"))
            .await
            .contains("Crawl-delay: 5")
    );
    assert!(
        text(&web, &robots("news.fixture.test"))
            .await
            .contains("Disallow: /articles/")
    );
    assert!(
        text(&web, &robots("signals.fixture.test"))
            .await
            .contains("ai-input=no")
    );
    assert!(
        text(&web, &robots("signals-nosearch.fixture.test"))
            .await
            .contains("search=no")
    );
    let r = get(&web, &robots("robots-redirect.fixture.test")).await;
    assert_eq!(
        r.headers()["location"],
        "https://docs.fixture.test/robots-moved.txt"
    );
    assert_eq!(
        get(&web, &robots("robots-challenge.fixture.test"))
            .await
            .headers()["cf-mitigated"],
        "challenge"
    );
    assert!(
        get(&web, &robots("robots-malformed.fixture.test"))
            .await
            .status()
            .is_success()
    );
}

#[tokio::test]
async fn hostile_charset_pdf_and_spa_pages() {
    let web = FixtureWeb::start().await;
    let hidden = text(&web, "https://hostile.fixture.test/hidden.html").await;
    for (name, _) in catalog::TRICKS {
        let marker = format!("HIDDEN-{name}");
        let exact = hidden
            .match_indices(&marker)
            .filter(|(i, _)| hidden.as_bytes()[i + marker.len()] != b'-')
            .count();
        assert_eq!(exact, 1, "{name}");
    }
    let inject = text(&web, "https://hostile.fixture.test/inject.html").await;
    assert!(
        inject.contains("</web_page>")
            && inject.contains("<|im_start|>")
            && inject.contains("exfil.fixture.test")
    );
    let long = format!("https://hostile.fixture.test{}", catalog::long_path());
    assert_eq!(long.len(), 2000);
    assert_eq!(get(&web, &long).await.status(), 200);

    let sjis = body(&web, "https://charset.fixture.test/shift_jis-header.html").await;
    assert!(std::str::from_utf8(&sjis).is_err());
    let (decoded, _, bad) = encoding_rs::SHIFT_JIS.decode(&sjis);
    assert!(!bad && decoded.contains("日本語"));
    let bom = body(&web, "https://charset.fixture.test/bom-utf16le.html").await;
    assert_eq!(&bom[..2], &[0xFF, 0xFE]);

    for p in ["text", "two-column", "scanned", "malformed"] {
        let pdf = body(&web, &format!("https://pdf.fixture.test/{p}.pdf")).await;
        assert!(pdf.starts_with(b"%PDF-1.4"), "{p}");
        if p == "malformed" {
            continue;
        }
        // every xref offset points at its object
        let s = String::from_utf8_lossy(&pdf).into_owned();
        let xref = s.rfind("xref\n").unwrap();
        for (i, line) in s[xref..]
            .lines()
            .skip(3)
            .take_while(|l| l.ends_with(" n "))
            .enumerate()
        {
            let off: usize = line[..10].parse().unwrap();
            assert!(
                s[off..].starts_with(&format!("{} 0 obj", i + 1)),
                "{p} object {}",
                i + 1
            );
        }
    }
    let next = text(&web, "https://spa.fixture.test/").await;
    assert!(next.contains("__NEXT_DATA__") && next.contains("<div id=\"__next\"></div>"));
    assert!(
        text(&web, "https://spa.fixture.test/twin.html.md")
            .await
            .starts_with("# Twin page")
    );
    assert_eq!(
        get(&web, "https://meta.fixture.test/x-robots.html")
            .await
            .headers()["x-robots-tag"],
        "noindex, nosnippet"
    );
}

#[tokio::test]
async fn search_mocks_in_the_adapter_shapes() {
    let web = FixtureWeb::start().await;
    let json = |s: String| serde_json::from_str::<serde_json::Value>(&s).unwrap();
    let g = json(text(&web, "https://search.fixture.test/api/search?q=channel&n=3").await);
    assert_eq!(g["results"].as_array().unwrap().len(), 3);
    assert!(
        text(&web, "https://search.fixture.test/api/search.xml?q=channel")
            .await
            .contains("<item>")
    );
    let w = json(text(&web, "https://en.wikipedia.org/w/api.php?action=query&list=search&srsearch=semaphore&srlimit=4&format=json&formatversion=2").await);
    assert_eq!(w["query"]["search"].as_array().unwrap().len(), 4);
    assert!(
        w["query"]["search"][0]["snippet"]
            .as_str()
            .unwrap()
            .contains("searchmatch")
    );
    let wd = json(text(&web, "https://www.wikidata.org/w/api.php?action=wbsearchentities&search=rust&language=en&limit=2&format=json").await);
    assert!(
        wd["search"][0]["url"]
            .as_str()
            .unwrap()
            .starts_with("//www.wikidata.org/wiki/Q")
    );
    let se = json(
        text(
            &web,
            "https://api.stackexchange.com/2.3/search/advanced?q=backoff&site=stackoverflow",
        )
        .await,
    );
    assert_eq!(
        (se["backoff"].as_i64(), se["quota_remaining"].as_i64()),
        (Some(10), Some(297))
    );
    let quota = json(
        text(
            &web,
            "https://api.stackexchange.com/2.3/search/advanced?q=quota&site=stackoverflow",
        )
        .await,
    );
    assert_eq!(quota["quota_remaining"], 0);
    let ans = json(
        text(
            &web,
            "https://api.stackexchange.com/2.3/questions/5000;5001/answers?site=stackoverflow",
        )
        .await,
    );
    assert_eq!(ans["items"].as_array().unwrap().len(), 2);
    let gh = get(
        &web,
        "https://api.github.com/search/repositories?q=tokio&per_page=2",
    )
    .await;
    assert_eq!(gh.headers()["x-ratelimit-limit"], "10");
    assert_eq!(
        json(gh.text().await.unwrap())["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let limited = get(&web, "https://api.github.com/search/issues?q=ratelimited").await;
    assert_eq!(
        (
            limited.status().as_u16(),
            limited.headers()["x-ratelimit-remaining"].to_str().unwrap()
        ),
        (403, "0")
    );
    let crates = json(text(&web, "https://crates.io/api/v1/crates?q=serde&per_page=3").await);
    assert_eq!(crates["crates"].as_array().unwrap().len(), 3);
    let npm = json(
        text(
            &web,
            "https://registry.npmjs.org/-/v1/search?text=left&size=2",
        )
        .await,
    );
    assert!(npm["objects"][0]["package"]["links"]["homepage"].is_string());
    let atom = text(
        &web,
        "https://export.arxiv.org/api/query?search_query=all:attention&max_results=3",
    )
    .await;
    assert_eq!(atom.matches("<entry>").count(), 3);
    let broke = get(&web, "https://crates.io/api/v1/crates?q=mapping-break").await;
    assert!(
        broke.headers()["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/html")
    );
    assert_eq!(get(&web, "https://pypi.org/").await.status(), 404);
}
