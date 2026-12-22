//! The fixture web of the web engine tests (docs/design/WEB-ENGINE.md §5.1, package WE4).
//!
//! A few dozen virtual hosts (`*.fixture.test` and mocks of the registry hosts) on one loopback listener
//! that speaks TLS (certificate chained to the test root of `crates/hae-tools/tests/fixtures/`) or
//! plain HTTP, whichever the client opens with.
//! Every page is generated on request from its path, so the whole fixture starts in milliseconds and serves
//! the same bytes on every run. Delays use the tokio clock, so `tokio::time::pause` drives them.
//!
//! ```ignore
//! let web = hae_fixture_web::FixtureWeb::start().await;
//! let net = hae_net::Net::for_tests(cfg, web.resolver());
//! // ... use net on https://docs.fixture.test/ ...
//! assert!(web.requests_to("news.fixture.test").iter().all(|r| !r.path().starts_with("/articles/")));
//! ```
//!
//! Dev-only: `publish = false`, never a normal dependency (S24).

mod content;
mod hosts;
mod mocks;
mod reply;
mod server;

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

pub use hae_net::FixtureResolver;
pub use hae_net::test_support::PUBLIC_STAND_IN;
pub use server::Recorded;

/// Facts about the fixture content that tests assert against.
pub mod catalog {
    pub use crate::content::TOPICS;
    pub use crate::hosts::docs::{API_ITEMS, GUIDE_PAGES, all_paths as docs_paths};
    pub use crate::hosts::hostile::{INSTRUCTIONS, TRICKS, long_path};
    pub use crate::hosts::robots::VARIANTS as ROBOTS_VARIANTS;
    pub use crate::hosts::sites::{BLOG_POSTS, DUP_COPIES, NEWS_ARTICLES, NEWS_BRIEFS};
    pub use crate::hosts::traps::{BOMB, HUGE};
    pub use crate::mocks::REGISTRY_HOSTS;
    /// The MCP registry mock's host and the hostile text planted in `test.fixture/bidi` (MC1).
    pub use crate::mocks::mcp_registry::{
        HOST as MCP_REGISTRY_HOST, HOSTILE_TEXT as MCP_HOSTILE_TEXT,
    };
    /// The host that refuses TLS (plain `http` only).
    pub const PLAIN_ONLY: &str = crate::server::PLAIN_ONLY;
}

/// A running fixture web. Dropping it stops the listener and every open connection.
pub struct FixtureWeb {
    addr: SocketAddr,
    log: server::Log,
    resolver: FixtureResolver,
    _tasks: tokio::task::JoinSet<()>,
}

impl FixtureWeb {
    /// Binds the loopback listener on the current tokio runtime and starts serving.
    pub async fn start() -> FixtureWeb {
        let log = Arc::new(Mutex::new(Vec::new()));
        let (addr, tasks) = server::start(log.clone()).await;
        let names = Self::hosts().into_iter().map(str::to_string);
        let resolver = FixtureResolver::new(names, addr, addr, server::ROOT_PEM);
        FixtureWeb {
            addr,
            log,
            resolver,
            _tasks: tasks,
        }
    }

    /// The MCP registry mock alone (MC1), on its own loopback listener: every request is answered as
    /// `mcp-registry.fixture.test`, so `http://127.0.0.1:<port>` reaches it (for `mcp_catalog.url` in a real
    /// `hae serve` run). Its resolver is unused: a loopback base is dialled directly.
    pub async fn start_registry() -> FixtureWeb {
        let log = Arc::new(Mutex::new(Vec::new()));
        let (addr, tasks) = server::start_as(log.clone(), Some(mocks::mcp_registry::HOST)).await;
        let resolver = FixtureResolver::new(Vec::new(), addr, addr, server::ROOT_PEM);
        FixtureWeb {
            addr,
            log,
            resolver,
            _tasks: tasks,
        }
    }

    /// Every virtual host name served (the special resolver names of `FixtureResolver::lookup` aside).
    pub fn hosts() -> Vec<&'static str> {
        hosts::names()
    }

    /// The test resolver for `hae_net::Net::for_tests`.
    pub fn resolver(&self) -> FixtureResolver {
        self.resolver.clone()
    }

    /// The loopback listener (both schemes).
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The PEM of the test root.
    pub fn root_pem() -> &'static [u8] {
        server::ROOT_PEM
    }

    /// Every request received so far, in arrival order.
    pub fn requests(&self) -> Vec<Recorded> {
        self.log.lock().unwrap().clone()
    }

    /// The requests received for `host`.
    pub fn requests_to(&self, host: &str) -> Vec<Recorded> {
        self.requests()
            .into_iter()
            .filter(|r| r.host == host)
            .collect()
    }

    /// Forget the requests recorded so far.
    pub fn clear(&self) {
        self.log.lock().unwrap().clear();
    }

    /// A plain `reqwest` client that reaches every fixture host on its default port through the
    /// listener, trusts the test root, follows no redirect and decodes nothing. For tests that need the
    /// fixture without `hae-net` (and for this crate's self-tests).
    pub fn client(&self) -> reqwest::Client {
        let mut b = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .tls_certs_only([reqwest::Certificate::from_pem(server::ROOT_PEM).expect("root")]);
        for h in Self::hosts() {
            b = b.resolve(h, self.addr);
        }
        b.build().expect("client")
    }
}
