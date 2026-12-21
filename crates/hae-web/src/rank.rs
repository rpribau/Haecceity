//! Ranking (§3.10; WE7): reciprocal rank fusion of the sources' lists, BM25 over the passages read, the final
//! score, diversity, and the S5 drop. Pure functions: no network, no clock (`now` is passed in), same inputs give
//! the same output (ties go to the smaller URL).
//!
//! The engine (WE9) calls `source_weight` + `fuse` on the sources' answers, reads the best pages, then `rank` on
//! the pages read; `webfetch` with `query` orders one page's passages with `bm25`.

use std::collections::{HashMap, HashSet};

use url::Url;

use crate::{Class, DateTime, Passage, ResultItem, injection};

// Every constant of §3.10 in one table. Starting values; 0.3.1 tunes them (§8).
/// Reciprocal rank fusion constant.
pub const RRF_K: f64 = 60.0;
/// Weight of the class's first source, and of docs hosts in the `library` class.
pub const W_FIRST: f64 = 1.2;
pub const W_DEFAULT: f64 = 1.0;
/// Weight of `hn` outside the `recent` and `comparison` classes.
pub const W_HN_OFF_CLASS: f64 = 0.6;
pub const BM25_K1: f64 = 1.2;
pub const BM25_B: f64 = 0.75;
/// Term frequency weight of the heading path and of the page title (the passage text counts 1).
pub const HEADING_WEIGHT: f64 = 1.5;
pub const TITLE_WEIGHT: f64 = 1.2;
/// A passage holding an exact phrase or identifier of the query.
pub const EXACT_BOOST: f64 = 3.0;
/// `recent` class: freshness `0.5^(age_days / 14)`.
pub const FRESH_HALF_LIFE_DAYS: f64 = 14.0;
/// `recent` class: freshness of a page with no date (neither fresh nor stale).
pub const UNDATED_FRESHNESS: f64 = 0.5;
/// Prior of a primary source (the registry page, the official docs host, the repository).
pub const PRIOR_PRIMARY: f64 = 1.2;
pub const PRIOR_DEFAULT: f64 = 1.0;
/// Final score: `FINAL_BM25 × bm25/max + FINAL_FUSED × fused/max + FINAL_PRIOR × prior × freshness`.
pub const FINAL_BM25: f64 = 0.6;
pub const FINAL_FUSED: f64 = 0.25;
pub const FINAL_PRIOR: f64 = 0.15;
pub const PASSAGES_PER_PAGE: usize = 2;
pub const PAGES_PER_HOST: usize = 2;
/// Passages whose SimHash differs in at most this many bits collapse into the better one.
pub const SIMHASH_COLLAPSE: u32 = 3;
pub const MAX_RESULTS: usize = 8;

/// `w(s, class)` of the fusion.
pub fn source_weight(class: Class, source: &str, first: bool, docs_host: bool) -> f64 {
    if first || (docs_host && class == Class::Library) {
        W_FIRST
    } else if source == "hn" && !matches!(class, Class::Recent | Class::Comparison) {
        W_HN_OFF_CLASS
    } else {
        W_DEFAULT
    }
}

/// One source's answer, best first.
#[derive(Debug, Clone)]
pub struct SourceList {
    /// Registry id.
    pub source: String,
    /// From `source_weight`.
    pub weight: f64,
    pub urls: Vec<Url>,
}

/// One URL after fusion.
#[derive(Debug, Clone, PartialEq)]
pub struct Fused {
    /// As the first source (in list order) gave it.
    pub url: Url,
    pub score: f64,
    /// Registry ids that returned it, in list order.
    pub sources: Vec<String>,
}

/// The key duplicates merge on: host, non-default port, path without trailing `/`, query; scheme and fragment
/// ignored (`http://a/x/` and `https://a/x#y` are one page).
pub fn canonical_key(url: &Url) -> String {
    format!(
        "{}|{}|{}|{}",
        url.host_str().unwrap_or(""),
        url.port().map(|p| p.to_string()).unwrap_or_default(),
        url.path().trim_end_matches('/'),
        url.query().unwrap_or("")
    )
}

