//! The Gitea flavour (0.3.1 GT1, docs/design/V0.3.1.md §3.4): the rows of
//! docs/research/gitea-adapter.md §8.1 except "Projects" and "Device". One fallback handler
//! dispatches on the path, as Gitea's API mixes fixed paths with `/{owner}/{repo}.git/…`.
//!
//! What it imitates, and where Gitea's own behaviour was read: the research document's §1 (OAuth,
//! scopes), §2 (endpoints, pagination), §4.1 (git credentials), §7.2 (errors). It is a fake: one
//! registered application, no consent page, no rate limit, no `ETag`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::State as Ax;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use serde_json::{Value, json};

use crate::{
    Code, Gitea, Grant, Seen, Shared, State, Team, encode, form, git_http, header, message,
    open_issue, reply,
};

/// The client id of the one OAuth application the fake knows (a public client, registered with
/// [`State::gitea`]'s redirect URI `http://127.0.0.1/callback`). Not one of Gitea's built-in ids.
pub const GITEA_CLIENT_ID: &str = "fake-gitea-app-haecceity";
/// Seeded tokens of full access (no scope entry), JWT-looking as Gitea's are.
pub const GITEA_ALICE_TOKEN: &str = "eyJhbGciOiJSUzI1NiJ9.eyJzdWIiOiJhbGljZSJ9.fake-gitea-alice";
pub const GITEA_BOB_TOKEN: &str = "eyJhbGciOiJSUzI1NiJ9.eyJzdWIiOiJib2IifQ.fake-gitea-bob";
/// The first access and refresh tokens the token endpoint hands out; the n-th pair ends `-<n>`.
pub const GITEA_ACCESS_TOKEN: &str = "eyJhbGciOiJSUzI1NiJ9.eyJ0dCI6MH0.fake-gitea-access";
pub const GITEA_REFRESH_TOKEN: &str = "eyJhbGciOiJSUzI1NiJ9.eyJ0dCI6MX0.fake-gitea-refresh";
/// `/api/v1/version` of a Gitea, and of a Forgejo (its string carries `+gitea-`).
pub const GITEA_VERSION: &str = "28.5.0";
pub const FORGEJO_VERSION: &str = "17.0.0-178-4e13368+gitea-1.22.0";
/// The seeded `ROOT_URL`: a host other than the one any test reaches.
pub const GITEA_ROOT_URL: &str = "https://gitea.fixture.test/";

/// The seeded SSH key of alice (the GitHub flavour's signing key line).
const ALICE_KEY: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";

/// The scope categories Gitea knows (`models/auth/access_token_scope.go`).
const CATEGORIES: &[&str] = &[
    "activitypub",
    "admin",
    "misc",
    "notification",
    "organization",
    "package",
    "issue",
    "repository",
    "user",
];

fn sha256(data: &[u8]) -> Vec<u8> {
    use tokio_rustls::rustls::SupportedCipherSuite;
    use tokio_rustls::rustls::crypto::aws_lc_rs::cipher_suite::TLS13_AES_128_GCM_SHA256;
    match TLS13_AES_128_GCM_SHA256 {
        SupportedCipherSuite::Tls13(suite) => {
            suite.common.hash_provider.hash(data).as_ref().to_vec()
        }
        SupportedCipherSuite::Tls12(suite) => {
            suite.common.hash_provider.hash(data).as_ref().to_vec()
        }
    }
}

/// The PKCE `S256` challenge of a verifier: base64url without padding of its SHA-256.
pub fn s256(verifier: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sha256(verifier.as_bytes()))
}

/// `SHA256:<base64 without padding>` of an OpenSSH public key line's blob, the form Gitea and
/// `ssh-keygen -lf` print. `None` when the line has no base64 blob.
pub fn ssh_fingerprint(line: &str) -> Option<String> {
    let blob = line.split_whitespace().nth(1)?;
    let raw = base64::engine::general_purpose::STANDARD
        .decode(blob)
        .ok()?;
    Some(format!(
        "SHA256:{}",
        base64::engine::general_purpose::STANDARD_NO_PAD.encode(sha256(&raw))
    ))
}

/// Unix seconds of an RFC 3339 time (`Z` or an `±hh:mm` offset, optional fraction).
pub(crate) fn parse_time(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    let num = |r: std::ops::Range<usize>| -> Option<i64> {
        let s = text.get(r)?;
        s.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| s.parse().ok())?
    };
    if b.len() < 20 || b[4] != b'-' || b[7] != b'-' || !matches!(b[10], b'T' | b't') {
        return None;
    }
    let (y, m, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (hh, mm, ss) = (num(11..13)?, num(14..16)?, num(17..19)?);
    if b[13] != b':' || b[16] != b':' || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let mut rest = &text[19..];
    if let Some(frac) = rest.strip_prefix('.') {
        let digits = frac.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        rest = &frac[digits..];
    }
    let offset = match rest {
        "Z" | "z" => 0,
        _ if rest.len() == 6 && rest.as_bytes()[3] == b':' => {
            let sign = match rest.as_bytes()[0] {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let oh: i64 = rest[1..3].parse().ok()?;
            let om: i64 = rest[4..6].parse().ok()?;
            sign * (oh * 3_600 + om * 60)
        }
        _ => return None,
    };
    // days from civil (Howard Hinnant's algorithm)
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + hh * 3_600 + mm * 60 + ss - offset)
}

