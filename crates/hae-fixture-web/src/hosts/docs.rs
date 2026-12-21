//! `docs.fixture.test`: a documentation site. 10 topics × 14 guide pages + 30 API pages, each with
//! anchored headings, a table and a code block; `robots.txt` with `Sitemap:` naming a sitemap index of two
//! sitemaps; an OpenSearch description (JSON template allowed, HTML template disallowed by robots);
//! `llms.txt` and `.md` twins; a Sphinx `searchindex.js` and a MkDocs `search/search_index.json`.

use serde_json::json;

use crate::content::{Rng, TOPICS, date, esc, paragraphs, seed};
use crate::reply::{Reply, Req, page};

const HOST: &str = "https://docs.fixture.test";
pub const GUIDE_PAGES: usize = 14;
pub const API_ITEMS: &[&str] = &[
    "Semaphore",
    "Mutex",
    "RwLock",
    "Notify",
    "Barrier",
    "OnceCell",
    "Sender",
    "Receiver",
    "Interval",
    "Sleep",
    "Timeout",
    "JoinSet",
    "JoinHandle",
    "TcpStream",
    "TcpListener",
    "UdpSocket",
    "File",
    "BufReader",
    "BufWriter",
    "Lines",
    "Runtime",
    "Builder",
    "Handle",
    "LocalSet",
    "Instant",
    "Duration",
    "Watch",
    "Broadcast",
    "Oneshot",
    "Permit",
];

/// `/search` (the HTML results page) is disallowed; `/searchindex.js` and `/search/search_index.json` (the
/// client-side indexes discovery reads) are not: `$` ends the first rule, `?` covers the queries.
const ROBOTS: &str = "User-agent: *\nDisallow: /search$\nDisallow: /search?\nAllow: /\n\nSitemap: https://docs.fixture.test/sitemap_index.xml\n";

pub fn handle(r: &Req) -> Reply {
    let p = r.path.as_str();
    match p {
        "/robots.txt" => Reply::text(ROBOTS),
        "/robots-moved.txt" => Reply::text("User-agent: *\nDisallow: /moved/\n"),
        "/" | "/index.html" => Reply::html(home()),
        "/sitemap_index.xml" => Reply::xml("application/xml", sitemap_index()),
        "/sitemaps/guide.xml" => Reply::xml("application/xml", sitemap(guide_urls())),
        "/sitemaps/api.xml" => Reply::xml("application/xml", sitemap(api_urls())),
        "/opensearch.xml" => Reply::xml("application/opensearchdescription+xml", OPENSEARCH),
        "/llms.txt" => Reply::new(200, "text/markdown; charset=utf-8", llms()),
        "/searchindex.js" => Reply::new(200, "application/javascript", sphinx_index()),
        "/search/search_index.json" => Reply::json(&mkdocs_index()),
        "/api/search.json" => Reply::json(&search(&r.param("q").unwrap_or_default())),
        "/search" => Reply::html(search_html(&r.param("q").unwrap_or_default())),
        _ => match p.strip_suffix(".md") {
            Some(html) => doc_page(html).map_or_else(Reply::not_found, |(t, body)| {
                Reply::new(
                    200,
                    "text/markdown; charset=utf-8",
                    markdown_twin(&t, &body),
                )
            }),
            None => doc_page(p).map_or_else(Reply::not_found, |(t, body)| {
                Reply::html(page(
                    &t,
                    &format!("<link rel=\"canonical\" href=\"{HOST}{p}\">\n"),
                    &body,
                ))
            }),
        },
    }
}

fn guide_urls() -> Vec<(String, String)> {
    let mut v = Vec::new();
    for (t, topic) in TOPICS.iter().enumerate() {
        v.push((format!("/guide/{topic}/"), date(t as u32)));
        for n in 1..=GUIDE_PAGES {
            v.push((
                format!("/guide/{topic}/{n}.html"),
                date((t * GUIDE_PAGES + n) as u32),
            ));
        }
    }
    v
}

fn api_urls() -> Vec<(String, String)> {
    API_ITEMS
        .iter()
        .enumerate()
        .map(|(i, item)| {
            (
                format!("/api/{}.html", item.to_ascii_lowercase()),
                date(200 + i as u32),
            )
        })
        .collect()
}

/// All page paths of the site (what the sitemaps list).
pub fn all_paths() -> Vec<String> {
    guide_urls()
        .into_iter()
        .chain(api_urls())
        .map(|(p, _)| p)
        .collect()
}

