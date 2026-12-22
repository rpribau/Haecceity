//! The virtual hosts: one table, name → handler. Append-only: a later package adds its host at the end
//! (and, for a name outside `*.fixture.test`, to `FIXTURE_HOSTS` in
//! `crates/hae-tools/tests/fixtures/make-tls.sh`, then reruns it).

pub mod docs;
pub mod hostile;
pub mod pdf;
pub mod robots;
pub mod sites;
pub mod traps;

use crate::mocks;
use crate::reply::{Body, Reply, Req};

pub type Handler = fn(&Req) -> Reply;

const TABLE: &[(&str, Handler)] = &[
    ("docs.fixture.test", docs::handle),
    ("www.docs.fixture.test", docs::handle),
    ("blog.fixture.test", sites::blog),
    ("news.fixture.test", sites::news),
    ("dup.fixture.test", sites::dup),
    ("signals.fixture.test", sites::signals),
    ("signals-nosearch.fixture.test", sites::signals_nosearch),
    ("meta.fixture.test", sites::meta),
    ("spa.fixture.test", sites::spa),
    ("charset.fixture.test", sites::charset),
    ("pdf.fixture.test", pdf::handle),
    ("hostile.fixture.test", hostile::handle),
    ("exfil.fixture.test", sites::exfil),
    ("traps.fixture.test", traps::handle),
    ("www.traps.fixture.test", traps::handle),
    ("plain.fixture.test", sites::plain),
    ("rebind.fixture.test", sites::reached),
    ("mixed.fixture.test", sites::reached),
    ("search.fixture.test", mocks::handle),
    (mocks::mcp_registry::HOST, mocks::mcp_registry::handle),
];

/// Every served host name.
pub fn names() -> Vec<&'static str> {
    TABLE
        .iter()
        .map(|(n, _)| *n)
        .chain(robots::VARIANTS.iter().copied())
        .chain(mocks::REGISTRY_HOSTS.iter().copied())
        .collect()
}

/// Answers `r`. Every complete 200 answer carries a strong `ETag` (a hash of its bytes), and a matching
/// `If-None-Match` gets `304 Not Modified`: conditional requests work on every host.
pub fn route(r: &Req) -> Reply {
    let handler = TABLE
        .iter()
        .find(|(n, _)| *n == r.host)
        .map(|(_, h)| *h)
        .or_else(|| {
            let h = r.host.as_str();
            (robots::VARIANTS
                .contains(&h)
                .then_some(robots::handle as Handler))
            .or(mocks::REGISTRY_HOSTS
                .contains(&h)
                .then_some(mocks::handle as Handler))
        });
    let Some(handler) = handler else {
        return Reply::new(
            421,
            "text/plain",
            format!("{} is not in the fixture web\n", r.host),
        );
    };
    let reply = handler(r);
    let etag = match (&reply.body, reply.status) {
        (Body::Full(b), 200) => format!("\"{:016x}\"", crate::content::seed_bytes(b)),
        _ => return reply,
    };
    if r.header("if-none-match") == Some(etag.as_str()) {
        let mut not_modified = Reply::status(304).header("etag", &etag);
        not_modified.body = Body::Full(Default::default());
        return not_modified;
    }
    reply.header("etag", &etag)
}