#[allow(clippy::too_many_arguments)]
fn issue(
    number: u64,
    title: &str,
    state: &str,
    created: &str,
    updated: &str,
    pull: Option<(bool, Option<&str>)>,
) -> Value {
    let mut v = json!({
        "id": 1000 + number,
        "number": number,
        "title": title,
        "body": format!("Body of {title}."),
        "state": state,
        "labels": [{"id": 1, "name": "team", "color": "e11d21"}],
        "assignees": [{"login": "alice", "id": 1}],
        "milestone": null,
        "created_at": created,
        "updated_at": updated,
        "html_url": format!("{GITEA_ROOT_URL}acme/billing/issues/{number}"),
        "user": {"login": "alice", "id": 1},
        "comments": 0,
    });
    if let Some((merged, at)) = pull {
        v["html_url"] = json!(format!("{GITEA_ROOT_URL}acme/billing/pulls/{number}"));
        v["pull_request"] = json!({"merged": merged, "merged_at": at, "draft": false,
            "html_url": format!("{GITEA_ROOT_URL}acme/billing/pulls/{number}")});
    }
    v
}

fn user(id: u64, login: &str, full_name: &str) -> Value {
    json!({"id": id, "login": login, "login_name": "", "username": login, "full_name": full_name,
           "email": format!("{login}@noreply.gitea.fixture.test"), "is_admin": false,
           "type": "User", "active": true, "prohibit_login": false, "visibility": "public"})
}

impl State {
    /// The Gitea flavour's data: alice and bob with full-access tokens, the organisation `acme`
    /// (teams `leads` with alice, `devs` with bob) and its private repository `acme/billing`
    /// (alice admin, bob write) with issues in a `+01:00` zone, two pull requests and one entry
    /// Gitea could not convert (served as `{}`); alice's own `alice/team-knowledge` (bob write);
    /// one SSH key of alice; the OAuth application [`GITEA_CLIENT_ID`].
    pub fn gitea() -> State {
        let mut s = State {
            tokens: BTreeMap::from([
                (GITEA_ALICE_TOKEN.to_owned(), "alice".to_owned()),
                (GITEA_BOB_TOKEN.to_owned(), "bob".to_owned()),
            ]),
            users: BTreeMap::from([
                ("alice".to_owned(), user(1, "alice", "Alice A.")),
                ("bob".to_owned(), user(2, "bob", "")),
            ]),
            repos: BTreeMap::new(),
            roles: BTreeMap::new(),
            issues: BTreeMap::new(),
            pulls: BTreeMap::new(),
            ..State::default()
        };
        let repo = |id: u64, owner: &str, kind: &str, name: &str, private: bool| {
            json!({"id": id, "name": name, "full_name": format!("{owner}/{name}"),
                   "owner": {"id": id, "login": owner, "username": owner, "type": kind},
                   "private": private, "archived": false, "default_branch": "main",
                   "has_issues": true, "size": 312,
                   "html_url": format!("{GITEA_ROOT_URL}{owner}/{name}"),
                   "clone_url": format!("{GITEA_ROOT_URL}{owner}/{name}.git")})
        };
        s.repos.insert(
            "acme/billing".into(),
            repo(900, "acme", "Organization", "billing", true),
        );
        s.repos.insert(
            "alice/team-knowledge".into(),
            repo(901, "alice", "User", "team-knowledge", true),
        );
        for (r, l, role) in [
            ("acme/billing", "alice", "admin"),
            ("acme/billing", "bob", "write"),
            ("alice/team-knowledge", "bob", "write"),
        ] {
            s.roles.insert((r.into(), l.into()), role.into());
        }
        let mut broken = issue(
            6,
            "",
            "open",
            "2026-12-15T10:00:00+01:00",
            "2026-12-15T10:00:00+01:00",
            None,
        );
        broken["_conversion_error"] = json!(true);
        s.issues.insert(
            "acme/billing".into(),
            vec![
                issue(
                    1,
                    "Invoices round wrong",
                    "open",
                    "2026-12-10T10:00:00+01:00",
                    "2026-12-10T10:00:00+01:00",
                    None,
                ),
                issue(
                    2,
                    "Export to CSV",
                    "closed",
                    "2026-12-11T10:00:00+01:00",
                    "2026-12-11T10:00:00+01:00",
                    None,
                ),
                issue(
                    3,
                    "Fix rounding",
                    "closed",
                    "2026-12-12T10:00:00+01:00",
                    "2026-12-12T10:00:00+01:00",
                    Some((true, Some("2026-12-12T10:00:00+01:00"))),
                ),
                issue(
                    4,
                    "Retry webhooks",
                    "open",
                    "2026-12-13T10:00:00+01:00",
                    "2026-12-13T10:00:00+01:00",
                    None,
                ),
                issue(
                    5,
                    "Webhook retries",
                    "open",
                    "2026-12-14T10:00:00+01:00",
                    "2026-12-14T10:00:00+01:00",
                    Some((false, None)),
                ),
                broken,
            ],
        );
        let pull = |n: u64, merged: bool, branch: &str, sha: &str, body: &str, updated: &str| {
            json!({"number": n, "state": if merged {"closed"} else {"open"}, "merged": merged,
                   "merged_at": merged.then_some(updated), "draft": false, "body": body,
                   "head": {"ref": branch, "sha": sha, "label": branch},
                   "base": {"ref": "main", "label": "main"}, "updated_at": updated})
        };
        s.pulls.insert(
            ("acme/billing".into(), 3),
            pull(
                3,
                true,
                "fix/rounding",
                "3a3a3a3",
                "Closes #1. Also fixes #7.",
                "2026-12-12T10:00:00+01:00",
            ),
        );
        s.pulls.insert(
            ("acme/billing".into(), 5),
            pull(
                5,
                false,
                "feat/retries",
                "5b5b5b5",
                "Resolves acme/billing#4",
                "2026-12-14T10:00:00+01:00",
            ),
        );
        s.gitea = Gitea {
            teams: vec![
                Team {
                    id: 7,
                    org: "acme".into(),
                    name: "leads".into(),
                    permission: "admin".into(),
                    members: vec!["alice".into()],
                },
                Team {
                    id: 8,
                    org: "acme".into(),
                    name: "devs".into(),
                    permission: "write".into(),
                    members: vec!["bob".into()],
                },
            ],
            client_id: GITEA_CLIENT_ID.into(),
            redirect_uris: vec!["http://127.0.0.1/callback".into()],
            authorize_as: "alice".into(),
            version: GITEA_VERSION.into(),
            root_url: GITEA_ROOT_URL.into(),
            ..Gitea::default()
        };
        s.add_key("alice", ALICE_KEY, "laptop").expect("seed key");
        s
    }