/// Reciprocal rank fusion: `score(u) = Σ_s w(s) / (RRF_K + rank_s(u))`, rank 1-based; a source counts a URL once,
/// at its best rank. Best first; ties go to the smaller URL.
pub fn fuse(lists: &[SourceList]) -> Vec<Fused> {
    let mut out: Vec<Fused> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for list in lists {
        let mut seen = HashSet::new();
        for (i, url) in list.urls.iter().enumerate() {
            let key = canonical_key(url);
            if !seen.insert(key.clone()) {
                continue;
            }
            let s = list.weight / (RRF_K + (i + 1) as f64);
            match at.get(&key) {
                Some(&j) => {
                    out[j].score += s;
                    if !out[j].sources.contains(&list.source) {
                        out[j].sources.push(list.source.clone());
                    }
                }
                None => {
                    at.insert(key, out.len());
                    out.push(Fused {
                        url: url.clone(),
                        score: s,
                        sources: vec![list.source.clone()],
                    });
                }
            }
        }
    }
    out.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.url.as_str().cmp(b.url.as_str()))
    });
    out
}

const STOP: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "but", "by", "can", "do", "does", "for", "from",
    "how", "i", "if", "in", "into", "is", "it", "its", "my", "no", "not", "of", "on", "or", "so",
    "such", "that", "the", "their", "then", "there", "these", "they", "this", "to", "was", "what",
    "when", "where", "which", "who", "why", "will", "with", "you", "your",
];

/// Light English suffix stemming: one suffix rule, then a final `e` off, so `permits`/`permit` and
/// `acquire`/`acquires`/`acquired`/`acquiring` meet.
fn stem(w: &str) -> String {
    let n = w.chars().count();
    let s = if n > 4 && w.ends_with("ies") {
        format!("{}y", &w[..w.len() - 3])
    } else if n > 5 && w.ends_with("ing") {
        w[..w.len() - 3].to_string()
    } else if n > 4 && (w.ends_with("ed") || w.ends_with("sses")) {
        w[..w.len() - 2].to_string()
    } else if n > 3
        && w.ends_with('s')
        && !w.ends_with("ss")
        && !w.ends_with("us")
        && !w.ends_with("is")
    {
        w[..w.len() - 1].to_string()
    } else {
        w.to_string()
    };
    match s.strip_suffix('e') {
        Some(t) if s.chars().count() > 4 => t.to_string(),
        _ => s,
    }
}

/// Lowercase words (letters and digits; `_`, `::` and `.` separate), stop words out, stemmed.
pub fn terms(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .filter(|w| !STOP.contains(&w.as_str()))
        .map(|w| stem(&w))
        .collect()
}

/// The query's exact phrases (`"…"`) and identifiers (`a::b`, `snake_case`, `Type.method`, `camelCase`, `f()`),
/// lowercased: a passage holding one gets `EXACT_BOOST`.
pub fn exact_needles(query: &str) -> Vec<String> {
    let mut out: Vec<String> = query
        .split('"')
        .skip(1)
        .step_by(2)
        .map(|p| p.trim().to_lowercase())
        .filter(|p| !p.is_empty())
        .collect();
    for raw in query.split_whitespace() {
        let w = raw.trim_matches(|c: char| !(c.is_alphanumeric() || c == '_'));
        let chars: Vec<char> = w.chars().collect();
        let inner_dot = chars
            .windows(3)
            .any(|t| t[0].is_alphanumeric() && t[1] == '.' && t[2].is_alphanumeric());
        let camel = chars.first().is_some_and(|c| c.is_lowercase())
            && chars.iter().skip(1).any(|c| c.is_uppercase());
        let ident = w.contains("::") || w.contains('_') || inner_dot || camel || raw.contains("()");
        if ident && chars.len() >= 4 {
            out.push(w.to_lowercase());
        }
    }
    out.sort();
    out.dedup();
    out
}

