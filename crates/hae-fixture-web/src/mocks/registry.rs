//! Mocks of the registry hosts WE4 left as plain pages (WE5): each answers its search endpoint in the shape the
//! design recorded from a live answer (§3.7.2), with deterministic hits built from the query. `None` = not a mock
//! path here (the caller's fallback answers `robots.txt` and synthetic pages).
//!
//! Exact lookups (`/pypi/<name>/json`, `/api/formula/<name>.json`, `/rfc/rfc<n>.json`) answer 404 for the name
//! `missing` and HTML for `mapping-break`. `search.fixture.test/v1/search` is a `hae-search` server.

use serde_json::{Value, json};

use super::{broken, hits, q};
use crate::content::{Rng, esc, seed};
use crate::reply::{Reply, Req};

pub fn handle(r: &Req) -> Option<Reply> {
    let p = r.path.as_str();
    Some(match (r.host.as_str(), p) {
        ("developer.mozilla.org", "/en-US/search-index.json") => mdn(),
        ("pypi.org", "/robots.txt") => Reply::text(
            "User-agent: *\nDisallow: /simple/\nDisallow: /pypi/*/json\nDisallow: /pypi/*/*/json\nAllow: /\n",
        ),
        ("pypi.org", _) if p.starts_with("/pypi/") && p.ends_with("/json") => {
            let name = p[6..p.len() - 5].trim_end_matches('/');
            exact(name, || {
                json!({"info": {"name": name, "package_url": format!("https://pypi.org/project/{name}/"), "summary": format!("{name}: {}", Rng::new(seed(name)).sentence()), "version": "1.2.3", "home_page": "", "project_urls": {"Documentation": format!("https://docs.fixture.test/{name}/"), "Source": format!("https://github.com/fixture/{name}")}}, "releases": {}})
            })
        }
        ("rubygems.org", "/api/v1/search.json") => Reply::json(&Value::Array(
            hits(&q(r, "query"), None)
                .iter()
                .map(|h| json!({"name": h.slug, "project_uri": format!("https://rubygems.org/gems/{}", h.slug), "info": h.snippet, "version": "3.0.0"}))
                .collect(),
        )),
        ("azuresearch-usnc.nuget.org", "/query") => {
            let hs = hits(&q(r, "q"), r.param("take"));
            Reply::json(&json!({"totalHits": hs.len(), "data": hs.iter().map(|h| json!({"id": h.title.replace(' ', "."), "version": "8.0.0", "description": h.snippet})).collect::<Vec<_>>()}))
        }
        ("packagist.org", "/search.json") => {
            let hs = hits(&q(r, "q"), r.param("per_page"));
            Reply::json(&json!({"results": hs.iter().map(|h| json!({"name": format!("fixture/{}", h.slug), "url": format!("https://packagist.org/packages/fixture/{}", h.slug), "description": h.snippet, "downloads": 10})).collect::<Vec<_>>(), "total": hs.len()}))
        }
        ("hex.pm", "/api/packages") => Reply::json(&Value::Array(
            hits(&q(r, "search"), None)
                .iter()
                .map(|h| json!({"name": h.slug, "html_url": format!("https://hex.pm/packages/{}", h.slug), "docs_html_url": format!("https://hexdocs.pm/{}/", h.slug), "meta": {"description": h.snippet}, "updated_at": format!("{}T00:00:00.000000Z", h.date)}))
                .collect(),
        ))
        .header("x-ratelimit-limit", "100")
        .header("x-ratelimit-remaining", "99"),
        ("pub.dev", "/api/search") => {
            let hs = hits(&q(r, "q"), None);
            Reply::json(&json!({"packages": hs.iter().map(|h| json!({"package": h.slug.replace('-', "_")})).collect::<Vec<_>>()}))
        }
        ("hub.docker.com", "/v2/search/repositories/") => {
            let hs = hits(&q(r, "query"), r.param("page_size"));
            Reply::json(&json!({"count": hs.len(), "results": hs.iter().enumerate().map(|(i, h)| json!({"repo_name": if i == 0 { h.slug.clone() } else { format!("fixture/{}", h.slug) }, "short_description": h.snippet, "is_official": i == 0, "star_count": 7})).collect::<Vec<_>>()}))
        }
        ("formulae.brew.sh", _) if p.starts_with("/api/formula/") && p.ends_with(".json") => {
            let name = &p[13..p.len() - 5];
            exact(name, || {
                json!({"name": name, "full_name": name, "desc": format!("{name}: {}", Rng::new(seed(name)).sentence()), "homepage": format!("https://docs.fixture.test/{name}/"), "versions": {"stable": "2.0"}})
            })
        }
        ("huggingface.co", "/api/models") => Reply::json(&Value::Array(
            hits(&q(r, "search"), r.param("limit"))
                .iter()
                .map(|h| json!({"id": format!("fixture/{}", h.slug), "pipeline_tag": "text-generation", "createdAt": format!("{}T00:00:00.000Z", h.date), "downloads": 5}))
                .collect(),
        )),
        ("services.nvd.nist.gov", "/rest/json/cves/2.0") => nvd(r),
        ("api.osv.dev", "/v1/query") if r.method == "POST" => Reply::json(&json!({"vulns": [
            {"id": "GHSA-fixt-ure0-0001", "summary": "Fixture advisory: unchecked input in the parser", "published": "2026-02-01T00:00:00Z", "modified": "2026-02-02T00:00:00Z"},
            {"id": "RUSTSEC-2026-0001", "summary": "Fixture advisory: use after free", "published": "2026-03-01T00:00:00Z"}
        ]})),
        ("hn.algolia.com", "/api/v1/search" | "/api/v1/search_by_date") => {
            let hs = hits(&q(r, "query"), r.param("hitsPerPage"));
            let by_date = p.ends_with("by_date");
            Reply::json(&json!({"hits": hs.iter().enumerate().map(|(i, h)| json!({"objectID": (40_000_000 + i).to_string(), "title": if by_date { format!("{} (new)", h.title) } else { h.title.clone() }, "url": if i % 2 == 0 { Value::from(format!("https://blog.fixture.test/{}", h.slug)) } else { Value::Null }, "created_at": format!("{}T10:00:00.000Z", h.date), "points": 50})).collect::<Vec<_>>(), "nbHits": hs.len()}))
        }
        ("api.crossref.org", "/works") => {
            let hs = hits(&q(r, "query"), r.param("rows"));
            Reply::json(&json!({"status": "ok", "message-type": "work-list", "message": {"items": hs.iter().enumerate().map(|(i, h)| json!({"DOI": format!("10.5555/fixture.{i}"), "title": [h.title], "URL": format!("https://doi.org/10.5555/fixture.{i}"), "issued": {"date-parts": [[2025, i + 1, 3]]}, "author": [{"given": "Ada", "family": "Fixture"}]})).collect::<Vec<_>>()}}))
        }
        ("api.openalex.org", "/works") => {
            let hs = hits(&q(r, "search"), r.param("per_page"));
            Reply::json(&json!({"meta": {"count": hs.len()}, "results": hs.iter().enumerate().map(|(i, h)| {
                let mut inv = serde_json::Map::new();
                for (pos, w) in h.snippet.split_whitespace().enumerate() {
                    inv.entry(w.to_string()).or_insert_with(|| json!([])).as_array_mut().unwrap().push(json!(pos));
                }
                json!({"id": format!("https://openalex.org/W{}", 100 + i), "doi": if i == 0 { Value::Null } else { Value::from(format!("https://doi.org/10.5555/oa.{i}")) }, "title": h.title, "publication_date": h.date, "abstract_inverted_index": inv})
            }).collect::<Vec<_>>()}))
        }
        ("www.ebi.ac.uk", "/europepmc/webservices/rest/search") => {
            let hs = hits(&q(r, "query"), r.param("pageSize"));
            Reply::json(&json!({"hitCount": hs.len(), "resultList": {"result": hs.iter().enumerate().map(|(i, h)| json!({"id": (38_000_000 + i).to_string(), "source": "MED", "title": h.title, "authorString": "Fixture A, Example B.", "firstPublicationDate": h.date})).collect::<Vec<_>>()}}))
        }
        ("archive.org", "/advancedsearch.php") => {
            let hs = hits(&q(r, "q"), r.param("rows"));
            Reply::json(&json!({"responseHeader": {"status": 0}, "response": {"numFound": hs.len(), "start": 0, "docs": hs.iter().map(|h| json!({"identifier": h.slug, "title": h.title})).collect::<Vec<_>>()}}))
        }
        ("archive.org", "/wayback/available") => {
            let u = q(r, "url");
            if u.contains("never-archived") {
                Reply::json(&json!({"url": u, "archived_snapshots": {}}))
            } else {
                Reply::json(&json!({"url": u, "archived_snapshots": {"closest": {"status": "200", "available": true, "url": format!("http://web.archive.org/web/20250101000000/{u}"), "timestamp": "20250101000000"}}}))
            }
        }
        ("datatracker.ietf.org", "/api/v1/doc/document/") => {
            let hs = hits(&q(r, "title__icontains"), r.param("limit"));
            Reply::json(&json!({"meta": {"total_count": hs.len()}, "objects": hs.iter().enumerate().map(|(i, h)| json!({"name": format!("rfc{}", 9000 + i), "title": h.title, "abstract": h.snippet, "time": format!("{}T00:00:00", h.date)})).collect::<Vec<_>>()}))
        }
        ("www.rfc-editor.org", _) if p.starts_with("/rfc/rfc") && p.ends_with(".json") => {
            let num = &p[8..p.len() - 5];
            if !num.bytes().all(|b| b.is_ascii_digit()) {
                return Some(Reply::not_found());
            }
            exact(if num == "9999" { "missing" } else { num }, || {
                json!({"doc_id": format!("RFC{num}"), "title": format!("Fixture Protocol {num}"), "abstract": format!("This document specifies fixture protocol {num}. {}", Rng::new(seed(num)).sentence()), "pub_date": "May 2024", "status": "PROPOSED STANDARD"})
            })
        }
        ("www.gov.uk", "/api/search.json") => {
            let hs = hits(&q(r, "q"), r.param("count"));
            Reply::json(&json!({"total": hs.len(), "results": hs.iter().map(|h| json!({"title": h.title, "link": format!("/guidance/{}", h.slug), "description": h.snippet, "public_timestamp": format!("{}T09:00:00.000+00:00", h.date)})).collect::<Vec<_>>()}))
        }
        ("search.fixture.test", "/v1/search") => {
            if r.header("authorization").is_none() {
                return Some(Reply::new(401, "application/json", json!({"error": "key required"}).to_string()));
            }
            let hs = hits(&q(r, "q"), r.param("n"));
            Reply::json(&json!({"query": q(r, "q"), "results": hs.iter().map(|h| json!({"url": format!("https://docs.fixture.test/guide/{}", h.slug), "title": h.title, "host": "docs.fixture.test", "date": h.date, "fetched": h.date, "source": "local-index", "licence": null, "passages": [{"text": h.snippet, "anchor": null}]})).collect::<Vec<_>>()}))
        }
        _ => return None,
    })
}

