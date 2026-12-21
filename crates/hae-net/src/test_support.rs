//! Test-only relaxations (S24): exists only with the `test-support` feature, enabled only from
//! dev-dependencies. Only `hae-fixture-web` constructs a [`FixtureResolver`] (§5.1, WE4).
//!
//! Contract for `Net::for_tests` (WE1): resolve a host with [`FixtureResolver::lookup`] instead of DNS and
//! run the SSRF checks on those addresses unchanged; then dial only what [`FixtureResolver::dial`] returns
//! for a checked address (never the address itself). Trust [`FixtureResolver::root_pem`] in addition to
//! the usual roots. Nothing leaves the machine: every fixture host is served on a loopback listener.

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The address an ordinary fixture host resolves to: outside every range `ssrf::private` refuses, so the
/// checks pass as for a real public host. Never dialled: [`FixtureResolver::dial`] maps it to loopback.
pub const PUBLIC_STAND_IN: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 32, 10));

/// Fixture host name → the addresses the engine's code sees, and where they are really served (§5.1).
#[derive(Debug, Clone)]
pub struct FixtureResolver {
    names: Arc<HashSet<String>>,
    https: SocketAddr,
    http: SocketAddr,
    root_pem: Arc<[u8]>,
    rebind_answers: Arc<AtomicUsize>,
}

impl FixtureResolver {
    /// `names`: the virtual hosts of the fixture web; `https`/`http`: its two loopback listeners;
    /// `root_pem`: the test root its certificate chains to.
    pub fn new(
        names: impl IntoIterator<Item = String>,
        https: SocketAddr,
        http: SocketAddr,
        root_pem: &[u8],
    ) -> Self {
        Self {
            names: Arc::new(names.into_iter().collect()),
            https,
            http,
            root_pem: root_pem.into(),
            rebind_answers: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// What `host` resolves to. Special names: `private.fixture.test` → 10.0.0.1;
    /// `v6mapped.fixture.test` → `::ffff:127.0.0.1`; `rebind.fixture.test` → the public stand-in on the
    /// first answer, 127.0.0.1 on every later one; `mixed.fixture.test` → the stand-in and 10.0.0.1;
    /// `empty.fixture.test` → no address. Any other name outside the fixture web is an error, so a typo
    /// can never reach the internet.
    pub fn lookup(&self, host: &str) -> Result<Vec<IpAddr>, String> {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
        Ok(match host.as_str() {
            "private.fixture.test" => vec![IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1))],
            "v6mapped.fixture.test" => vec![IpAddr::V6(Ipv4Addr::LOCALHOST.to_ipv6_mapped())],
            "rebind.fixture.test" => match self.rebind_answers.fetch_add(1, Ordering::SeqCst) {
                0 => vec![PUBLIC_STAND_IN],
                _ => vec![loopback],
            },
            "mixed.fixture.test" => vec![PUBLIC_STAND_IN, IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1))],
            "empty.fixture.test" => Vec::new(),
            h if self.names.contains(h) => vec![PUBLIC_STAND_IN],
            _ => return Err(format!("{host} is not in the fixture web")),
        })
    }

    /// The loopback listener that serves `ip:port` when `ip` came from [`lookup`](Self::lookup): the stand-in
    /// on 443 is the TLS listener, on 80 the plain one; anything else is unreachable (`None`: connection
    /// refused). A private answer is never mapped, so a check that lets it through fails loudly.
    pub fn dial(&self, ip: IpAddr, port: u16) -> Option<SocketAddr> {
        match (ip == PUBLIC_STAND_IN, port) {
            (true, 443) => Some(self.https),
            (true, 80) => Some(self.http),
            _ => None,
        }
    }

    /// The PEM of the test root the fixture certificate chains to.
    pub fn root_pem(&self) -> &[u8] {
        &self.root_pem
    }

    /// Every virtual host name (sorted).
    pub fn names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.names.iter().cloned().collect();
        v.sort();
        v
    }

    /// The two listeners, `(https, http)`.
    pub fn listeners(&self) -> (SocketAddr, SocketAddr) {
        (self.https, self.http)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolver() -> FixtureResolver {
        let a: SocketAddr = "127.0.0.1:4443".parse().unwrap();
        let b: SocketAddr = "127.0.0.1:4080".parse().unwrap();
        FixtureResolver::new(["docs.fixture.test".to_string()], a, b, b"pem")
    }

    #[test]
    fn answers_and_dials() {
        let r = resolver();
        assert_eq!(
            r.lookup("Docs.Fixture.Test.").unwrap(),
            vec![PUBLIC_STAND_IN]
        );
        assert!(
            r.lookup("doc.fixture.test")
                .unwrap_err()
                .contains("not in the fixture web")
        );
        assert!(r.lookup("example.com").is_err());
        assert_eq!(r.dial(PUBLIC_STAND_IN, 443).unwrap().port(), 4443);
        assert_eq!(r.dial(PUBLIC_STAND_IN, 80).unwrap().port(), 4080);
        assert_eq!(r.dial(PUBLIC_STAND_IN, 8080), None);
        let private = r.lookup("private.fixture.test").unwrap()[0];
        assert_eq!(r.dial(private, 443), None);
    }

    #[test]
    fn rebind_changes_on_the_second_answer() {
        let r = resolver();
        assert_eq!(
            r.lookup("rebind.fixture.test").unwrap(),
            vec![PUBLIC_STAND_IN]
        );
        let again = r.clone().lookup("rebind.fixture.test").unwrap();
        assert_eq!(again, vec![IpAddr::V4(Ipv4Addr::LOCALHOST)]);
    }
}
