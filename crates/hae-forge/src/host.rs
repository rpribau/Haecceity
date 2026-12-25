//! The forge host rule (docs/design/V0.3.1.md §3.3, GT0): per configured host, what Haecceity will
//! connect to, and one client per host that connects only there.
//!
//! - `forge.<host>.allow_private` (honoured for `kind: "gitea"` only, D6) lets the host be a reserved
//!   name, resolve to the private classes of [`hae_net::ssrf::lan`] and use any port;
//!   `forge.<host>.ca_file` adds an authority's root for that host's client only.
//! - Every forge host, public ones included, is resolved before a connection, **every** address must be
//!   allowed, and the client is pinned to those addresses (T48-017). With a proxy variable set, a host
//!   without the opt-in goes through the proxy as in 0.3.0, after its name was still resolved and checked
//!   (a private answer refuses; no answer lets the proxy resolve).
//! - A refusal is one sentence that says what to do.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::net::IpAddr;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use hae_net::ssrf::{self, HostPolicy, Refusal};
use sha2::{Digest, Sha256};
use url::Url;

use crate::{CACHE_DIR, ForgeError, auth};

/// The largest `ca_file` read (\[A8\]).
pub const CA_FILE_MAX: u64 = 1 << 20;
/// A host's pinned client is rebuilt (so re-resolved and re-checked) after this long.
pub const CLIENT_TTL: Duration = Duration::from_secs(60);
/// The marker in `<data_dir>/forge-cache/<host>/` written when an opted-in host caches an answer.
pub const LAN_MARKER: &str = "lan";
const UA: &str = concat!("hae/", env!("CARGO_PKG_VERSION"));

/// What one configured host may be. `github`: the host is a GitHub's (its refusals say GitHub
/// Enterprise on a private network is not supported instead of naming the opt-in).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostRule {
    pub host: String,
    pub policy: HostPolicy,
    pub github: bool,
}

/// The rule of `forge.<host>`: `lan` only when `allow_private` and `kind` is gitea (else a
/// `tracing::warn!` once and the key has no effect); `roots_pem` from `ca_file` (unreadable, not PEM or
/// holding a key: `Failed`, naming the path, never its content).
pub fn rule(host: &str, config: Option<&hae_config::ForgeConfig>) -> Result<HostRule, ForgeError> {
    let host = host.to_ascii_lowercase();
    let github = match config.and_then(|c| c.kind.as_deref()) {
        Some(k) => k.eq_ignore_ascii_case("github"),
        None => host == "github.com",
    };
    let roots_pem = match config.and_then(|c| c.ca_file.as_deref()) {
        Some(path) => read_ca_file(Path::new(path))?,
        None => Vec::new(),
    };
    let lan = lan_of(&host, config);
    Ok(HostRule {
        host,
        policy: HostPolicy { lan, roots_pem },
        github,
    })
}

/// The rule of a GitHub endpoint's host (API or OAuth): no config, never `lan`, no extra root.
pub(crate) fn github_rule(host: &str) -> HostRule {
    HostRule {
        host: host.to_ascii_lowercase(),
        policy: HostPolicy::default(),
        github: true,
    }
}

/// [`github_rule`] of the host (with its port) of `base`, a URL.
pub(crate) fn github_rule_of(base: &str) -> HostRule {
    github_rule(&Url::parse(base).map_or_else(|_| base.to_owned(), |u| authority(&u)))
}

fn lan_of(host: &str, config: Option<&hae_config::ForgeConfig>) -> bool {
    let Some(c) = config.filter(|c| c.allow_private) else {
        return false;
    };
    let gitea = c
        .kind
        .as_deref()
        .is_some_and(|k| k.eq_ignore_ascii_case("gitea"));
    if !gitea {
        static WARNED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
        let first = WARNED
            .get_or_init(Mutex::default)
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(host.to_owned());
        if first {
            tracing::warn!(
                host = %auth::shown(host),
                "forge allow_private has no effect: it is honoured for kind \"gitea\" only"
            );
        }
    }
    gitea
}