    /// Adds an SSH key line to `login`'s Gitea key list, as `POST /user/keys` would: refused
    /// (`Err` with Gitea's text) when its fingerprint is already on any account. Answers the
    /// entry.
    pub fn add_key(&mut self, login: &str, line: &str, title: &str) -> Result<Value, String> {
        let fingerprint = ssh_fingerprint(line).ok_or("Invalid key content")?;
        if (self.gitea.keys.values().flatten()).any(|k| k["fingerprint"] == fingerprint) {
            return Err("Key content has been used as non-deploy key".into());
        }
        let id = 1 + self.gitea.keys.values().map(Vec::len).sum::<usize>();
        let entry = json!({"id": id, "key": line, "title": title, "fingerprint": fingerprint,
                           "created_at": "2026-12-01T09:00:00+01:00", "read_only": false,
                           "url": format!("{GITEA_ROOT_URL}api/v1/user/keys/{id}")});
        self.gitea
            .keys
            .entry(login.to_owned())
            .or_default()
            .push(entry.clone());
        Ok(entry)
    }

    /// The level of `login` on `repo` as Gitea computes it: the owner of a user's repository is
    /// `owner`; else the collaborator role; else `read` on a public repository, `none` on a
    /// private one.
    pub fn gitea_role(&self, repo: &str, login: &str) -> String {
        let Some(r) = self.repos.get(repo) else {
            return "none".into();
        };
        if r["owner"]["type"] == "User" && r["owner"]["login"] == login {
            return "owner".into();
        }
        if let Some(role) = self.roles.get(&(repo.to_owned(), login.to_owned())) {
            return role.clone();
        }
        if r["private"] == true { "none" } else { "read" }.into()
    }
}

fn rank(role: &str) -> u8 {
    match role {
        "owner" => 4,
        "admin" => 3,
        "write" => 2,
        "read" => 1,
        _ => 0,
    }
}

/// Whether a grant's scope string covers `need` (`read:<cat>` or `write:<cat>`). Empty, or any
/// part that is not a scope Gitea knows: full access (`access_token.go:88-110`). Write implies
/// read.
pub(crate) fn scope_allows(granted: &str, need: &str) -> bool {
    let parts: Vec<&str> = granted
        .split([' ', ','])
        .filter(|p| !p.is_empty())
        .collect();
    let known = |p: &str| {
        matches!(p, "all" | "public-only")
            || p.split_once(':').is_some_and(|(lvl, cat)| {
                matches!(lvl, "read" | "write") && CATEGORIES.contains(&cat)
            })
    };
    if parts.is_empty() || !parts.iter().all(|p| known(p)) || parts.contains(&"all") {
        return true;
    }
    let cat = need.split_once(':').map_or(need, |(_, c)| c);
    parts.contains(&need) || parts.contains(&format!("write:{cat}").as_str())
}

fn scope_refusal(need: &str, granted: &str) -> Response {
    message(
        403,
        &format!(
            "token does not have at least one of required scope(s), required=[{need}], token scope={granted}"
        ),
    )
}

/// The `limit`/`page` window Gitea applies: `limit` default 30, clamped to 50
/// (`MAX_RESPONSE_ITEMS`); `per_page` ignored; `Link` (absolute, on `ROOT_URL`) and
/// `X-Total-Count`; no `ETag`.
fn paged(s: &State, list: Vec<Value>, query: &BTreeMap<String, String>, path: &str) -> Response {
    let limit = query
        .get("limit")
        .and_then(|p| p.parse().ok())
        .unwrap_or(30usize)
        .clamp(1, 50);
    let page = query
        .get("page")
        .and_then(|p| p.parse().ok())
        .unwrap_or(1usize)
        .max(1);
    let total = list.len();
    let last = total.div_ceil(limit).max(1);
    let chunk: Vec<Value> = list
        .into_iter()
        .skip((page - 1) * limit)
        .take(limit)
        .collect();
    let at = |p: usize| {
        let mut q = query.clone();
        q.insert("page".into(), p.to_string());
        let qs: Vec<String> = q
            .iter()
            .map(|(k, v)| format!("{}={}", encode(k), encode(v)))
            .collect();
        format!(
            "{}{}?{}",
            s.gitea.root_url.trim_end_matches('/'),
            path,
            qs.join("&")
        )
    };
    let mut links = Vec::new();
    if page < last {
        links.push(format!("<{}>; rel=\"next\"", at(page + 1)));
        links.push(format!("<{}>; rel=\"last\"", at(last)));
    }
    if page > 1 {
        links.push(format!("<{}>; rel=\"first\"", at(1)));
        links.push(format!("<{}>; rel=\"prev\"", at(page - 1)));
    }
    let mut r = reply(200, Value::Array(chunk));
    let h = r.headers_mut();
    h.insert("x-total-count", HeaderValue::from(total));
    if !links.is_empty() {
        h.insert(
            "link",
            HeaderValue::from_str(&links.join(", ")).expect("link"),
        );
    }
    r
}

