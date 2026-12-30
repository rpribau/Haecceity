//! The GitHub flavour: the route table and handlers of the fake GitHub (TK3), unchanged by GT1
//! except for living in their own file.

use std::collections::{BTreeMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::State as Ax;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use serde_json::{Value, json};

use crate::{
    ALICE_TOKEN, BOB_TOKEN, CLIENT_ID, DEVICE_TOKEN, Gitea, LIMIT, REFRESH_TOKEN, ROUTES, Seen,
    Shared, State, encode_form, form, header, message, open_issue, reply,
};

fn issue(number: u64, title: &str, state: &str, updated: &str, extra: Value) -> Value {
    let mut v = json!({
        "number": number,
        "title": title,
        "body": format!("Body of {title}."),
        "state": state,
        "labels": [{"name": "team"}],
        "assignees": [{"login": "alice"}],
        "milestone": null,
        "updated_at": updated,
        "html_url": format!("https://github.com/acme/billing/issues/{number}"),
        "user": {"login": "alice"},
    });
    if let (Some(o), Some(e)) = (v.as_object_mut(), extra.as_object()) {
        o.extend(e.clone());
    }
    v
}

impl Default for State {
    fn default() -> Self {
        let pr = |n: u64, merged: Option<&str>| {
            json!({"pull_request": {
                "url": format!("https://api.github.com/repos/acme/billing/pulls/{n}"),
                "html_url": format!("https://github.com/acme/billing/pull/{n}"),
                "merged_at": merged,
            }})
        };
        let issues = vec![
            issue(
                1,
                "Invoices round wrong",
                "open",
                "2026-12-10T09:00:00Z",
                json!({}),
            ),
            issue(
                2,
                "Export to CSV",
                "closed",
                "2026-12-11T09:00:00Z",
                json!({}),
            ),
            issue(
                3,
                "Fix rounding",
                "closed",
                "2026-12-12T09:00:00Z",
                pr(3, Some("2026-12-12T09:00:00Z")),
            ),
            issue(
                4,
                "Retry webhooks",
                "open",
                "2026-12-13T09:00:00Z",
                json!({}),
            ),
            issue(
                5,
                "Webhook retries",
                "open",
                "2026-12-14T09:00:00Z",
                pr(5, None),
            ),
        ];
        let mut pulls = BTreeMap::new();
        pulls.insert(
            ("acme/billing".to_owned(), 3),
            json!({"number": 3, "merged": true, "merged_at": "2026-12-12T09:00:00Z",
                   "head": {"ref": "fix/rounding"}, "body": "Closes #1. Also fixes #7."}),
        );
        pulls.insert(
            ("acme/billing".to_owned(), 5),
            json!({"number": 5, "merged": false, "merged_at": null,
                   "head": {"ref": "feat/retries"}, "body": "Resolves acme/billing#4"}),
        );
        let key = |r: &str, l: &str| (r.to_owned(), l.to_owned());
        State {
            tokens: BTreeMap::from([
                (ALICE_TOKEN.to_owned(), "alice".to_owned()),
                (BOB_TOKEN.to_owned(), "bob".to_owned()),
            ]),
            users: BTreeMap::from([
                (
                    "alice".to_owned(),
                    json!({"login": "alice", "id": 101, "name": "Alice A."}),
                ),
                (
                    "bob".to_owned(),
                    json!({"login": "bob", "id": 102, "name": null}),
                ),
            ]),
            signing_keys: BTreeMap::from([(
                "alice".to_owned(),
                vec![
                    json!({"id": 7, "title": "laptop", "created_at": "2026-12-01T00:00:00Z",
                    "key": "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl"}),
                ],
            )]),
            repos: BTreeMap::from([(
                "acme/billing".to_owned(),
                json!({"id": 900, "name": "billing", "full_name": "acme/billing",
                       "owner": {"login": "acme", "type": "Organization"},
                       "organization": {"login": "acme"},
                       "default_branch": "main", "has_issues": true, "size": 312}),
            )]),
            roles: BTreeMap::from([
                (key("acme/billing", "alice"), "admin".to_owned()),
                (key("acme/billing", "bob"), "read".to_owned()),
                (key("acme/billing", "carol"), "maintain".to_owned()),
                (key("acme/billing", "dave"), "write".to_owned()),
                (key("acme/billing", "erin"), "triage".to_owned()),
            ]),
            memberships: BTreeMap::from([(
                key("acme/leads", "alice"),
                json!({"role": "maintainer", "state": "active"}),
            )]),
            issues: BTreeMap::from([("acme/billing".to_owned(), issues)]),
            pulls,
            comments: Vec::new(),
            client_id: CLIENT_ID.to_owned(),
            device_script: VecDeque::new(),
            interval: 0,
            expiring: false,
            issued: 0,
            refresh_token: REFRESH_TOKEN.to_owned(),
            remaining: LIMIT,
            reset: 2_000_000_000,
            throttle: None,
            forbid: None,
            redirect_user: None,
            latest: (302, "https://github.com/acme/billing/releases".to_owned()),
            installer: None,
            gitea: Gitea::default(),
            seen: Vec::new(),
        }
    }
}

/// The OAuth endpoints: JSON with `Accept: application/json`, a form body otherwise (GitHub's
/// default).
fn oauth_reply(headers: &HeaderMap, body: Value) -> Response {
    let wants_json = header(headers, "accept").is_some_and(|a| a.contains("json"));
    if wants_json {
        return reply(200, body);
    }
    let pairs = body
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, v)| (k, v.as_str().map_or_else(|| v.to_string(), str::to_owned)));
    (StatusCode::OK, encode_form(pairs)).into_response()
}