/// `ca_file` (\[A8\]): a regular file (not a link, not a directory) of at most [`CA_FILE_MAX`] bytes
/// holding at least one PEM `CERTIFICATE` block and no `PRIVATE KEY` block.
fn read_ca_file(path: &Path) -> Result<Vec<u8>, ForgeError> {
    let name = auth::shown(&path.display().to_string());
    let refuse = |why: &str| ForgeError::Failed(format!("forge ca_file {name}: {why}"));
    let meta = std::fs::symlink_metadata(path).map_err(|_| refuse("cannot be read"))?;
    if !meta.file_type().is_file() {
        return Err(refuse(
            "is not a regular file (a link or a directory is not used)",
        ));
    }
    let file = std::fs::File::open(path).map_err(|_| refuse("cannot be read"))?;
    // Judged on the opened file, so a swap after the check above is caught too.
    let opened = file.metadata().map_err(|_| refuse("cannot be read"))?;
    if !opened.is_file() || opened.len() > CA_FILE_MAX {
        return Err(refuse("is larger than 1 MiB or not a regular file"));
    }
    let mut bytes = Vec::new();
    file.take(CA_FILE_MAX + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| refuse("cannot be read"))?;
    if bytes.len() as u64 > CA_FILE_MAX {
        return Err(refuse("is larger than 1 MiB"));
    }
    let text = String::from_utf8_lossy(&bytes);
    if text.contains("PRIVATE KEY-----") {
        return Err(refuse(
            "holds a private key; it must hold only your authority's root certificate (PEM)",
        ));
    }
    let parsed = reqwest::Certificate::from_pem_bundle(&bytes);
    if !text.contains("-----BEGIN CERTIFICATE-----") || parsed.map_or(true, |c| c.is_empty()) {
        return Err(refuse("holds no readable PEM certificate"));
    }
    Ok(bytes)
}

/// `host[:port]` of `url` as a config key spells it (the port only when it is not the scheme's).
fn authority(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host,
    }
}

/// Plain HTTP to this machine (the fake forge, `HAE_FORGE_TEST_URL`): today's rule, not pinned.
pub(crate) fn loopback_http(url: &Url) -> bool {
    let loopback = match url.host() {
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        Some(url::Host::Domain(d)) => d == "localhost",
        None => false,
    };
    url.scheme() == "http" && loopback && url.username().is_empty() && url.password().is_none()
}

/// The lexical check of `url` under `rule` (\[A4\]): the URL must be `https://<rule.host>/…` (same scheme,
/// host and port), or plain HTTP to this machine (no roots, no `lan`); then the host rule's lexical half.
pub fn check_url(url: &str, rule: &HostRule) -> Result<Url, ForgeError> {
    let parsed = Url::parse(url)
        .map_err(|_| ForgeError::Failed(format!("not a URL: {}", auth::shown(url))))?;
    if loopback_http(&parsed) {
        return Ok(parsed);
    }
    let same = Url::parse(&format!("https://{}/", rule.host)).is_ok_and(|want| {
        parsed.scheme() == "https"
            && parsed.host_str() == want.host_str()
            && parsed.port_or_known_default() == want.port_or_known_default()
    });
    if !same {
        return Err(ForgeError::Failed(format!(
            "{} is not on {}, the forge host this request is for",
            hae_protocol::text::safe_url(url),
            auth::shown(&rule.host)
        )));
    }
    ssrf::check_host_url(&parsed, &rule.policy).map_err(|r| refused(rule, url, &r))?;
    Ok(parsed)
}

fn advice(rule: &HostRule) -> String {
    if rule.github {
        return "GitHub Enterprise on a private network is not supported.".to_owned();
    }
    format!(
        "If it is your own Gitea, say so in the web page: Settings › Team and forges › {} (or Add \
         your own Gitea) › It is on my own network. A project cannot say it for you.",
        auth::shown(&rule.host)
    )
}

/// The address a `Refusal::Private` names: `<ip>`, `[<ip>]` or `<name> (<ip>)`.
fn refused_ip(text: &str) -> Option<IpAddr> {
    let ip = text
        .rsplit_once(" (")
        .map_or(text, |(_, rest)| rest.trim_end_matches(')'));
    ip.trim_start_matches('[')
        .trim_end_matches(']')
        .parse()
        .ok()
}