fn redirect(status: StatusCode, to: &str) -> Response {
    let mut r = status.into_response();
    if let Ok(v) = HeaderValue::from_str(to) {
        r.headers_mut().insert("location", v);
    }
    r
}

fn oauth_error(code: &str, description: &str) -> Response {
    reply(
        400,
        json!({"error": code, "error_description": description}),
    )
}

fn normalize_uri(uri: &str) -> String {
    uri.trim_end_matches('/').to_ascii_lowercase()
}

/// Gitea's `ContainsRedirectURI`: case-insensitive, trailing `/` ignored; for a public client an
/// `http` redirect to a loopback IP literal is compared with its port dropped. `localhost` is
/// not a loopback literal.
fn redirect_allowed(g: &Gitea, redirect_uri: &str) -> bool {
    let mut candidate = redirect_uri.to_owned();
    if !g.confidential
        && let Ok(u) = redirect_uri.parse::<Uri>()
        && u.scheme_str() == Some("http")
        && let Some(host) = u.host()
        && host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
    {
        let rest = u.path_and_query().map_or("", |p| p.as_str());
        let rest = if rest == "/" { "" } else { rest };
        candidate = format!("http://{host}{rest}");
    }
    g.redirect_uris
        .iter()
        .any(|r| normalize_uri(r) == normalize_uri(&candidate))
}

fn authorize(s: &mut State, query: &BTreeMap<String, String>) -> Response {
    let get = |k: &str| query.get(k).map_or("", String::as_str);
    if get("client_id") != s.gitea.client_id {
        return message(404, "Client ID not registered");
    }
    let redirect_uri = get("redirect_uri").to_owned();
    if !redirect_allowed(&s.gitea, &redirect_uri) {
        return message(400, "Unregistered Redirect URI");
    }
    let sep = if redirect_uri.contains('?') { '&' } else { '?' };
    let back = |pairs: &[(&str, &str)]| {
        let qs: Vec<String> = pairs
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| format!("{k}={}", encode(v)))
            .collect();
        redirect(
            StatusCode::SEE_OTHER,
            &format!("{redirect_uri}{sep}{}", qs.join("&")),
        )
    };
    let state = get("state");
    if get("response_type") != "code" {
        return back(&[
            ("error", "unsupported_response_type"),
            ("error_description", "Only code response type is supported."),
            ("state", state),
        ]);
    }
    let challenge = get("code_challenge");
    let method = match get("code_challenge_method") {
        "S256" | "plain" if !challenge.is_empty() => get("code_challenge_method"),
        "" if challenge.is_empty() && s.gitea.confidential => "",
        "" if challenge.is_empty() => {
            return back(&[
                ("error", "invalid_request"),
                ("error_description", "PKCE is required for public clients"),
                ("state", state),
            ]);
        }
        _ => {
            return back(&[
                ("error", "invalid_request"),
                ("error_description", "unsupported code challenge method"),
                ("state", state),
            ]);
        }
    };
    s.issued += 1;
    let code = format!("fake-gitea-code-{}", s.issued);
    s.gitea.codes.insert(
        code.clone(),
        Code {
            login: s.gitea.authorize_as.clone(),
            redirect_uri: redirect_uri.clone(),
            challenge: (!challenge.is_empty()).then(|| challenge.to_owned()),
            method: method.to_owned(),
            scope: get("scope").to_owned(),
        },
    );
    back(&[("code", &code), ("state", state)])
}

fn issue_tokens(s: &mut State, login: String, scope: String) -> Response {
    let n = s.gitea.refresh.len() + 1;
    let suffix = |base: &str| {
        if n == 1 {
            base.to_owned()
        } else {
            format!("{base}-{n}")
        }
    };
    let (access, refresh) = (suffix(GITEA_ACCESS_TOKEN), suffix(GITEA_REFRESH_TOKEN));
    s.tokens.insert(access.clone(), login.clone());
    s.gitea.scopes.insert(access.clone(), scope.clone());
    s.gitea.refresh.insert(
        refresh.clone(),
        Grant {
            login,
            scope,
            used: false,
        },
    );
    // Gitea's answer has no `scope` and no `refresh_token_expires_in`.
    reply(
        200,
        json!({"access_token": access, "token_type": "bearer", "expires_in": 3600,
               "refresh_token": refresh}),
    )
}

fn access_token(s: &mut State, headers: &HeaderMap, body: &str) -> Response {
    let f: BTreeMap<String, String> =
        if header(headers, "content-type").is_some_and(|c| c.contains("json")) {
            let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
            (v.as_object().into_iter().flatten())
                .map(|(k, v)| {
                    (
                        k.clone(),
                        v.as_str().map_or_else(|| v.to_string(), str::to_owned),
                    )
                })
                .collect()
        } else {
            form(body)
        };
    let get = |k: &str| f.get(k).map_or("", String::as_str);
    if get("client_id") != s.gitea.client_id {
        return oauth_error(
            "invalid_client",
            &format!("cannot load client with client id: '{}'", get("client_id")),
        );
    }
    match get("grant_type") {
        "authorization_code" => {
            let Some(code) = s.gitea.codes.get(get("code")).cloned() else {
                return oauth_error("unauthorized_client", "client is not authorized");
            };
            if code.redirect_uri != get("redirect_uri") {
                return oauth_error("unauthorized_client", "unexpected redirect URI");
            }
            let verifier = get("code_verifier");
            let ok = match (&code.challenge, code.method.as_str()) {
                (None, _) => true,
                (Some(c), "S256") => s256(verifier) == *c,
                (Some(c), _) => verifier == c,
            };
            if !ok {
                return oauth_error("unauthorized_client", "failed PKCE code challenge");
            }
            s.gitea.codes.remove(get("code"));
            issue_tokens(s, code.login, code.scope)
        }
        "refresh_token" => {
            let invalidate = s.gitea.invalidate_refresh_tokens;
            let Some(grant) = s.gitea.refresh.get_mut(get("refresh_token")) else {
                return oauth_error("unauthorized_client", "unable to parse refresh token");
            };
            if grant.used && invalidate {
                return oauth_error("unauthorized_client", "token was already used");
            }
            grant.used = true;
            let (login, scope) = (grant.login.clone(), grant.scope.clone());
            issue_tokens(s, login, scope)
        }
        _ => oauth_error(
            "unsupported_grant_type",
            "Only refresh_token or authorization_code grant type is supported",
        ),
    }
}