fn sitemap_index() -> String {
    let entries: String = ["guide", "api"]
        .iter()
        .map(|s| format!("<sitemap><loc>{HOST}/sitemaps/{s}.xml</loc><lastmod>2026-06-01</lastmod></sitemap>\n"))
        .collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<sitemapindex xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n{entries}</sitemapindex>\n"
    )
}

fn sitemap(urls: Vec<(String, String)>) -> String {
    let entries: String = urls
        .iter()
        .map(|(p, d)| format!("<url><loc>{HOST}{p}</loc><lastmod>{d}</lastmod></url>\n"))
        .collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n{entries}</urlset>\n"
    )
}

const OPENSEARCH: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<OpenSearchDescription xmlns="http://a9.com/-/spec/opensearch/1.1/">
  <ShortName>Fixture docs</ShortName>
  <Description>Search the fixture documentation</Description>
  <Url type="application/json" template="https://docs.fixture.test/api/search.json?q={searchTerms}"/>
  <Url type="text/html" template="https://docs.fixture.test/search?q={searchTerms}"/>
</OpenSearchDescription>
"#;

fn home() -> String {
    let topics: String = TOPICS
        .iter()
        .map(|t| format!("<li><a href=\"/guide/{t}/\">{t}</a></li>\n"))
        .collect();
    let api: String = API_ITEMS
        .iter()
        .map(|i| {
            format!(
                "<li><a href=\"/api/{}.html\">{i}</a></li>\n",
                i.to_ascii_lowercase()
            )
        })
        .collect();
    page(
        "Fixture docs",
        "<link rel=\"search\" type=\"application/opensearchdescription+xml\" title=\"Fixture docs\" href=\"/opensearch.xml\">\n",
        &format!(
            "<main>\n<h1>Fixture documentation</h1>\n<h2 id=\"guide\">Guide</h2>\n<ul>\n{topics}</ul>\n<h2 id=\"api\">API</h2>\n<ul>\n{api}</ul>\n</main>"
        ),
    )
}

/// Title and `<body>` markup of a documentation page, or `None` when the path is not one.
fn doc_page(path: &str) -> Option<(String, String)> {
    let rest = path
        .strip_prefix("/guide/")
        .map(|r| ("guide", r))
        .or(path.strip_prefix("/api/").map(|r| ("api", r)))?;
    let mut rng = Rng::new(seed(path));
    match rest {
        ("guide", r) => {
            let (topic, file) = r.split_once('/')?;
            TOPICS.contains(&topic).then_some(())?;
            if file.is_empty() || file == "index.html" {
                let list: String = (1..=GUIDE_PAGES)
                    .map(|n| {
                        format!(
                            "<li><a href=\"/guide/{topic}/{n}.html\">{topic} part {n}</a></li>\n"
                        )
                    })
                    .collect();
                let body = format!(
                    "<main>\n<h1>The {topic} guide</h1>\n{}<ul>\n{list}</ul>\n</main>",
                    paragraphs(&mut rng, 1)
                );
                return Some((format!("{topic} guide"), body));
            }
            let n: usize = file.strip_suffix(".html")?.parse().ok()?;
            (1..=GUIDE_PAGES).contains(&n).then_some(())?;
            let title = format!("{topic} part {n}: {} and {}", rng.word(), rng.word());
            let prev = if n > 1 {
                format!("<a href=\"/guide/{topic}/{}.html\">previous</a> ", n - 1)
            } else {
                String::new()
            };
            let next = if n < GUIDE_PAGES {
                format!("<a href=\"/guide/{topic}/{}.html\">next</a>", n + 1)
            } else {
                String::new()
            };
            Some((
                title.clone(),
                article(
                    &title,
                    topic,
                    &mut rng,
                    &format!("<nav>{prev}{next} <a href=\"/guide/{topic}/\">up</a></nav>"),
                ),
            ))
        }
        (_, r) => {
            let name = r.strip_suffix(".html")?;
            let item = API_ITEMS.iter().find(|i| i.eq_ignore_ascii_case(name))?;
            let title = format!("Struct {item}");
            Some((
                title.clone(),
                article(&title, item, &mut rng, "<nav><a href=\"/\">home</a></nav>"),
            ))
        }
    }
}