fn device_code(s: &mut State, headers: &HeaderMap, body: &str) -> Response {
    let f = form(body);
    if f.get("client_id") != Some(&s.client_id) {
        return oauth_reply(headers, json!({"error": "incorrect_client_credentials"}));
    }
    oauth_reply(
        headers,
        json!({"device_code": "dc-1", "user_code": "WDJB-MJHT",
               "verification_uri": "https://github.com/login/device",
               "expires_in": 900, "interval": s.interval}),
    )
}

fn token(s: &mut State, headers: &HeaderMap, body: &str) -> Response {
    let f = form(body);
    if f.get("client_id") != Some(&s.client_id) {
        return oauth_reply(headers, json!({"error": "incorrect_client_credentials"}));
    }
    match f.get("grant_type").map(String::as_str) {
        Some("urn:ietf:params:oauth:grant-type:device_code") => {
            if f.get("device_code").map(String::as_str) != Some("dc-1") {
                return oauth_reply(headers, json!({"error": "incorrect_device_code"}));
            }
            if let Some(error) = s.device_script.pop_front() {
                let mut body = json!({"error": error});
                if error == "slow_down" {
                    s.interval += 5;
                    body["interval"] = json!(s.interval);
                }
                return oauth_reply(headers, body);
            }
        }
        Some("refresh_token") => {
            if f.get("refresh_token") != Some(&s.refresh_token) {
                return oauth_reply(headers, json!({"error": "bad_refresh_token"}));
            }
        }
        _ => return oauth_reply(headers, json!({"error": "unsupported_grant_type"})),
    }
    s.issued += 1;
    let access = if s.issued == 1 {
        DEVICE_TOKEN.to_owned()
    } else {
        format!("{DEVICE_TOKEN}-{}", s.issued)
    };
    s.tokens.insert(access.clone(), "alice".to_owned());
    let mut body =
        json!({"access_token": access, "token_type": "bearer", "scope": "repo,read:org"});
    if s.expiring {
        s.refresh_token = format!("{REFRESH_TOKEN}-{}", s.issued);
        body["expires_in"] = json!(28_800);
        body["refresh_token"] = json!(s.refresh_token);
        body["refresh_token_expires_in"] = json!(15_811_200);
    }
    oauth_reply(headers, body)
}

/// A strong `ETag` of a body (the fake's own hash; GitHub's is opaque too).
fn etag(body: &Value) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    body.to_string().hash(&mut h);
    format!("\"{:016x}\"", h.finish())
}