/// One sentence per refusal, saying what to do (§3.3 "The message"). A name that does not resolve is
/// `Offline`, as a failed connection was before.
fn refused(rule: &HostRule, url: &str, refusal: &Refusal) -> ForgeError {
    let host = auth::shown(&rule.host);
    ForgeError::Failed(match refusal {
        Refusal::Unresolved(_) => return ForgeError::Offline,
        Refusal::Reserved(_) => format!("{host} is a private name. {}", advice(rule)),
        Refusal::Port(port) => format!(
            "{host}: port {port} is used for a forge on your own network only. {}",
            advice(rule)
        ),
        Refusal::Private(text) => {
            let answered = text.contains(" (");
            match refused_ip(text) {
                Some(ip) if answered && ssrf::lan(ip) => {
                    format!(
                        "{host} resolves to {ip}, a private address; {}",
                        advice(rule)
                    )
                }
                Some(ip) if answered => {
                    format!("{host} resolves to {ip}, which Haecceity never connects to.")
                }
                Some(ip) if !ssrf::lan(ip) => {
                    format!("{host} is an address Haecceity never connects to.")
                }
                _ => format!("{host} is a private address. {}", advice(rule)),
            }
        }
        other => format!(
            "{} is not a forge address Haecceity sends requests to ({other})",
            hae_protocol::text::safe_url(url)
        ),
    })
}

/// Proxy mode (\[A6\]): any of the proxy variables reqwest reads is set and not empty.
pub fn proxy_mode() -> bool {
    ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"]
        .iter()
        .any(|v| std::env::var_os(v).is_some_and(|s| !s.is_empty()))
}

/// In proxy mode, what the name's own answer means: a refused address refuses the host; no answer at
/// all (a network where only the proxy resolves) lets the request go to the proxy.
fn proxy_verdict(answer: Result<Vec<IpAddr>, Refusal>) -> Result<(), Refusal> {
    match answer {
        Ok(_) | Err(Refusal::Unresolved(_)) => Ok(()),
        Err(refusal) => Err(refusal),
    }
}

/// The client of 0.3.0 (`auth::http`): no idle connection, no redirect, `hae/<version>`, 10 s to
/// connect, 30 s per request, the proxy variables honoured; plus `roots` for this host only.
fn unpinned(roots: &[u8]) -> Result<reqwest::Client, ForgeError> {
    let mut builder = reqwest::Client::builder()
        .pool_max_idle_per_host(0)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(UA)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30));
    if !roots.is_empty()
        && let Ok(certs) = reqwest::Certificate::from_pem_bundle(roots)
    {
        builder = builder.tls_certs_merge(certs);
    }
    hae_provider::build_client(builder)
        .map_err(|e| ForgeError::Failed(format!("cannot build the HTTP client: {e}")))
}

/// (host and port, `lan`, SHA-256 of the roots, proxy mode): keyed by host alone, a client built
/// without a root would be served after the root is configured (\[A4\]).
type Key = (String, u16, bool, [u8; 32], bool);

fn clients() -> &'static Mutex<HashMap<Key, (Instant, reqwest::Client)>> {
    static CLIENTS: OnceLock<Mutex<HashMap<Key, (Instant, reqwest::Client)>>> = OnceLock::new();
    CLIENTS.get_or_init(Mutex::default)
}

