//! URL checks and SSRF (WEB-ENGINE.md §3.1, S10). Fail closed: anything not known to be a public
//! address or name is refused.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use url::{Host, Url};

use crate::Lists;

/// Why a URL is not fetched. Each variant maps to one refusal line of §1.1.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("only https and http URLs are fetched ({0})")]
    Scheme(String),
    #[error("a URL with a user name or password is never sent")]
    Userinfo,
    #[error("a URL without a host")]
    NoHost,
    #[error("port {0} is not allowed (only 80 and 443, or a host:port in allow_domains)")]
    Port(u16),
    #[error("{0} is a local or reserved name")]
    Reserved(String),
    #[error("{0} is a private or local address")]
    Private(String),
    #[error("{0} is on your deny list")]
    Denied(String),
    #[error("{0} is not on the allow list")]
    NotAllowed(String),
    #[error("no network: {0} is unreachable (DNS or connect failed)")]
    Unresolved(String),
    #[error("method {0} is only sent for a registry source that declares it")]
    Method(String),
    #[error("not a text page ({0})")]
    ContentType(String),
}

/// True for every address a fetch must never reach: the IANA special-purpose ranges of §3.1 \[A13\],
/// with IPv4 embedded in IPv6 (mapped, compatible, NAT64, 6to4) checked as its IPv4.
pub fn private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => private_v4(v4),
        IpAddr::V6(v6) => private_v6(v6),
    }
}

fn private_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    a == 0                                        // 0.0.0.0/8
        || a == 10                                // 10/8
        || (a == 100 && (64..128).contains(&b))   // 100.64/10 CGNAT
        || a == 127                               // 127/8
        || (a == 169 && b == 254)                 // 169.254/16
        || (a == 172 && (16..32).contains(&b))    // 172.16/12
        || (a == 192 && b == 0 && c == 0)         // 192.0.0/24
        || (a == 192 && b == 0 && c == 2)         // 192.0.2/24
        || (a == 192 && b == 88 && c == 99)       // 192.88.99/24 (6to4 relay)
        || (a == 192 && b == 168)                 // 192.168/16
        || (a == 198 && (18..20).contains(&b))    // 198.18/15
        || (a == 198 && b == 51 && c == 100)      // 198.51.100/24
        || (a == 203 && b == 0 && c == 113)       // 203.0.113/24
        || a >= 224 // 224/4 multicast, 240/4 reserved, 255.255.255.255
}

fn private_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    let embedded = |hi: u16, lo: u16| {
        private_v4(Ipv4Addr::new(
            (hi >> 8) as u8,
            hi as u8,
            (lo >> 8) as u8,
            lo as u8,
        ))
    };
    if s[..5] == [0; 5] && (s[5] == 0 || s[5] == 0xffff) {
        // ::/128, ::1, ::/96 IPv4-compatible and ::ffff:0:0/96 mapped: checked as the IPv4
        // (:: and ::1 land in 0.0.0.0/8).
        return embedded(s[6], s[7]);
    }
    if s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
        return embedded(s[6], s[7]); // 64:ff9b::/96 NAT64
    }
    if s[0] == 0x2002 {
        return embedded(s[1], s[2]); // 2002::/16 6to4
    }
    (s[0] == 0x64 && s[1] == 0xff9b && s[2] == 1)  // 64:ff9b:1::/48 local NAT64: refused whole
        || (s[0] == 0x100 && s[1..4] == [0; 3])    // 100::/64 discard
        || (s[0] == 0x2001 && s[1] < 0x200)        // 2001::/23 IETF protocol assignments: Teredo 2001::/32, 2001:10::/28, 2001:20::/28
        || (s[0] == 0x2001 && s[1] == 0xdb8)       // 2001:db8::/32 documentation
        || (s[0] & 0xfe00) == 0xfc00               // fc00::/7 unique local
        || (s[0] & 0xffc0) == 0xfe80               // fe80::/10 link-local
        || (s[0] & 0xffc0) == 0xfec0               // fec0::/10 deprecated site-local
        || (s[0] & 0xff00) == 0xff00 // ff00::/8 multicast
}

/// Names that never leave the machine or name nothing public (§3.1 "Hosts").
fn reserved_name(host: &str, allow_fixture: bool) -> bool {
    let h = host.trim_end_matches('.');
    if allow_fixture && (h == "fixture.test" || h.ends_with(".fixture.test")) {
        return false;
    }
    const SUFFIXES: &[&str] = &[
        "localhost",
        "local",
        "internal",
        "home.arpa",
        "test",
        "invalid",
        "example",
        "onion",
        "localdomain",
        "lan",
    ];
    !h.contains('.')
        || SUFFIXES
            .iter()
            .any(|s| h == *s || h.ends_with(&format!(".{s}")))
}

/// Scheme, userinfo, host name or literal, port and the domain lists. No DNS here.
pub fn check_url(url: &Url, lists: &Lists) -> Result<(), Refusal> {
    check_url_with(url, lists, false)
}