/// A JSON answer with `ETag`, 304 when `If-None-Match` matches (not charged), rate-limit
/// headers, and an optional `Link`.
fn cached(s: &mut State, headers: &HeaderMap, body: Value, link: Option<String>) -> Response {
    let tag = etag(&body);
    let not_modified = header(headers, "if-none-match").is_some_and(|v| v == tag);
    if !not_modified {
        s.remaining = s.remaining.saturating_sub(1);
    }
    let mut response = if not_modified {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        reply(200, body)
    };
    let h = response.headers_mut();
    h.insert("etag", HeaderValue::from_str(&tag).expect("etag"));
    if let Some(link) = link {
        h.insert("link", HeaderValue::from_str(&link).expect("link"));
    }
    response
}

fn limits(s: &State, response: &mut Response) {
    let h = response.headers_mut();
    for (name, value) in [
        ("x-ratelimit-limit", LIMIT.to_string()),
        ("x-ratelimit-remaining", s.remaining.to_string()),
        (
            "x-ratelimit-used",
            (LIMIT - s.remaining.min(LIMIT)).to_string(),
        ),
        ("x-ratelimit-reset", s.reset.to_string()),
        ("x-ratelimit-resource", "core".to_owned()),
    ] {
        h.insert(name, HeaderValue::from_str(&value).expect("header"));
    }
}

/// The login behind `Authorization: Bearer <token>` (or `token <token>`).
/// `Err` for a token the fake does not know.
fn caller(s: &State, headers: &HeaderMap) -> Result<Option<String>, ()> {
    let Some(value) = header(headers, "authorization") else {
        return Ok(None);
    };
    let token = value
        .strip_prefix("Bearer ")
        .or_else(|| value.strip_prefix("token "))
        .unwrap_or("");
    match s.tokens.get(token) {
        Some(login) => Ok(Some(login.clone())),
        None => Err(()),
    }
}