fn discovery(s: &State) -> Response {
    let root = s.gitea.root_url.trim_end_matches('/');
    reply(
        200,
        json!({"issuer": format!("{root}/"),
               "authorization_endpoint": format!("{root}/login/oauth/authorize"),
               "token_endpoint": format!("{root}/login/oauth/access_token"),
               "jwks_uri": format!("{root}/login/oauth/keys"),
               "userinfo_endpoint": format!("{root}/login/oauth/userinfo"),
               "introspection_endpoint": format!("{root}/login/oauth/introspect"),
               "response_types_supported": ["code", "id_token"],
               "id_token_signing_alg_values_supported": ["RS256"],
               "subject_types_supported": ["public"],
               "scopes_supported": ["openid", "profile", "email", "groups"]}),
    )
}

/// The token of an API request: `Authorization: Bearer|token <t>`, or `?access_token=`.
fn api_token(headers: &HeaderMap, query: &BTreeMap<String, String>) -> Option<String> {
    if let Some(value) = header(headers, "authorization") {
        let (word, token) = value.split_once(' ').unwrap_or((&value, ""));
        return Some(
            if word.eq_ignore_ascii_case("bearer") || word.eq_ignore_ascii_case("token") {
                token.trim().to_owned()
            } else {
                String::new()
            },
        );
    }
    query.get("access_token").cloned()
}

/// The repository `o/r` if `who` may see it (else Gitea's 404).
fn visible<'a>(s: &'a State, repo: &str, who: &str) -> Option<&'a Value> {
    let r = s.repos.get(repo)?;
    (rank(&s.gitea_role(repo, who)) > 0).then_some(r)
}

fn is_org_member(s: &State, org: &str, who: &str) -> bool {
    (s.gitea.teams.iter()).any(|t| t.org == org && t.members.iter().any(|m| m == who))
}

fn is_org(s: &State, name: &str) -> bool {
    s.gitea.teams.iter().any(|t| t.org == name)
        || s.repos
            .values()
            .any(|r| r["owner"]["login"] == name && r["owner"]["type"] == "Organization")
}

/// The scope a route needs (docs/research/gitea-adapter.md §1.3), `None` for `/version`.
fn needed(method: &Method, seg: &[&str]) -> Option<String> {
    let level = if *method == Method::GET {
        "read"
    } else {
        "write"
    };
    let cat = match seg {
        ["version"] => return None,
        ["user"] | ["users", _, "keys"] => "user",
        ["repos", _, _, "issues", ..] => "issue",
        ["users", _, "repos"] | ["repos", ..] => "repository",
        ["orgs", ..] | ["teams", ..] => "organization",
        _ => "misc",
    };
    Some(format!("{level}:{cat}"))
}