pub(crate) fn check_url_with(url: &Url, lists: &Lists, allow_fixture: bool) -> Result<(), Refusal> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err(Refusal::Scheme(url.scheme().to_owned()));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Refusal::Userinfo);
    }
    let host = match url.host() {
        None => return Err(Refusal::NoHost),
        Some(Host::Ipv4(ip)) => {
            if private(IpAddr::V4(ip)) {
                return Err(Refusal::Private(ip.to_string()));
            }
            ip.to_string()
        }
        Some(Host::Ipv6(ip)) => {
            if private(IpAddr::V6(ip)) {
                return Err(Refusal::Private(format!("[{ip}]")));
            }
            format!("[{ip}]")
        }
        Some(Host::Domain(d)) => {
            let d = d.trim_end_matches('.').to_ascii_lowercase();
            if reserved_name(&d, allow_fixture) {
                return Err(Refusal::Reserved(d));
            }
            d
        }
    };
    if lists.deny.matches(&host, None) {
        return Err(Refusal::Denied(host));
    }
    if !lists.allow.0.is_empty() && !lists.allow.matches(&host, None) {
        return Err(Refusal::NotAllowed(host));
    }
    if let Some(port) = url.port()
        && !matches!(port, 80 | 443)
        && !lists.allow.matches(&host, Some(port))
    {
        return Err(Refusal::Port(port));
    }
    Ok(())
}

/// The fixture web's DNS (feature `test-support` only; `None` in every real build): `lookup` answers what DNS
/// would, the answer is checked by `private()` unchanged, and only `dial`'s mapping of a checked address is
/// connected to (WE4's contract in `test_support.rs`). No address rule is relaxed for tests.
type Lookup = dyn Fn(&str) -> Result<Vec<IpAddr>, String> + Send + Sync;

#[derive(Clone)]
pub(crate) struct TestDns {
    pub(crate) lookup: Arc<Lookup>,
    pub(crate) dial: Arc<dyn Fn(IpAddr, u16) -> Option<SocketAddr> + Send + Sync>,
    pub(crate) root_pem: Vec<u8>,
}

/// Resolve once and check **every** address; an empty answer or any private address refuses the
/// whole host (no mixed answers, no rebinding: the caller connects only to what is returned).
pub(crate) async fn resolve_checked(
    url: &Url,
    test: Option<&TestDns>,
) -> Result<Vec<IpAddr>, Refusal> {
    let port = url.port_or_known_default().ok_or(Refusal::NoHost)?;
    let host = url.host().ok_or(Refusal::NoHost)?;
    let name = match &host {
        Host::Ipv4(ip) => return literal(IpAddr::V4(*ip)),
        Host::Ipv6(ip) => return literal(IpAddr::V6(*ip)),
        Host::Domain(d) => d.trim_end_matches('.').to_owned(),
    };
    let addrs: Vec<IpAddr> = match test {
        Some(t) => (t.lookup)(&name).unwrap_or_default(),
        None => match tokio::time::timeout(
            Duration::from_secs(10),
            tokio::net::lookup_host((name.as_str(), port)),
        )
        .await
        {
            Ok(Ok(it)) => it.map(|a| a.ip()).collect(),
            _ => Vec::new(),
        },
    };
    if addrs.is_empty() {
        return Err(Refusal::Unresolved(name));
    }
    if let Some(ip) = addrs.iter().find(|ip| private(**ip)) {
        return Err(Refusal::Private(format!("{name} ({ip})")));
    }
    Ok(addrs)
}

fn literal(ip: IpAddr) -> Result<Vec<IpAddr>, Refusal> {
    if private(ip) {
        return Err(Refusal::Private(ip.to_string()));
    }
    Ok(vec![ip])
}

/// A client that connects only to the checked `ips` on `port` for `url`'s host, sends `ua`, follows no
/// redirect, keeps no cookies, sends no `Referer` and ignores proxy environment variables (a proxy would
/// resolve the name itself and undo the check).
pub(crate) fn client_for(
    url: &Url,
    ips: &[IpAddr],
    port: u16,
    ua: &str,
    test: Option<&TestDns>,
) -> Result<reqwest::Client, Refusal> {
    let host = url.host_str().unwrap_or_default().to_owned();
    let addrs: Vec<SocketAddr> = match test {
        None => ips.iter().map(|ip| SocketAddr::new(*ip, port)).collect(),
        Some(t) => ips.iter().filter_map(|ip| (t.dial)(*ip, port)).collect(),
    };
    if addrs.is_empty() {
        return Err(Refusal::Unresolved(host));
    }
    let mut builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .referer(false)
        .no_proxy()
        .connect_timeout(Duration::from_secs(10))
        .user_agent(ua);
    match url.host() {
        Some(Host::Domain(d)) => builder = builder.resolve_to_addrs(d, &addrs),
        // A literal is pinned by itself; under the fixture it is never dialled unless `dial` maps it.
        _ if test.is_some() => builder = builder.resolve_to_addrs(&host, &addrs),
        _ => {}
    }
    if let Some(t) = test
        && !t.root_pem.is_empty()
        && let Ok(certs) = reqwest::Certificate::from_pem_bundle(&t.root_pem)
    {
        builder = builder.tls_certs_merge(certs);
    }
    hae_provider::build_client(builder).map_err(|_| Refusal::Unresolved(host))
}

/// A client pinned to the checked addresses of `url`'s host, sending `ua`.
pub async fn pinned_client(url: &Url, ua: &str) -> Result<reqwest::Client, Refusal> {
    let ips = resolve_checked(url, None).await?;
    let port = url.port_or_known_default().ok_or(Refusal::NoHost)?;
    client_for(url, &ips, port, ua, None)
}