fn api(
    s: &mut State,
    method: &Method,
    uri: &axum::http::Uri,
    headers: &HeaderMap,
    body: &str,
    base: &str,
) -> Response {
    if let Some((status, retry)) = s.throttle {
        let mut r = message(status, "API rate limit exceeded");
        if let Some(secs) = retry {
            r.headers_mut()
                .insert("retry-after", HeaderValue::from(secs));
        }
        s.remaining = 0;
        return r;
    }
    if let Some(text) = &s.forbid {
        return message(403, text);
    }
    let who = match caller(s, headers) {
        Ok(who) => who,
        Err(()) => return message(401, "Bad credentials"),
    };
    let segments: Vec<&str> = uri.path().trim_matches('/').split('/').collect();
    let query: BTreeMap<String, String> = uri.query().map(form).unwrap_or_default();
    // Signing keys are public; everything else wants a token.
    if let ["users", login, "ssh_signing_keys"] = segments.as_slice() {
        let keys = s.signing_keys.get(*login).cloned().unwrap_or_default();
        return cached(s, headers, Value::Array(keys), None);
    }
    let Some(who) = who else {
        return message(401, "Requires authentication");
    };
    match (method.as_str(), segments.as_slice()) {
        ("GET", ["user"]) => {
            if let Some(to) = &s.redirect_user {
                let mut r = StatusCode::MOVED_PERMANENTLY.into_response();
                r.headers_mut()
                    .insert("location", HeaderValue::from_str(to).expect("location"));
                return r;
            }
            let user = s.users.get(&who).cloned().unwrap_or(json!({"login": who}));
            cached(s, headers, user, None)
        }
        ("GET", ["repos", o, r]) => match s.repos.get(&format!("{o}/{r}")).cloned() {
            Some(repo) => cached(s, headers, repo, None),
            None => message(404, "Not Found"),
        },
        ("GET", ["repos", o, r, "collaborators", u, "permission"]) => {
            let repo = format!("{o}/{r}");
            if !s.repos.contains_key(&repo) {
                return message(404, "Not Found");
            }
            match s.roles.get(&(repo, (*u).to_owned())).cloned() {
                Some(role) => {
                    // The legacy field: `maintain` reads `write`, `triage` reads `read`.
                    let legacy = match role.as_str() {
                        "maintain" => "write",
                        "triage" => "read",
                        other => other,
                    };
                    let body =
                        json!({"permission": legacy, "role_name": role, "user": {"login": u}});
                    cached(s, headers, body, None)
                }
                None => message(404, &format!("{u} is not a user")),
            }
        }
        // TS1: listed only to a caller with push access (GitHub's rule), from `roles`.
        ("GET", ["repos", o, r, "collaborators"]) => {
            let repo = format!("{o}/{r}");
            if !s.repos.contains_key(&repo) {
                return message(404, "Not Found");
            }
            let own = s
                .roles
                .get(&(repo.clone(), who.clone()))
                .map(String::as_str);
            if !matches!(own, Some("write" | "maintain" | "admin")) {
                return message(
                    403,
                    "Must have push access to view repository collaborators.",
                );
            }
            let list: Vec<Value> = (s.roles.iter())
                .filter(|((name, _), _)| *name == repo)
                .map(|((_, login), role)| json!({"login": login, "role_name": role}))
                .collect();
            paged(s, headers, list, &query, uri, base)
        }
        ("GET", ["orgs", org, "teams", team, "memberships", login]) => {
            match s
                .memberships
                .get(&(format!("{org}/{team}"), (*login).to_owned()))
                .cloned()
            {
                Some(m) => cached(s, headers, m, None),
                None => message(404, "Not Found"),
            }
        }
        ("GET", ["repos", o, r, "issues"]) => {
            let repo = format!("{o}/{r}");
            let Some(all) = s.issues.get(&repo).cloned() else {
                return message(404, "Not Found");
            };
            let since = query.get("since").cloned().unwrap_or_default();
            let state = query.get("state").map_or("open", String::as_str);
            let list: Vec<Value> = all
                .into_iter()
                .filter(|i| i["updated_at"].as_str().unwrap_or("") >= since.as_str())
                .filter(|i| state == "all" || i["state"] == state)
                .collect();
            paged(s, headers, list, &query, uri, base)
        }
        // TKL: an organization's repositories (404 for an owner that is no organization) and a
        // user's own; `s.repos` in key order, `owner.type` telling the two apart.
        ("GET", [kind @ ("orgs" | "users"), owner, "repos"]) => {
            let want = if *kind == "orgs" {
                "Organization"
            } else {
                "User"
            };
            let list: Vec<Value> = (s.repos.values())
                .filter(|r| r["owner"]["login"] == *owner && r["owner"]["type"] == want)
                .cloned()
                .collect();
            if list.is_empty() && *kind == "orgs" {
                return message(404, "Not Found");
            }
            paged(s, headers, list, &query, uri, base)
        }
        ("GET", ["repos", o, r, "pulls", n]) => {
            let key = (format!("{o}/{r}"), n.parse().unwrap_or(0));
            match s.pulls.get(&key).cloned() {
                Some(p) => cached(s, headers, p, None),
                None => message(404, "Not Found"),
            }
        }
        ("POST", ["repos", o, r, "issues"]) => {
            let repo = format!("{o}/{r}");
            if !s.repos.contains_key(&repo) {
                return message(404, "Not Found");
            }
            s.remaining = s.remaining.saturating_sub(1);
            open_issue(s, &repo, &who, "https://github.com/", body)
        }
        ("PATCH", ["repos", o, r, "issues", n]) => {
            let number: u64 = n.parse().unwrap_or(0);
            let change: Value = serde_json::from_str(body).unwrap_or(Value::Null);
            let Some(item) = s
                .issues
                .get_mut(&format!("{o}/{r}"))
                .and_then(|l| l.iter_mut().find(|i| i["number"] == number))
            else {
                return message(404, "Not Found");
            };
            if let Some(state) = change.get("state") {
                item["state"] = state.clone();
            }
            let item = item.clone();
            s.remaining = s.remaining.saturating_sub(1);
            reply(200, item)
        }
        ("POST", ["repos", o, r, "issues", n, "comments"]) => {
            let repo = format!("{o}/{r}");
            let number: u64 = n.parse().unwrap_or(0);
            let exists = s
                .issues
                .get(&repo)
                .is_some_and(|l| l.iter().any(|i| i["number"] == number));
            let text = serde_json::from_str::<Value>(body)
                .ok()
                .and_then(|v| v["body"].as_str().map(str::to_owned));
            match (exists, text) {
                (true, Some(text)) => {
                    s.comments.push((repo, number, text.clone()));
                    s.remaining = s.remaining.saturating_sub(1);
                    reply(201, json!({"id": s.comments.len(), "body": text}))
                }
                (false, _) => message(404, "Not Found"),
                (true, None) => message(422, "Validation Failed"),
            }
        }
        _ => message(404, "Not Found"),
    }
}