fn api(
    s: &mut State,
    method: &Method,
    path: &str,
    query: &BTreeMap<String, String>,
    headers: &HeaderMap,
    body: &str,
) -> Response {
    let seg: Vec<&str> = path
        .trim_start_matches("/api/v1")
        .trim_matches('/')
        .split('/')
        .collect();
    let who = match api_token(headers, query) {
        None => None,
        Some(token) => match s.tokens.get(&token) {
            Some(login) => Some((
                login.clone(),
                s.gitea.scopes.get(&token).cloned().unwrap_or_default(),
            )),
            None => return message(401, "invalid username, password or token"),
        },
    };
    let Some((who, scope)) = who else {
        if s.gitea.require_signin_view {
            return message(403, "Only signed in user is allowed to call APIs.");
        }
        if seg == ["version"] {
            return reply(200, json!({"version": s.gitea.version}));
        }
        return message(401, "token is required");
    };
    if let Some(need) = needed(method, &seg)
        && !scope_allows(&scope, &need)
    {
        return scope_refusal(&need, &scope);
    }
    // TS1 (R1): a refusal whose words the product must never show (`State::forbid`).
    if let Some(text) = &s.forbid {
        return message(403, text);
    }
    let not_found = || message(404, "The target couldn't be found.");
    match (method.as_str(), seg.as_slice()) {
        ("GET", ["version"]) => reply(200, json!({"version": s.gitea.version})),
        ("GET", ["user"]) => match s.users.get(&who) {
            Some(u) => reply(200, u.clone()),
            None => not_found(),
        },
        ("GET", ["users", login, "keys"]) => {
            if !s.users.contains_key(*login) {
                return not_found();
            }
            let fp = query.get("fingerprint");
            let list: Vec<Value> = (s.gitea.keys.get(*login).into_iter().flatten())
                .filter(|k| fp.is_none_or(|f| k["fingerprint"] == f.as_str()))
                .cloned()
                .collect();
            paged(s, list, query, path)
        }
        ("GET", ["repos", o, r]) => {
            let repo = format!("{o}/{r}");
            let Some(body) = visible(s, &repo, &who).cloned() else {
                return not_found();
            };
            let level = rank(&s.gitea_role(&repo, &who));
            let mut body = body;
            body["permissions"] =
                json!({"admin": level >= 3, "push": level >= 2, "pull": level >= 1});
            reply(200, body)
        }
        ("GET", ["repos", o, r, "collaborators", u, "permission"]) => {
            let repo = format!("{o}/{r}");
            if visible(s, &repo, &who).is_none() {
                return not_found();
            }
            let Some(target) = s.users.get(*u).cloned() else {
                return message(404, &format!("user does not exist [name: {u}]"));
            };
            if *u != who && rank(&s.gitea_role(&repo, &who)) < 3 {
                return message(
                    403,
                    "Only admins can query all permissions, repo admins can query all repo permissions, collaborators can query only their own",
                );
            }
            let role = s.gitea_role(&repo, u);
            reply(
                200,
                json!({"permission": role, "role_name": role, "user": target}),
            )
        }
        // TS1: a collaborator (write or above) lists the others as user objects, no role; a
        // reader of a public repository is refused.
        ("GET", ["repos", o, r, "collaborators"]) => {
            let repo = format!("{o}/{r}");
            if visible(s, &repo, &who).is_none() {
                return not_found();
            }
            if rank(&s.gitea_role(&repo, &who)) < 2 {
                return message(403, "token does not have the required permission");
            }
            let list: Vec<Value> = (s.roles.iter())
                .filter(|((name, _), _)| *name == repo)
                .map(|((_, login), _)| {
                    s.users
                        .get(login)
                        .cloned()
                        .unwrap_or(json!({"login": login}))
                })
                .collect();
            paged(s, list, query, path)
        }
        // T99-002: everyone who can push, the organisation's teams included; no pages.
        ("GET", ["repos", o, r, "assignees"]) => {
            let repo = format!("{o}/{r}");
            if visible(s, &repo, &who).is_none() {
                return not_found();
            }
            let list: Vec<&Value> = (s.users.iter())
                .filter(|(login, _)| {
                    let team = |t: &Team| {
                        t.org == *o && rank(&t.permission) >= 2 && t.members.contains(login)
                    };
                    rank(&s.gitea_role(&repo, login)) >= 2 || s.gitea.teams.iter().any(team)
                })
                .map(|(_, user)| user)
                .collect();
            reply(200, json!(list))
        }
        ("GET", ["repos", o, r, "issues"]) => {
            let repo = format!("{o}/{r}");
            if visible(s, &repo, &who).is_none() {
                return not_found();
            }
            let since = match query.get("since") {
                None => None,
                Some(t) => match parse_time(t) {
                    Some(t) => Some(t),
                    None => {
                        return message(
                            422,
                            &format!(
                                "parsing time \"{t}\" as \"2006-01-02T15:04:05Z07:00\": cannot parse"
                            ),
                        );
                    }
                },
            };
            let state = query.get("state").map_or("open", String::as_str);
            let kind = query.get("type").map_or("", String::as_str);
            let time = |i: &Value, k: &str| i[k].as_str().and_then(parse_time).unwrap_or(0);
            let mut list: Vec<Value> = (s.issues.get(&repo).into_iter().flatten())
                .filter(|i| !matches!(state, "open" | "closed") || i["state"] == state)
                .filter(|i| match kind {
                    "issues" => i.get("pull_request").is_none(),
                    "pulls" => i.get("pull_request").is_some(),
                    _ => true,
                })
                .filter(|i| since.is_none_or(|t| time(i, "updated_at") >= t))
                .cloned()
                .collect();
            list.sort_by_key(|i| std::cmp::Reverse(time(i, "created_at")));
            for i in &mut list {
                if i["_conversion_error"] == true {
                    *i = json!({});
                }
            }
            paged(s, list, query, path)
        }
        ("GET", ["repos", o, r, "pulls"]) => {
            let repo = format!("{o}/{r}");
            if visible(s, &repo, &who).is_none() {
                return not_found();
            }
            let state = query.get("state").map_or("open", String::as_str);
            let mut list: Vec<Value> = (s.pulls.iter())
                .filter(|((r, _), p)| *r == repo && (state == "all" || p["state"] == state))
                .map(|(_, p)| p.clone())
                .collect();
            list.sort_by_key(|p| {
                std::cmp::Reverse(p["updated_at"].as_str().and_then(parse_time).unwrap_or(0))
            });
            paged(s, list, query, path)
        }
        ("GET", ["repos", o, r, "pulls", n]) => {
            let repo = format!("{o}/{r}");
            if visible(s, &repo, &who).is_none() {
                return not_found();
            }
            match s.pulls.get(&(repo, n.parse().unwrap_or(0))) {
                Some(p) => reply(200, p.clone()),
                None => not_found(),
            }
        }
        ("POST", ["repos", o, r, "issues"]) => {
            let repo = format!("{o}/{r}");
            if visible(s, &repo, &who).is_none() {
                return not_found();
            }
            let root = s.gitea.root_url.clone();
            open_issue(s, &repo, &who, &root, body)
        }
        ("PATCH", ["repos", o, r, "issues", n]) => {
            let repo = format!("{o}/{r}");
            if visible(s, &repo, &who).is_none() {
                return not_found();
            }
            let number: u64 = n.parse().unwrap_or(0);
            let change: Value = serde_json::from_str(body).unwrap_or(Value::Null);
            let Some(item) = (s.issues.get_mut(&repo).into_iter().flatten())
                .find(|i| i["number"] == number && i["_conversion_error"] != true)
            else {
                return not_found();
            };
            if let Some(state) = change.get("state") {
                item["state"] = state.clone();
            }
            // Gitea answers 201 to this PATCH (its swagger).
            reply(201, item.clone())
        }
        ("POST", ["repos", o, r, "issues", n, "comments"]) => {
            let repo = format!("{o}/{r}");
            if visible(s, &repo, &who).is_none() {
                return not_found();
            }
            let number: u64 = n.parse().unwrap_or(0);
            let exists = (s.issues.get(&repo).into_iter().flatten()).any(|i| i["number"] == number);
            let text = serde_json::from_str::<Value>(body)
                .ok()
                .and_then(|v| v["body"].as_str().map(str::to_owned));
            match (exists, text) {
                (true, Some(text)) => {
                    s.comments.push((repo, number, text.clone()));
                    reply(
                        201,
                        json!({"id": s.comments.len(), "body": text, "user": {"login": who}}),
                    )
                }
                (false, _) => not_found(),
                (true, None) => message(422, "[Body]: Required"),
            }
        }
        ("GET", ["orgs", org, "teams", "search"]) => {
            if !is_org_member(s, org, &who) {
                return message(403, "Must be an organization member");
            }
            let q = query.get("q").map_or(String::new(), |q| q.to_lowercase());
            let data: Vec<Value> = (s.gitea.teams.iter())
                .filter(|t| t.org == *org && t.name.to_lowercase().contains(&q))
                .map(|t| {
                    json!({"id": t.id, "name": t.name, "permission": t.permission,
                               "organization": {"login": t.org}})
                })
                .collect();
            reply(200, json!({"ok": true, "data": data}))
        }
        ("GET", ["teams", id, "members", u]) => {
            let Some(team) = (s.gitea.teams.iter()).find(|t| id.parse() == Ok(t.id)) else {
                return not_found();
            };
            if !is_org_member(s, &team.org, &who) {
                return message(403, "Must be an organization member");
            }
            match (team.members.iter().any(|m| m == u), s.users.get(*u)) {
                (true, Some(user)) => reply(200, user.clone()),
                _ => not_found(),
            }
        }
        ("GET", [kind @ ("orgs" | "users"), owner, "repos"]) => {
            let org = *kind == "orgs";
            if (org && !is_org(s, owner)) || (!org && !s.users.contains_key(*owner)) {
                return not_found();
            }
            let want = if org { "Organization" } else { "User" };
            let list: Vec<Value> = (s.repos.iter())
                .filter(|(_, r)| r["owner"]["login"] == *owner && r["owner"]["type"] == want)
                .filter(|(name, _)| rank(&s.gitea_role(name, &who)) > 0)
                .map(|(_, r)| r.clone())
                .collect();
            paged(s, list, query, path)
        }
        _ => not_found(),
    }
}

