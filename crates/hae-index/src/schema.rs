//! The tantivy schema (§3.11) and the `Page` ↔ document mapping.

use chrono::TimeZone;
use hae_web::{DateTime, Kind, Page, PageSignals};
use tantivy::TantivyDocument;
use tantivy::schema::{
    DateOptions, DateTimePrecision, FAST, Field, INDEXED, IndexRecordOption, NumericOptions,
    STORED, STRING, Schema, TextFieldIndexing, TextOptions, Value,
};
use url::Url;

use crate::{dedup, tokenizer};

#[derive(Clone, Copy)]
pub struct Fields {
    /// Matching keys (`dedup::key` of the canonical URL, then of the fetched URL); the first is the primary key.
    pub key: Field,
    pub url: Field,
    pub canonical: Field,
    pub host: Field,
    pub title: Field,
    pub headings: Field,
    pub body: Field,
    pub lang: Field,
    pub kind: Field,
    pub published: Field,
    pub fetched: Field,
    pub last_hit: Field,
    pub simhash: Field,
    /// `dedup::bands` of `simhash`, for near-duplicate candidates.
    pub band: Field,
    pub source: Field,
    pub links: Field,
    /// Bit 0: `nosnippet` (the body was not kept).
    pub flags: Field,
}

pub fn build() -> (Schema, Fields) {
    let mut b = Schema::builder();
    let text = |stored: bool| {
        let o = TextOptions::default().set_indexing_options(
            TextFieldIndexing::default()
                .set_tokenizer(tokenizer::NAME)
                .set_index_option(IndexRecordOption::WithFreqsAndPositions),
        );
        if stored { o.set_stored() } else { o }
    };
    let date = || {
        DateOptions::from(INDEXED)
            .set_stored()
            .set_fast()
            .set_precision(DateTimePrecision::Seconds)
    };
    let f = Fields {
        key: b.add_text_field("key", STRING | STORED),
        url: b.add_text_field("url", STORED),
        canonical: b.add_text_field("canonical", STORED),
        host: b.add_text_field("host", STRING | STORED | FAST),
        title: b.add_text_field("title", text(true)),
        headings: b.add_text_field("headings", text(true)),
        body: b.add_text_field("body", text(true)),
        lang: b.add_text_field("lang", STRING | STORED),
        kind: b.add_text_field("kind", STRING | STORED),
        published: b.add_date_field("published", date()),
        fetched: b.add_date_field("fetched", date()),
        last_hit: b.add_date_field("last_hit", date()),
        simhash: b.add_u64_field("simhash", NumericOptions::default().set_stored().set_fast()),
        band: b.add_u64_field("band", INDEXED),
        source: b.add_text_field("source", STRING | STORED),
        links: b.add_text_field("links", STORED),
        flags: b.add_u64_field("flags", STORED),
    };
    (b.build(), f)
}

pub fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Docs => "docs",
        Kind::Qa => "qa",
        Kind::Paper => "paper",
        Kind::News => "news",
        Kind::Wiki => "wiki",
        Kind::Code => "code",
        Kind::Other => "other",
    }
}

fn kind_from(s: &str) -> Kind {
    [
        Kind::Docs,
        Kind::Qa,
        Kind::Paper,
        Kind::News,
        Kind::Wiki,
        Kind::Code,
    ]
    .into_iter()
    .find(|k| kind_name(*k) == s)
    .unwrap_or(Kind::Other)
}

pub fn to_tantivy(t: DateTime) -> tantivy::DateTime {
    tantivy::DateTime::from_timestamp_secs(t.timestamp())
}

pub fn from_tantivy(t: tantivy::DateTime) -> DateTime {
    chrono::Utc
        .timestamp_opt(t.into_timestamp_secs(), 0)
        .single()
        .unwrap_or_default()
}

/// The keys a page is stored under (primary first, no repeats).
/// The canonical counts only on the fetched URL's own host (T45-011; extraction already drops any other).
pub fn keys(page: &Page) -> Vec<String> {
    let primary = if hae_web::same_host(&page.canonical, &page.url) {
        &page.canonical
    } else {
        &page.url
    };
    let mut k = vec![dedup::key(primary)];
    let fetched = dedup::key(&page.url);
    if fetched != k[0] {
        k.push(fetched);
    }
    k
}

/// `page` must already be cut to the body limit; `title_only` drops headings, body and links (`nosnippet`).
pub fn to_doc(f: &Fields, page: &Page, title_only: bool, last_hit: DateTime) -> TantivyDocument {
    let mut d = TantivyDocument::default();
    for k in keys(page) {
        d.add_text(f.key, k);
    }
    d.add_text(f.url, page.url.as_str());
    d.add_text(f.canonical, page.canonical.as_str());
    d.add_text(f.host, dedup::fold_host(page.url.host_str().unwrap_or("")));
    d.add_text(f.title, &page.title);
    if !title_only {
        d.add_text(f.headings, page.headings.join("\n"));
        d.add_text(f.body, &page.markdown);
        for l in &page.links {
            d.add_text(f.links, l.as_str());
        }
    }
    if let Some(l) = &page.lang {
        d.add_text(f.lang, l);
    }
    d.add_text(f.kind, kind_name(page.kind));
    if let Some(p) = page.published {
        d.add_date(f.published, to_tantivy(p));
    }
    d.add_date(f.fetched, to_tantivy(page.fetched));
    d.add_date(f.last_hit, to_tantivy(last_hit));
    d.add_u64(f.simhash, page.simhash);
    if page.simhash != 0 {
        for b in dedup::bands(page.simhash) {
            d.add_u64(f.band, b);
        }
    }
    d.add_text(f.source, &page.source);
    d.add_u64(f.flags, u64::from(title_only));
    d
}

pub struct Stored {
    pub page: Page,
    pub key: String,
    pub last_hit: DateTime,
    pub title_only: bool,
}

pub fn from_doc(f: &Fields, d: &TantivyDocument) -> Option<Stored> {
    let s = |field: Field| {
        d.get_first(field)
            .and_then(|v| v.as_str())
            .map(str::to_string)
    };
    let date = |field: Field| {
        d.get_first(field)
            .and_then(|v| v.as_datetime())
            .map(from_tantivy)
    };
    let url = Url::parse(&s(f.url)?).ok()?;
    let title_only = d.get_first(f.flags).and_then(|v| v.as_u64()).unwrap_or(0) & 1 == 1;
    let headings = s(f.headings).unwrap_or_default();
    let page = Page {
        canonical: s(f.canonical)
            .and_then(|c| Url::parse(&c).ok())
            .unwrap_or_else(|| url.clone()),
        url,
        title: s(f.title).unwrap_or_default(),
        lang: s(f.lang),
        kind: kind_from(&s(f.kind).unwrap_or_default()),
        published: date(f.published),
        fetched: date(f.fetched).unwrap_or_default(),
        headings: if headings.is_empty() {
            Vec::new()
        } else {
            headings.split('\n').map(str::to_string).collect()
        },
        markdown: s(f.body).unwrap_or_default(),
        links: d
            .get_all(f.links)
            .filter_map(|v| v.as_str().and_then(|l| Url::parse(l).ok()))
            .collect(),
        signals: PageSignals {
            nosnippet: title_only,
            ..PageSignals::default()
        },
        source: s(f.source).unwrap_or_default(),
        simhash: d.get_first(f.simhash).and_then(|v| v.as_u64()).unwrap_or(0),
    };
    Some(Stored {
        key: s(f.key)?,
        last_hit: date(f.last_hit).unwrap_or(page.fetched),
        title_only,
        page,
    })
}
