//! `web.allow_domains` / `web.deny_domains` (§1.4, S16). Merging the config layers (a project may only add to
//! the deny list) is `hae-config`'s job (WE9); this file only matches.

/// Patterns as the user wrote them: `example.com` (that host only), `*.example.com` (its subdomains, not the
/// apex), `host:port` (that host, and that port allowed). Case and a trailing dot do not matter; an IDN pattern
/// is compared in its punycode form, as `url` gives hosts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DomainList(pub Vec<String>);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lists {
    pub allow: DomainList,
    pub deny: DomainList,
}

impl DomainList {
    /// With `port: None`, true when a pattern names the host (any port part ignored). With `Some(p)`, true
    /// only when a pattern names the host **and** that port.
    pub fn matches(&self, host: &str, port: Option<u16>) -> bool {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        self.0.iter().any(|raw| {
            let Some((pat, pport)) = parse(raw) else {
                return false;
            };
            if port.is_some() && pport != port {
                return false;
            }
            match pat.strip_prefix("*.") {
                Some(base) => host.ends_with(&format!(".{base}")),
                None => host == pat,
            }
        })
    }
}

/// `(host pattern, port)` normalised through `url`, so `Bücher.Example` matches `xn--bcher-kva.example`.
fn parse(raw: &str) -> Option<(String, Option<u16>)> {
    let raw = raw.trim();
    let (wild, rest) = match raw.strip_prefix("*.") {
        Some(r) => (true, r),
        None => (false, raw),
    };
    let url = url::Url::parse(&format!("http://{rest}/")).ok()?;
    let host = url.host_str()?.trim_end_matches('.').to_ascii_lowercase();
    let port = url.port();
    if url.path() != "/" || url.query().is_some() || host.is_empty() {
        return None;
    }
    Some((if wild { format!("*.{host}") } else { host }, port))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns() {
        let l = DomainList(vec![
            "Example.com".into(),
            "*.docs.rs".into(),
            "dev.box:8443".into(),
            "Bücher.example".into(),
        ]);
        assert!(l.matches("example.com", None) && l.matches("EXAMPLE.COM.", None));
        assert!(!l.matches("www.example.com", None) && !l.matches("badexample.com", None));
        assert!(
            l.matches("tokio.docs.rs", None)
                && !l.matches("docs.rs", None)
                && !l.matches("xdocs.rs", None)
        );
        assert!(l.matches("dev.box", Some(8443)) && !l.matches("dev.box", Some(8444)));
        assert!(!l.matches("example.com", Some(8080)));
        assert!(l.matches("xn--bcher-kva.example", None));
        assert!(!DomainList(vec!["a.com/path".into(), "".into()]).matches("a.com", None));
    }
}