/// `/{owner}/{repo}.git/…` → (`owner/repo`, the path below the repository).
fn git_path(path: &str) -> Option<String> {
    let seg: Vec<&str> = path.trim_start_matches('/').splitn(3, '/').collect();
    match seg.as_slice() {
        [o, r, _] if !o.is_empty() && r.len() > 4 && r.ends_with(".git") => {
            Some(format!("{o}/{}", &r[..r.len() - 4]))
        }
        _ => None,
    }
}

/// Gitea's Basic rule (`services/auth/basic.go`): the password is the token unless it is empty
/// or `x-oauth-basic`, then the user name is.
fn basic_token(headers: &HeaderMap) -> Option<String> {
    let value = header(headers, "authorization")?;
    let (word, b64) = value.split_once(' ')?;
    if !word.eq_ignore_ascii_case("basic") {
        return None;
    }
    let raw = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .ok()?;
    let text = String::from_utf8(raw).ok()?;
    let (user, password) = text.split_once(':').unwrap_or((&text, ""));
    Some(if password.is_empty() || password == "x-oauth-basic" {
        user.to_owned()
    } else {
        password.to_owned()
    })
}

fn git_unauthorized() -> Response {
    let mut r = (StatusCode::UNAUTHORIZED, "Unauthorized\n").into_response();
    r.headers_mut().insert(
        "www-authenticate",
        HeaderValue::from_static("Basic realm=\"Gitea\""),
    );
    r
}

async fn handle(
    Ax(state): Ax<Shared>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let text = String::from_utf8_lossy(&body).into_owned();
    let path = uri.path().to_owned();
    let query: BTreeMap<String, String> = uri.query().map(form).unwrap_or_default();
    let git = {
        let mut s = state.lock().expect("fake forge state");
        let decided = decide(&mut s, &method, &uri, &path, &query, &headers, &text);
        if let Err(response) = &decided {
            record(&mut s, &method, &uri, &headers, &text, response.status());
        }
        decided
    };
    let mut response = match git {
        Err(response) => return response,
        Ok((root, login)) => {
            git_http::run(&root, &login, &method, &uri, &headers, body.to_vec()).await
        }
    };
    let mut s = state.lock().expect("fake forge state");
    // The pack data is binary: the log keeps its length only.
    let note = format!("<{} bytes>", body.len());
    record(&mut s, &method, &uri, &headers, &note, response.status());
    drop(s);
    response
        .headers_mut()
        .entry("cache-control")
        .or_insert(HeaderValue::from_static("no-cache"));
    response
}

fn record(
    s: &mut State,
    method: &Method,
    uri: &Uri,
    headers: &HeaderMap,
    body: &str,
    status: StatusCode,
) {
    s.seen.push(Seen {
        method: method.to_string(),
        uri: uri.to_string(),
        status: status.as_u16(),
        if_none_match: header(headers, "if-none-match"),
        authorization: header(headers, "authorization"),
        accept: header(headers, "accept"),
        api_version: None,
        body: body.to_owned(),
    });
}