/// An exact lookup: 404 for `missing`, HTML for `mapping-break`, else the JSON.
fn exact(name: &str, v: impl FnOnce() -> Value) -> Reply {
    match name {
        "missing" => Reply::new(
            404,
            "application/json",
            json!({"message": "Not Found"}).to_string(),
        ),
        "mapping-break" => broken(),
        _ => Reply::json(&v()),
    }
}

/// MDN's `search-index.json`: an array of `{title, url}`.
fn mdn() -> Reply {
    let entries: Vec<Value> = [
        ("Fetch API", "/en-US/docs/Web/API/Fetch_API"),
        (
            "fetch() global function",
            "/en-US/docs/Web/API/Window/fetch",
        ),
        (
            "Using the Fetch API",
            "/en-US/docs/Web/API/Fetch_API/Using_Fetch",
        ),
        (
            "Array.prototype.map()",
            "/en-US/docs/Web/JavaScript/Reference/Global_Objects/Array/map",
        ),
        (
            "Promise",
            "/en-US/docs/Web/JavaScript/Reference/Global_Objects/Promise",
        ),
        ("CSS grid layout", "/en-US/docs/Web/CSS/CSS_grid_layout"),
        (
            "<dialog>: The Dialog element",
            "/en-US/docs/Web/HTML/Element/dialog",
        ),
        ("WebSocket", "/en-US/docs/Web/API/WebSocket"),
    ]
    .iter()
    .map(|(t, u)| json!({"title": t, "url": u}))
    .collect();
    Reply::json(&Value::Array(entries))
}

/// NVD CVE API 2.0: `cveId` (exact) or `keywordSearch`.
fn nvd(r: &Req) -> Reply {
    let vuln = |id: &str, d: &str, desc: &str| json!({"cve": {"id": id, "published": format!("{d}T15:15:00.000"), "lastModified": format!("{d}T15:15:00.000"), "vulnStatus": "Analyzed", "descriptions": [{"lang": "en", "value": desc}]}});
    let vulns: Vec<Value> = match r.param("cveId") {
        Some(id) => vec![vuln(
            &id,
            "2024-03-29",
            &format!("{id}: fixture description of a backdoor in a compression library."),
        )],
        None => hits(&q(r, "keywordSearch"), r.param("resultsPerPage"))
            .iter()
            .enumerate()
            .map(|(i, h)| {
                vuln(
                    &format!("CVE-2026-{:04}", 1000 + i),
                    &h.date,
                    &esc(&h.snippet),
                )
            })
            .collect(),
    };
    Reply::json(
        &json!({"resultsPerPage": vulns.len(), "startIndex": 0, "totalResults": vulns.len(), "format": "NVD_CVE", "version": "2.0", "vulnerabilities": vulns}),
    )
}