/// The pinned client of `url`'s host under `rule`, rebuilt (so re-resolved and re-checked) after
/// [`CLIENT_TTL`]. Refuses (before any resolution) a URL that is not on `rule.host`.
pub async fn client(url: &Url, rule: &HostRule) -> Result<reqwest::Client, ForgeError> {
    check_url(url.as_str(), rule)?;
    let proxy = !rule.policy.lan && proxy_mode();
    if proxy && !loopback_http(url) {
        // Resolved and checked before every request; the proxy then connects.
        proxy_verdict(ssrf::resolve_host(url, &rule.policy).await)
            .map_err(|r| refused(rule, url.as_str(), &r))?;
    }
    let key: Key = (
        url.host_str().unwrap_or_default().to_ascii_lowercase(),
        url.port_or_known_default().unwrap_or(0),
        rule.policy.lan,
        Sha256::digest(&rule.policy.roots_pem).into(),
        proxy,
    );
    if let Some((at, c)) = clients()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
        && at.elapsed() < CLIENT_TTL
    {
        return Ok(c.clone());
    }
    let client = if loopback_http(url) {
        unpinned(&[])?
    } else if proxy {
        unpinned(&rule.policy.roots_pem)?
    } else {
        ssrf::host_client(url, UA, &rule.policy)
            .await
            .map_err(|r| refused(rule, url.as_str(), &r))?
    };
    clients()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, (Instant::now(), client.clone()));
    Ok(client)
}

/// [`client`] with the name lookup and the dial replaced (feature `test-support`): the real checks on the
/// test's answer, no cache, always direct.
#[cfg(feature = "test-support")]
pub async fn client_with(
    url: &Url,
    rule: &HostRule,
    lookup: &(dyn Fn(&str) -> Vec<IpAddr> + Send + Sync),
    dial: &(dyn Fn(IpAddr, u16) -> Option<std::net::SocketAddr> + Send + Sync),
) -> Result<reqwest::Client, ForgeError> {
    check_url(url.as_str(), rule)?;
    if loopback_http(url) {
        return unpinned(&[]);
    }
    ssrf::host_client_with(url, UA, &rule.policy, lookup, dial)
        .await
        .map_err(|r| refused(rule, url.as_str(), &r))
}

/// The sentence for a certificate the client did not trust, when the transport error is one: walks
/// `source()` for the TLS verifier's words (rustls says "invalid peer certificate: …").
pub fn certificate_problem(e: &reqwest::Error) -> Option<String> {
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(e);
    let mut detail = None;
    while let Some(s) = source {
        let text = s.to_string();
        if text.to_ascii_lowercase().contains("certificate") {
            detail = Some(text);
        }
        source = s.source();
    }
    let detail = detail?;
    let host = e.url().map(authority).unwrap_or_default();
    let host = auth::shown(&host);
    let mut text = format!(
        "{host}: its certificate is not trusted ({}). If it comes from your own authority, \
         give Haecceity that authority's root certificate (PEM) in the web page: Settings › Team \
         and forges › {host} › It uses our own certificate.",
        auth::shown(&detail)
    );
    if detail.contains("CaUsedAsEndEntity") {
        text.push_str(
            " A server's own self-signed certificate is not supported as ca_file: it must be the \
             root of an authority that issued the server's certificate.",
        );
    }
    Some(text)
}

/// `<data_dir>/forge-cache/<host>`.
fn cache_dir(data_dir: &Path, host: &str) -> std::path::PathBuf {
    data_dir.join(CACHE_DIR).join(host.to_ascii_lowercase())
}

/// Called by an adapter that caches an answer of `host`: under a `lan` rule, the marker is written
/// once, so a later [`drop_stale_cache`] knows the cache holds answers of a private address.
pub fn mark_cache(data_dir: &Path, host: &str, rule: &HostRule) {
    let marker = cache_dir(data_dir, host).join(LAN_MARKER);
    if rule.policy.lan
        && std::fs::symlink_metadata(&marker).is_err()
        && let Err(e) = auth::write_private(&marker, b"")
    {
        tracing::warn!(error = %e, "forge cache marker not written");
    }
}

/// Deletes `<data_dir>/forge-cache/<host>/` when it holds the `lan` marker and `forge.<host>` is no
/// longer opted in: a cached private answer is never served for a host that is not.
pub fn drop_stale_cache(data_dir: &Path, host: &str, config: Option<&hae_config::ForgeConfig>) {
    let dir = cache_dir(data_dir, host);
    if !auth::safe_name(host)
        || std::fs::symlink_metadata(dir.join(LAN_MARKER)).is_err()
        || lan_of(&host.to_ascii_lowercase(), config)
    {
        return;
    }
    if let Err(e) = std::fs::remove_dir_all(&dir) {
        tracing::warn!(error = %e, "forge cache of a host no longer opted in not removed");
    }
}

