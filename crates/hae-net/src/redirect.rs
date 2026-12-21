//! Redirects (§3.1 "Redirects", S10, S12): manual, at most 5 hops, every hop re-checked by the caller.

use url::Url;

use crate::RedirectPolicy;

pub(crate) const MAX_HOPS: usize = 5;

/// What to do with a `Location`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Next {
    Follow(Url),
    /// Hand the target back to the caller without fetching it.
    Return(Url),
}

fn bare(host: &str) -> &str {
    host.strip_prefix("www.").unwrap_or(host)
}

/// Same host, or differing only by `www.`, on the same scheme or upgraded `http`→`https` (never downgraded),
/// on the same effective port.
pub(crate) fn same_site(from: &Url, to: &Url) -> bool {
    let (Some(a), Some(b)) = (from.host_str(), to.host_str()) else {
        return false;
    };
    let scheme_ok =
        from.scheme() == to.scheme() || (from.scheme() == "http" && to.scheme() == "https");
    let port_ok = from.port() == to.port();
    scheme_ok && port_ok && bare(a).eq_ignore_ascii_case(bare(b))
}

pub(crate) fn decide(policy: RedirectPolicy, from: &Url, to: Url) -> Next {
    match policy {
        RedirectPolicy::FollowChecked => Next::Follow(to),
        RedirectPolicy::SameSite | RedirectPolicy::ReturnCrossHost if same_site(from, &to) => {
            Next::Follow(to)
        }
        _ => Next::Return(to),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn matrix() {
        let from = u("http://example.com/a");
        for (to, same) in [
            ("http://example.com/b", true),
            ("https://example.com/b", true),
            ("https://www.example.com/b", true),
            ("http://other.com/b", false),
            ("http://example.com:8080/b", false),
            ("http://evil-example.com/b", false),
        ] {
            assert_eq!(same_site(&from, &u(to)), same, "{to}");
        }
        assert!(
            !same_site(&u("https://example.com/"), &u("http://example.com/")),
            "never downgraded"
        );
        assert_eq!(
            decide(
                RedirectPolicy::ReturnCrossHost,
                &from,
                u("https://other.com/")
            ),
            Next::Return(u("https://other.com/"))
        );
        assert_eq!(
            decide(RedirectPolicy::SameSite, &from, u("https://other.com/")),
            Next::Return(u("https://other.com/"))
        );
        assert_eq!(
            decide(
                RedirectPolicy::FollowChecked,
                &from,
                u("https://other.com/")
            ),
            Next::Follow(u("https://other.com/"))
        );
    }
}