/// One page of `list` as GitHub pages it (`per_page` ≤ 100, default 30; `page` from 1), with a
/// `Link` to the next and last pages.
fn paged(
    s: &mut State,
    headers: &HeaderMap,
    list: Vec<Value>,
    query: &BTreeMap<String, String>,
    uri: &axum::http::Uri,
    base: &str,
) -> Response {
    let per = query
        .get("per_page")
        .and_then(|p| p.parse().ok())
        .unwrap_or(30usize)
        .clamp(1, 100);
    let page = query
        .get("page")
        .and_then(|p| p.parse().ok())
        .unwrap_or(1usize)
        .max(1);
    let last = list.len().div_ceil(per).max(1);
    let chunk: Vec<Value> = list.into_iter().skip((page - 1) * per).take(per).collect();
    let link = (page < last).then(|| {
        let at = |p: usize| {
            let mut q = query.clone();
            q.insert("page".into(), p.to_string());
            let qs = encode_form(q.iter().map(|(k, v)| (k, v.clone())));
            format!("{base}{}?{qs}", uri.path())
        };
        format!(
            "<{}>; rel=\"next\", <{}>; rel=\"last\"",
            at(page + 1),
            at(last)
        )
    });
    cached(s, headers, Value::Array(chunk), link)
}

async fn handle(
    Ax((state, base)): Ax<(Shared, Arc<String>)>,
    method: Method,
    uri: axum::http::Uri,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let body = String::from_utf8_lossy(&body).into_owned();
    let mut s = state.lock().expect("fake forge state");
    let mut response = match uri.path() {
        "/login/device/code" => device_code(&mut s, &headers, &body),
        "/login/oauth/access_token" => token(&mut s, &headers, &body),
        path if path.ends_with("/releases/latest") => {
            let mut r = StatusCode::from_u16(s.latest.0)
                .expect("status")
                .into_response();
            if let Ok(to) = HeaderValue::from_str(&s.latest.1) {
                r.headers_mut().insert("location", to);
            }
            r
        }
        path if path.ends_with("/install.sh") => match &s.installer {
            Some(script) => script.clone().into_response(),
            None => StatusCode::NOT_FOUND.into_response(),
        },
        _ => {
            let mut r = api(&mut s, &method, &uri, &headers, &body, &base);
            limits(&s, &mut r);
            r
        }
    };
    let seen = Seen {
        method: method.to_string(),
        uri: uri.to_string(),
        status: response.status().as_u16(),
        if_none_match: header(&headers, "if-none-match"),
        authorization: header(&headers, "authorization"),
        accept: header(&headers, "accept"),
        api_version: header(&headers, "x-github-api-version"),
        body,
    };
    s.seen.push(seen);
    response
        .headers_mut()
        .entry("content-type")
        .or_insert(HeaderValue::from_static("application/json; charset=utf-8"));
    response
}

/// The router of [`ROUTES`] over `state`; `base` is the server's own URL (for `Link`).
pub fn router_with(state: Arc<Mutex<State>>, base: String) -> Router {
    let shared = (state, Arc::new(base));
    ROUTES
        .iter()
        .fold(Router::new(), |r, (method, path)| match *method {
            "GET" => r.route(path, get(handle)),
            "POST" => r.route(path, post(handle)),
            "PATCH" => r.route(path, patch(handle)),
            other => unreachable!("method {other}"),
        })
        .with_state(shared)
}

/// The router of [`ROUTES`] over the default data.
pub fn router() -> Router {
    router_with(Arc::default(), String::new())
}