/// One passage as BM25 sees it.
#[derive(Debug, Clone, Copy)]
pub struct Doc<'a> {
    pub text: &'a str,
    pub heading: &'a str,
    pub title: &'a str,
}

/// BM25 of each doc for `query` over the corpus `docs` (k1 1.2, b 0.75; tf = text + 1.5 × heading + 1.2 × title;
/// idf = ln(1 + (N - n + 0.5) / (n + 0.5)); length = text terms), times `EXACT_BOOST` when the doc's text or
/// heading holds an exact needle of the query.
pub fn bm25(query: &str, docs: &[Doc<'_>]) -> Vec<f64> {
    let mut q = terms(query);
    q.sort();
    q.dedup();
    let needles = exact_needles(query);
    let parsed: Vec<[Vec<String>; 3]> = docs
        .iter()
        .map(|d| [terms(d.text), terms(d.heading), terms(d.title)])
        .collect();
    let n = docs.len() as f64;
    let avg = (parsed.iter().map(|p| p[0].len()).sum::<usize>() as f64 / n.max(1.0)).max(1.0);
    let idf: Vec<f64> = q
        .iter()
        .map(|t| {
            let df = parsed
                .iter()
                .filter(|p| p.iter().any(|f| f.contains(t)))
                .count() as f64;
            (1.0 + (n - df + 0.5) / (df + 0.5)).ln()
        })
        .collect();
    docs.iter()
        .zip(&parsed)
        .map(|(d, [text, head, title])| {
            let len = text.len() as f64;
            let norm = BM25_K1 * (1.0 - BM25_B + BM25_B * len / avg);
            let score: f64 = q
                .iter()
                .zip(&idf)
                .map(|(t, idf)| {
                    let count = |f: &Vec<String>| f.iter().filter(|x| *x == t).count() as f64;
                    let tf =
                        count(text) + HEADING_WEIGHT * count(head) + TITLE_WEIGHT * count(title);
                    idf * tf * (BM25_K1 + 1.0) / (tf + norm)
                })
                .sum();
            let hay = format!("{}\n{}", d.text, d.heading).to_lowercase();
            if needles.iter().any(|n| hay.contains(n.as_str())) {
                score * EXACT_BOOST
            } else {
                score
            }
        })
        .collect()
}

/// One page read for a search.
#[derive(Debug, Clone)]
pub struct Candidate {
    /// `passages` = every passage of the page (or the source's own snippet); `rank` keeps the best.
    pub item: ResultItem,
    /// From `fuse`.
    pub fused: f64,
    /// A primary source: the registry page, the official docs host, the repository.
    pub primary: bool,
}

/// `recent` class only: `0.5^(age_days / 14)` from the page's date; future dates count as now.
pub fn freshness(class: Class, date: Option<DateTime>, now: DateTime) -> f64 {
    if class != Class::Recent {
        return 1.0;
    }
    match date {
        Some(d) => {
            let days = ((now - d).num_seconds().max(0) as f64) / 86_400.0;
            0.5f64.powf(days / FRESH_HALF_LIFE_DAYS)
        }
        None => UNDATED_FRESHNESS,
    }
}

fn s5(p: &Passage) -> bool {
    injection::marker(&p.text).is_some() || injection::marker(&p.heading_path).is_some()
}

/// The cited results, best first, at most `max_results` (≤ 8): each page's best `PASSAGES_PER_PAGE` passages by
/// the final score, at most `PAGES_PER_HOST` pages per host, near-duplicate passages collapsed, pages ordered by
/// their best passage. A passage with an S5 marker never ranks; the first such passage of a page is kept **after**
/// its ranked passages as evidence, so `SearchResult::render` shows the marker line (it never shows the text).
pub fn rank(
    query: &str,
    class: Class,
    now: DateTime,
    candidates: Vec<Candidate>,
    max_results: usize,
) -> Vec<ResultItem> {
    let flagged: Vec<Vec<bool>> = candidates
        .iter()
        .map(|c| c.item.passages.iter().map(s5).collect())
        .collect();
    let mut index: Vec<(usize, usize)> = Vec::new();
    let mut docs: Vec<Doc<'_>> = Vec::new();
    for (ci, c) in candidates.iter().enumerate() {
        for (pi, p) in c.item.passages.iter().enumerate() {
            if !flagged[ci][pi] {
                index.push((ci, pi));
                docs.push(Doc {
                    text: &p.text,
                    heading: &p.heading_path,
                    title: &c.item.title,
                });
            }
        }
    }
    let raw = bm25(query, &docs);
    let max_bm25 = raw.iter().copied().fold(0.0, f64::max);
    let max_fused = candidates.iter().map(|c| c.fused).fold(0.0, f64::max);
    let base: Vec<f64> = candidates
        .iter()
        .map(|c| {
            let fused = if max_fused > 0.0 {
                c.fused / max_fused
            } else {
                0.0
            };
            let prior = if c.primary {
                PRIOR_PRIMARY
            } else {
                PRIOR_DEFAULT
            };
            FINAL_FUSED * fused + FINAL_PRIOR * prior * freshness(class, c.item.date, now)
        })
        .collect();
    // per page: (final score, passage index), best first
    let mut scored: Vec<Vec<(f64, usize)>> = vec![Vec::new(); candidates.len()];
    for ((ci, pi), b) in index.into_iter().zip(raw) {
        let norm = if max_bm25 > 0.0 { b / max_bm25 } else { 0.0 };
        scored[ci].push((FINAL_BM25 * norm + base[ci], pi));
    }
    for s in &mut scored {
        s.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    }
    let mut order: Vec<usize> = (0..candidates.len()).collect();
    let page_score = |ci: usize| scored[ci].first().map_or(base[ci], |s| s.0);
    order.sort_by(|&a, &b| {
        page_score(b).total_cmp(&page_score(a)).then_with(|| {
            candidates[a]
                .item
                .url
                .as_str()
                .cmp(candidates[b].item.url.as_str())
        })
    });

    let limit = max_results.clamp(1, MAX_RESULTS);
    let mut kept_hashes: Vec<u64> = Vec::new();
    let mut per_host: HashMap<String, usize> = HashMap::new();
    let mut out = Vec::new();
    for ci in order {
        if out.len() == limit {
            break;
        }
        let c = &candidates[ci];
        let host = c.item.url.host_str().unwrap_or("").to_ascii_lowercase();
        if per_host.get(&host).copied().unwrap_or(0) >= PAGES_PER_HOST {
            continue;
        }
        let mut passages = Vec::new();
        for &(_, pi) in &scored[ci] {
            if passages.len() == PASSAGES_PER_PAGE {
                break;
            }
            let p = &c.item.passages[pi];
            let h = crate::extract::simhash(&p.text);
            if kept_hashes
                .iter()
                .any(|k| (k ^ h).count_ones() <= SIMHASH_COLLAPSE)
            {
                continue;
            }
            kept_hashes.push(h);
            passages.push(p.clone());
        }
        // every passage of this page repeats a better page's: a mirror, not a result
        if passages.is_empty() && !scored[ci].is_empty() {
            continue;
        }
        if let Some(pi) = flagged[ci].iter().position(|f| *f) {
            passages.push(c.item.passages[pi].clone());
        }
        *per_host.entry(host).or_default() += 1;
        out.push(ResultItem {
            passages,
            ..c.item.clone()
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stems() {
        for (w, s) in [
            ("permits", "permit"),
            ("acquiring", "acquir"),
            ("acquires", "acquir"),
            ("acquired", "acquir"),
            ("acquire", "acquir"),
            ("libraries", "library"),
            ("classes", "class"),
            ("status", "status"),
            ("bus", "bus"),
            ("used", "used"),
        ] {
            assert_eq!(stem(w), s, "{w}");
        }
    }

    #[test]
    fn needles() {
        assert_eq!(
            exact_needles(
                r#"tokio::sync acquire_many "exact phrase" Vec.push useState f() plain e.g"#
            ),
            [
                "acquire_many",
                "exact phrase",
                "tokio::sync",
                "usestate",
                "vec.push"
            ]
        );
    }
}