/// `hae forge check` (GT4): the addresses `rule.host` resolves to, each with its class, once the
/// rule accepted them all (else [`client`]'s refusal: the sentence that says what to do).
pub async fn addresses(rule: &HostRule) -> Result<Vec<String>, ForgeError> {
    let url = Url::parse(&format!("https://{}/", rule.host)).map_err(|_| {
        ForgeError::Failed(format!("{} is not a host name", auth::shown(&rule.host)))
    })?;
    client(&url, rule).await?;
    // Listed under the widest policy: the verdict above is the rule's.
    let all = HostPolicy {
        lan: true,
        roots_pem: Vec::new(),
    };
    let ips = ssrf::resolve_host(&url, &all).await.unwrap_or_default();
    Ok(ips
        .into_iter()
        .map(|ip| {
            let class = match (ssrf::private(ip), ssrf::lan(ip)) {
                (false, _) => "public",
                (true, true) if rule.policy.lan => "private, allowed by allow_private",
                (true, true) => "private",
                (true, false) => "never allowed",
            };
            format!("{ip} ({class})")
        })
        .collect())
}

/// `hae forge check` (GT4): one `GET https://<rule.host><path>` through the rule's client, its
/// status; a certificate the client does not trust is the `ca_file` sentence, no answer `Offline`.
pub async fn reach(rule: &HostRule, path: &str) -> Result<u16, ForgeError> {
    let url = check_url(&format!("https://{}{path}", rule.host), rule)?;
    let response = client(&url, rule)
        .await?
        .get(url)
        .send()
        .await
        .map_err(auth::transport)?;
    Ok(response.status().as_u16())
}