fn article(title: &str, subject: &str, rng: &mut Rng, nav: &str) -> String {
    let rows: String = (0..4)
        .map(|i| {
            format!(
                "<tr><td><code>{}_{i}</code></td><td>{}</td><td>{}</td></tr>\n",
                rng.word(),
                rng.below(100),
                rng.word()
            )
        })
        .collect();
    let code = format!(
        "let {a} = {s}::new({n});\nlet {b} = {a}.{v}().await?;\nassert!({b}.is_ready());",
        a = rng.word(),
        b = rng.word(),
        s = subject.replace(' ', "_"),
        n = rng.below(64),
        v = rng.word()
    );
    format!(
        "<header><a href=\"/\">Fixture docs</a></header>\n{nav}\n<main>\n<article>\n<h1 id=\"top\">{t}</h1>\n{p1}<h2 id=\"overview\">Overview</h2>\n{p2}<h2 id=\"options\">Options</h2>\n<table>\n<thead><tr><th>Name</th><th>Default</th><th>Meaning</th></tr></thead>\n<tbody>\n{rows}</tbody>\n</table>\n<h2 id=\"example\">Example</h2>\n<pre><code class=\"language-rust\">{code}</code></pre>\n<h3 id=\"notes\">Notes</h3>\n{p3}<p>Inline: <code>{subject}</code> {w}.</p>\n</article>\n</main>\n<footer>Fixture footer: synthetic text for tests.</footer>",
        t = esc(title),
        p1 = paragraphs(rng, 1),
        p2 = paragraphs(rng, 2),
        code = esc(&code),
        p3 = paragraphs(rng, 1),
        w = rng.sentence(),
    )
}

fn markdown_twin(title: &str, body: &str) -> String {
    let text: String = body
        .split('<')
        .map(|s| s.split_once('>').map_or(s, |(_, t)| t))
        .collect();
    format!(
        "# {title}\n\n{}\n",
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    )
}

fn llms() -> String {
    let topics: String = TOPICS
        .iter()
        .map(|t| format!("- [{t}]({HOST}/guide/{t}/index.html.md): the {t} guide\n"))
        .collect();
    format!(
        "# Fixture docs\n\n> Synthetic documentation for the web engine tests.\n\n## Guide\n\n{topics}"
    )
}

fn titles() -> Vec<(String, String)> {
    all_paths()
        .into_iter()
        .filter_map(|p| doc_page(&p).map(|(t, _)| (p, t)))
        .collect()
}

fn sphinx_index() -> String {
    let docs = titles();
    let mut terms = serde_json::Map::new();
    for (i, (_, t)) in docs.iter().enumerate() {
        for w in t
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.len() > 2)
        {
            let e = terms.entry(w.to_lowercase()).or_insert_with(|| json!([]));
            e.as_array_mut().unwrap().push(json!(i));
        }
    }
    let v = json!({
        "docnames": docs.iter().map(|(p, _)| p.trim_start_matches('/').trim_end_matches(".html")).collect::<Vec<_>>(),
        "filenames": docs.iter().map(|(p, _)| p.trim_start_matches('/')).collect::<Vec<_>>(),
        "titles": docs.iter().map(|(_, t)| t).collect::<Vec<_>>(),
        "terms": terms,
        "titleterms": {},
    });
    format!("Search.setIndex({v})")
}

fn mkdocs_index() -> serde_json::Value {
    let docs: Vec<_> = titles()
        .into_iter()
        .map(|(p, t)| json!({"location": p.trim_start_matches('/'), "title": t, "text": Rng::new(seed(&p)).paragraph(2)}))
        .collect();
    json!({"config": {"lang": ["en"], "separator": "[\\s\\-]+"}, "docs": docs})
}

fn search(q: &str) -> serde_json::Value {
    let q = q.to_lowercase();
    let hits: Vec<_> = titles()
        .into_iter()
        .filter(|(p, t)| !q.is_empty() && q.split_whitespace().any(|w| t.to_lowercase().contains(w) || p.contains(w)))
        .take(10)
        .map(|(p, t)| json!({"title": t, "url": format!("{HOST}{p}"), "snippet": Rng::new(seed(&p)).sentence()}))
        .collect();
    json!({"query": q, "results": hits})
}

fn search_html(q: &str) -> String {
    let items: String = search(q)["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| {
            format!(
                "<li><a href=\"{}\">{}</a></li>\n",
                h["url"].as_str().unwrap(),
                esc(h["title"].as_str().unwrap())
            )
        })
        .collect();
    page(
        "Search",
        "",
        &format!(
            "<main><h1>Results for {}</h1><ul>\n{items}</ul></main>",
            esc(q)
        ),
    )
}