/// Answers the request under the lock (`Err`), or says the git child must run (`Ok`: the
/// repository root and the authenticated login).
#[allow(clippy::result_large_err)] // a fixture: the answer is built once per request
fn decide(
    s: &mut State,
    method: &Method,
    uri: &Uri,
    path: &str,
    query: &BTreeMap<String, String>,
    headers: &HeaderMap,
    body: &str,
) -> Result<(std::path::PathBuf, String), Response> {
    if let Some(to) = &s.gitea.redirect_everything_to {
        let pq = uri.path_and_query().map_or("/", |p| p.as_str());
        return Err(redirect(
            StatusCode::FOUND,
            &format!("{}{pq}", to.trim_end_matches('/')),
        ));
    }
    if let Some((status, retry)) = s.throttle {
        let mut r = message(status, "Too Many Requests");
        if let Some(secs) = retry {
            r.headers_mut()
                .insert("retry-after", HeaderValue::from(secs));
        }
        return Err(r);
    }
    let answer = match (method.as_str(), path) {
        ("GET", "/.well-known/openid-configuration") => discovery(s),
        ("GET", "/login/oauth/authorize") => authorize(s, query),
        ("POST", "/login/oauth/access_token") => access_token(s, headers, body),
        _ if path == "/api/v1" || path.starts_with("/api/v1/") => {
            api(s, method, path, query, headers, body)
        }
        _ => match (git_path(path), s.gitea.git_root.clone()) {
            (Some(repo), Some(root)) => {
                let Some(token) = basic_token(headers) else {
                    return Err(git_unauthorized());
                };
                let Some(login) = s.tokens.get(&token).cloned() else {
                    return Err(git_unauthorized());
                };
                let push = path.ends_with("/git-receive-pack")
                    || query
                        .get("service")
                        .is_some_and(|v| v == "git-receive-pack");
                let need = if push {
                    "write:repository"
                } else {
                    "read:repository"
                };
                let scope = s.gitea.scopes.get(&token).cloned().unwrap_or_default();
                if !scope_allows(&scope, need) {
                    return Err((
                        StatusCode::FORBIDDEN,
                        format!("token does not have at least one of required scope(s), required=[{need}], token scope={scope}\n"),
                    )
                        .into_response());
                }
                let _ = repo;
                return Ok((root, login));
            }
            _ => message(404, "Not Found"),
        },
    };
    Err(answer)
}

/// The Gitea routes over `state`: one fallback handler (see the module's text).
pub(crate) fn router(state: Arc<Mutex<State>>) -> Router {
    Router::new().fallback(handle).with_state(state)
}

const LEAF_PEM: &[u8] = include_bytes!("../../hae-tools/tests/fixtures/tls-localhost.pem");
const LEAF_KEY: &[u8] = include_bytes!("../../hae-tools/tests/fixtures/tls-localhost.key");

fn acceptor() -> tokio_rustls::TlsAcceptor {
    use tokio_rustls::rustls::ServerConfig;
    use tokio_rustls::rustls::pki_types::pem::PemObject;
    use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};
    let certs = CertificateDer::pem_slice_iter(LEAF_PEM)
        .collect::<Result<Vec<_>, _>>()
        .expect("fixture leaf");
    let key = PrivateKeyDer::from_pem_slice(LEAF_KEY).expect("fixture key");
    let provider = tokio_rustls::rustls::crypto::CryptoProvider::get_default()
        .cloned()
        .unwrap_or_else(|| Arc::new(tokio_rustls::rustls::crypto::aws_lc_rs::default_provider()));
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("protocol versions")
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .expect("fixture certificate");
    tokio_rustls::TlsAcceptor::from(Arc::new(config))
}

/// Serves `app` over TLS on `listener` until the task is aborted (its connections with it).
pub(crate) async fn serve_tls(listener: tokio::net::TcpListener, app: Router) {
    let acceptor = acceptor();
    let mut conns = tokio::task::JoinSet::new();
    while let Ok((stream, _)) = listener.accept().await {
        let (acceptor, app) = (acceptor.clone(), app.clone());
        conns.spawn(async move {
            let Ok(stream) = acceptor.accept(stream).await else {
                return;
            };
            let service = hyper_util::service::TowerToHyperService::new(app);
            let _ = hyper::server::conn::http1::Builder::new()
                .serve_connection(hyper_util::rt::TokioIo::new(stream), service)
                .await;
        });
        while conns.try_join_next().is_some() {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_with_offsets() {
        assert_eq!(parse_time("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_time("2026-12-10T10:00:00+01:00"),
            parse_time("2026-12-10T09:00:00Z")
        );
        assert_eq!(
            parse_time("2026-12-10T09:00:00.123-00:30"),
            parse_time("2026-12-10T09:30:00Z")
        );
        assert_eq!(parse_time("2000-03-01T00:00:00Z"), Some(951_868_800));
        for bad in [
            "",
            "yesterday",
            "2026-12-10 09:00:00Z",
            "2026-12-10T09:00:00",
            "2026-13-01T00:00:00Z",
        ] {
            assert_eq!(parse_time(bad), None, "{bad}");
        }
    }

    #[test]
    fn scopes_as_gitea_reads_them() {
        assert!(scope_allows("", "write:repository"));
        assert!(scope_allows("read:user nonsense", "write:repository"));
        assert!(scope_allows("all", "write:issue"));
        assert!(scope_allows("write:issue", "read:issue"));
        assert!(scope_allows("read:user,read:issue", "read:issue"));
        assert!(!scope_allows("read:issue", "write:issue"));
        assert!(!scope_allows(
            "read:user read:repository",
            "write:repository"
        ));
    }

    #[test]
    fn pkce_and_fingerprint() {
        // RFC 7636 appendix B.
        assert_eq!(
            s256("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        assert_eq!(
            ssh_fingerprint(ALICE_KEY).as_deref(),
            Some(ALICE_FINGERPRINT)
        );
    }

    /// `ssh-keygen -lf` of [`ALICE_KEY`].
    const ALICE_FINGERPRINT: &str = "SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU";
}