/// `host` without a trailing `:<port>`.
fn without_port(host: &str) -> &str {
    match host.rsplit_once(':') {
        Some((name, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    }
}

/// The forge host `forge_host` (as its config key spells it, maybe with a port) serves the
/// repositories of `repo_host` (a repository key's host, never with a port, \[A11\]).
pub fn serves(forge_host: &str, repo_host: &str) -> bool {
    forge_host.eq_ignore_ascii_case(repo_host)
        || without_port(forge_host).eq_ignore_ascii_case(repo_host)
}

/// The forge entry of a repository's host (GT4, \[A11\]): the entry named exactly `host`, else the
/// single entry named `host:<port>`; two such entries give none (and a warning). For lookups that
/// start from a remote or a repository key, whose identity drops the port.
pub fn for_repo_host<'a>(
    forge: &'a std::collections::BTreeMap<String, hae_config::ForgeConfig>,
    host: &str,
) -> Option<(&'a str, &'a hae_config::ForgeConfig)> {
    let host = host.to_ascii_lowercase();
    if let Some((name, config)) = forge.get_key_value(&host) {
        return Some((name, config));
    }
    let mut ported = forge
        .iter()
        .filter(|(name, _)| name.contains(':') && without_port(name) == host);
    let (name, config) = ported.next()?;
    if ported.next().is_some() {
        tracing::warn!(
            host = %auth::shown(&host),
            "two forge entries name this host with a port: neither is used for its repositories"
        );
        return None;
    }
    Some((name, config))
}

/// The adapter of a repository's host: [`for_repo_host`]'s entry under its own name, else `host`
/// with no entry (`github.com`).
pub fn repo_adapter(
    forge: &std::collections::BTreeMap<String, hae_config::ForgeConfig>,
    host: &str,
    data_dir: Option<&Path>,
) -> Result<std::sync::Arc<dyn crate::Forge>, ForgeError> {
    match for_repo_host(forge, host) {
        Some((name, config)) => crate::adapter(name, Some(config), data_dir),
        None => crate::adapter(host, None, data_dir),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gitea(allow_private: bool) -> hae_config::ForgeConfig {
        hae_config::ForgeConfig {
            kind: Some("Gitea".into()),
            allow_private,
            ..Default::default()
        }
    }

    #[test]
    fn lan_only_for_gitea_with_the_opt_in() {
        assert!(
            rule("Git.Home.Arpa", Some(&gitea(true)))
                .unwrap()
                .policy
                .lan
        );
        assert!(
            !rule("git.home.arpa", Some(&gitea(false)))
                .unwrap()
                .policy
                .lan
        );
        assert!(!rule("git.home.arpa", None).unwrap().policy.lan);
        let ghe = hae_config::ForgeConfig {
            kind: Some("github".into()),
            allow_private: true,
            ..Default::default()
        };
        let r = rule("ghe.corp.com", Some(&ghe)).unwrap();
        assert!(!r.policy.lan && r.github);
        let none = hae_config::ForgeConfig {
            allow_private: true,
            ..Default::default()
        };
        assert!(!rule("ghe.corp.com", Some(&none)).unwrap().policy.lan);
    }

    #[test]
    fn the_rule_is_for_its_own_host_only() {
        let r = rule("git.home.arpa:3000", Some(&gitea(true))).unwrap();
        assert!(check_url("https://git.home.arpa:3000/api/v1/user", &r).is_ok());
        for other in [
            "https://git.home.arpa/api/v1/user",
            "https://git.home.arpa:3001/api/v1/user",
            "https://evil.example.org:3000/x",
            "https://git.home.arpa.:3000/x",
            "ftp://git.home.arpa:3000/x",
        ] {
            let e = check_url(other, &r).unwrap_err().to_string();
            assert!(e.contains("is not on git.home.arpa:3000"), "{other}: {e}");
        }
        // Plain HTTP to this machine keeps today's rule.
        assert!(check_url("http://127.0.0.1:9/x", &r).is_ok());
        assert!(check_url("http://10.0.0.1:9/x", &r).is_err());
    }

    #[test]
    fn the_refusal_names_the_key() {
        let r = rule("git.home.arpa", None).unwrap();
        let e = check_url("https://git.home.arpa/api/v1/user", &r)
            .unwrap_err()
            .to_string();
        assert_eq!(
            e,
            "git.home.arpa is a private name. If it is your own Gitea, say so in the web page: \
             Settings › Team and forges › git.home.arpa (or Add your own Gitea) › It is on my own \
             network. A project cannot say it for you."
        );
        let p = rule("10.0.0.5", None).unwrap();
        assert!(
            check_url("https://10.0.0.5/x", &p)
                .unwrap_err()
                .to_string()
                .starts_with("10.0.0.5 is a private address. If it is your own Gitea")
        );
        let lan = rule("169.254.169.254", Some(&gitea(true))).unwrap();
        assert_eq!(
            check_url("https://169.254.169.254/x", &lan)
                .unwrap_err()
                .to_string(),
            "169.254.169.254 is an address Haecceity never connects to."
        );
    }

    #[test]
    fn refused_addresses_are_read_back() {
        assert_eq!(
            refused_ip("ghe.example.com (10.0.0.1)"),
            Some("10.0.0.1".parse().unwrap())
        );
        assert_eq!(refused_ip("[fe80::1]"), Some("fe80::1".parse().unwrap()));
        assert_eq!(refused_ip("127.0.0.1"), Some("127.0.0.1".parse().unwrap()));
        assert_eq!(refused_ip("name"), None);
    }

    #[test]
    fn behind_a_proxy_only_a_refused_answer_refuses() {
        assert!(proxy_verdict(Ok(vec!["192.0.32.10".parse().unwrap()])).is_ok());
        assert!(proxy_verdict(Err(Refusal::Unresolved("h".into()))).is_ok());
        assert!(proxy_verdict(Err(Refusal::Private("h (10.0.0.1)".into()))).is_err());
    }

    #[test]
    fn ca_file_must_be_a_small_regular_pem_without_a_key() {
        let dir = tempfile::tempdir().unwrap();
        let root = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../hae-tools/tests/fixtures/tls-root.pem"
        );
        let with = |path: &Path| hae_config::ForgeConfig {
            ca_file: Some(path.display().to_string()),
            ..gitea(true)
        };
        let ok = rule("git.home.arpa", Some(&with(Path::new(root)))).unwrap();
        assert!(!ok.policy.roots_pem.is_empty());

        let key = dir.path().join("key.pem");
        std::fs::write(
            &key,
            // Split so no secret scanner sees a whole key; the value is unchanged.
            concat!(
                "-----BEGIN PRIVATE ",
                "KEY-----\nc2VjcmV0LWtleS1ieXRlcw==\n-----END PRIVATE KEY-----\n"
            ),
        )
        .unwrap();
        let big = dir.path().join("big.pem");
        std::fs::write(&big, vec![b'a'; CA_FILE_MAX as usize + 1]).unwrap();
        let text = dir.path().join("text.pem");
        std::fs::write(&text, "not a certificate").unwrap();
        let link = dir.path().join("link.pem");
        #[cfg(unix)]
        std::os::unix::fs::symlink(root, &link).unwrap();
        for (path, why) in [
            (&key, "holds a private key"),
            (&big, "larger than 1 MiB"),
            (&text, "no readable PEM"),
            (&dir.path().to_path_buf(), "not a regular file"),
            (&dir.path().join("missing"), "cannot be read"),
            #[cfg(unix)]
            (&link, "not a regular file"),
        ] {
            let e = rule("git.home.arpa", Some(&with(path)))
                .unwrap_err()
                .to_string();
            assert!(e.contains(why), "{}: {e}", path.display());
            assert!(!e.contains("c2VjcmV0"), "the content is never echoed: {e}");
        }
    }

    #[test]
    fn a_cache_of_a_host_no_longer_opted_in_is_dropped() {
        let data = tempfile::tempdir().unwrap();
        let host = "localhost:3000";
        let lan = rule(host, Some(&gitea(true))).unwrap();
        let entry = cache_dir(data.path(), host).join("x.json");
        auth::write_private(&entry, b"{}").unwrap();
        mark_cache(data.path(), host, &lan);
        drop_stale_cache(data.path(), host, Some(&gitea(true)));
        assert!(entry.exists(), "still opted in: kept");
        drop_stale_cache(data.path(), host, Some(&gitea(false)));
        assert!(!entry.exists() && !cache_dir(data.path(), host).exists());
        // A cache that was never `lan` is left alone.
        auth::write_private(&entry, b"{}").unwrap();
        mark_cache(data.path(), host, &rule(host, None).unwrap());
        drop_stale_cache(data.path(), host, None);
        assert!(entry.exists());
    }

    /// GT4 [A11]: a repository's host finds its forge entry with or without a port.
    #[test]
    fn a_repository_host_finds_its_entry_with_a_port() {
        let forge =
            |names: &[&str]| -> std::collections::BTreeMap<String, hae_config::ForgeConfig> {
                names.iter().map(|n| (n.to_string(), gitea(true))).collect()
            };
        let one = forge(&["localhost:3000", "github.com"]);
        assert_eq!(
            for_repo_host(&one, "localhost").map(|e| e.0),
            Some("localhost:3000")
        );
        assert_eq!(
            for_repo_host(&one, "LocalHost").map(|e| e.0),
            Some("localhost:3000")
        );
        assert_eq!(
            for_repo_host(&one, "github.com").map(|e| e.0),
            Some("github.com")
        );
        assert_eq!(for_repo_host(&one, "local").map(|e| e.0), None);
        // An exact entry wins over a ported one; two ported ones give none.
        let both = forge(&["git.home.arpa", "git.home.arpa:3000"]);
        assert_eq!(
            for_repo_host(&both, "git.home.arpa").map(|e| e.0),
            Some("git.home.arpa")
        );
        let two = forge(&["git.home.arpa:3000", "git.home.arpa:443"]);
        assert_eq!(for_repo_host(&two, "git.home.arpa").map(|e| e.0), None);
        assert!(serves("localhost:3000", "localhost") && serves("GitHub.com", "github.com"));
        assert!(!serves("localhost:3000", "localhost:4000") && !serves("other:3000", "localhost"));
    }
}
