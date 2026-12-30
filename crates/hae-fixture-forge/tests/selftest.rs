//! The fake forge serves its route table with GitHub's shapes: auth, `ETag`/304 uncharged,
//! pagination, rate-limit headers, throttling, the device flow and `down()`.

use hae_fixture_forge::{ALICE_TOKEN, CLIENT_ID, FakeForge, LIMIT, ROUTES};

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
}

#[tokio::test]
async fn every_route_is_served() {
    let forge = FakeForge::start().await;
    let client = client();
    // Two pages of the web, not of the API: the newest release's address, and a file.
    let page = |path: &str| path.ends_with("/latest") || path.ends_with("/install.sh");
    for (method, path) in ROUTES.iter().filter(|(_, path)| !page(path)) {
        let path = path
            .replace("{login}", "alice")
            .replace("{owner}", "acme")
            .replace("{repo}", "billing")
            .replace("{username}", "alice")
            .replace("{org}", "acme")
            .replace("{team}", "leads")
            .replace("{number}", "3");
        let url = format!("{}{path}", forge.url());
        let method = reqwest::Method::from_bytes(method.as_bytes()).unwrap();
        let mut request = client
            .request(method, &url)
            .bearer_auth(ALICE_TOKEN)
            .header("accept", "application/json");
        if path.starts_with("/login/") {
            request = request
                .header("content-type", "application/x-www-form-urlencoded")
                .body(format!(
                    "client_id={CLIENT_ID}&device_code=dc-1&grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code"
                ));
        } else if path.ends_with("/comments") || path.ends_with("/issues/3") {
            request = request.body(r#"{"body":"hi","state":"closed"}"#);
        } else if path.ends_with("/issues") {
            request = request.body(r#"{"title":"hi"}"#);
        }
        let response = request.send().await.unwrap();
        let status = response.status().as_u16();
        let body: serde_json::Value = response.json().await.unwrap();
        assert!(matches!(status, 200 | 201), "{url}: {status}");
        assert!(body.get("error").is_none(), "{url}: {body}");
    }
    let missing = client
        .get(format!("{}/nowhere", forge.url()))
        .send()
        .await
        .unwrap();
    assert_eq!(missing.status().as_u16(), 404);
}

/// UPDATE.md §2.
#[tokio::test]
async fn the_newest_release_is_a_redirect_and_an_installer_is_text() {
    let forge = FakeForge::start().await;
    let ask = async |method, path| {
        let url = format!("{}{path}", forge.url());
        client().request(method, url).send().await.unwrap()
    };
    let latest = "/acme/billing/releases/latest";
    let answer = ask(reqwest::Method::HEAD, latest).await;
    assert_eq!(answer.status().as_u16(), 302);
    assert_eq!(
        answer.headers()["location"],
        "https://github.com/acme/billing/releases"
    );
    let script = "/acme/billing/refs/tags/v1.2.3/install.sh";
    let get = reqwest::Method::GET;
    assert_eq!(ask(get.clone(), script).await.status().as_u16(), 404);
    forge.with(|s| s.installer = Some("exit 0\n".to_owned()));
    let answer = ask(get, script).await;
    assert_eq!(answer.text().await.unwrap(), "exit 0\n");
}

#[tokio::test]
async fn etag_304_is_not_charged_and_pages_link() {
    let forge = FakeForge::start().await;
    let client = client();
    let url = format!(
        "{}/repos/acme/billing/issues?state=all&per_page=2",
        forge.url()
    );
    let first = client
        .get(&url)
        .bearer_auth(ALICE_TOKEN)
        .send()
        .await
        .unwrap();
    assert_eq!(first.status().as_u16(), 200);
    let tag = first.headers()["etag"].to_str().unwrap().to_owned();
    let link = first.headers()["link"].to_str().unwrap().to_owned();
    assert!(
        link.contains("page=2") && link.contains("rel=\"next\""),
        "{link}"
    );
    let left: u32 = first.headers()["x-ratelimit-remaining"]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(left, LIMIT - 1);
    let again = client
        .get(&url)
        .bearer_auth(ALICE_TOKEN)
        .header("if-none-match", &tag)
        .send()
        .await
        .unwrap();
    assert_eq!(again.status().as_u16(), 304);
    assert_eq!(
        again.headers()["x-ratelimit-remaining"].to_str().unwrap(),
        (LIMIT - 1).to_string()
    );
    // Unauthenticated: refused, except signing keys.
    let anon = client.get(&url).send().await.unwrap();
    assert_eq!(anon.status().as_u16(), 401);
    let keys = client
        .get(format!("{}/users/alice/ssh_signing_keys", forge.url()))
        .send()
        .await
        .unwrap();
    assert_eq!(keys.status().as_u16(), 200);
}

#[tokio::test]
async fn device_flow_answers_form_without_json_accept() {
    let forge = FakeForge::start().await;
    let body = client()
        .post(format!("{}/login/device/code", forge.url()))
        .body(format!("client_id={CLIENT_ID}&scope=repo+read%3Aorg"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(
        body.contains("device_code=dc-1") && body.contains("user_code=WDJB-MJHT"),
        "{body}"
    );
}

#[tokio::test]
async fn throttle_and_down() {
    let forge = FakeForge::start().await;
    forge.with(|s| s.throttle = Some((429, Some(30))));
    let r = client()
        .get(format!("{}/user", forge.url()))
        .bearer_auth(ALICE_TOKEN)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 429);
    assert_eq!(r.headers()["retry-after"], "30");
    assert_eq!(r.headers()["x-ratelimit-remaining"], "0");
    forge.down();
    tokio::task::yield_now().await;
    assert!(
        client()
            .get(format!("{}/user", forge.url()))
            .send()
            .await
            .is_err()
    );
}

// ---------------------------------------------------------------------------------------------
// The Gitea flavour (0.3.1 GT1): one test per row of docs/research/gitea-adapter.md §8.1.

mod gitea {
    use std::collections::BTreeMap;
    use std::path::Path;

    use hae_fixture_forge::{
        FORGEJO_VERSION, FakeForge, GITEA_ACCESS_TOKEN, GITEA_ALICE_TOKEN, GITEA_BOB_TOKEN,
        GITEA_CLIENT_ID, GITEA_REFRESH_TOKEN, GITEA_VERSION, s256, ssh_fingerprint,
    };
    use serde_json::Value;

    use super::client;

    const VERIFIER: &str = "a-verifier-of-the-test-that-is-long-enough-0123456789";
    const SCOPES: &str =
        "read:user read:organization read:issue write:issue read:repository write:repository";

    fn api(forge: &FakeForge, path: &str) -> String {
        format!("{}/api/v1{path}", forge.url())
    }

    async fn get(
        forge: &FakeForge,
        path: &str,
        token: Option<&str>,
    ) -> (u16, reqwest::header::HeaderMap, Value) {
        let mut r = client().get(api(forge, path));
        if let Some(t) = token {
            r = r.bearer_auth(t);
        }
        let r = r.send().await.unwrap();
        let (status, headers) = (r.status().as_u16(), r.headers().clone());
        let body = r.json().await.unwrap_or(Value::Null);
        (status, headers, body)
    }

    fn query_of(location: &str) -> BTreeMap<String, String> {
        let q = location.split_once('?').map_or("", |(_, q)| q);
        reqwest::Url::parse(&format!("http://x/?{q}"))
            .unwrap()
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect()
    }

    /// Plays the browser: the authorize address, and the 303's `Location`.
    async fn authorize(forge: &FakeForge, pairs: &[(&str, &str)]) -> (u16, String) {
        let mut url =
            reqwest::Url::parse(&format!("{}/login/oauth/authorize", forge.url())).unwrap();
        url.query_pairs_mut().extend_pairs(pairs);
        let r = client().get(url).send().await.unwrap();
        let location = r
            .headers()
            .get("location")
            .map(|v| v.to_str().unwrap().to_owned())
            .unwrap_or_default();
        (r.status().as_u16(), location)
    }

    fn pkce(redirect: &str) -> Vec<(&'static str, String)> {
        vec![
            ("client_id", GITEA_CLIENT_ID.to_owned()),
            ("redirect_uri", redirect.to_owned()),
            ("response_type", "code".to_owned()),
            ("code_challenge", s256(VERIFIER)),
            ("code_challenge_method", "S256".to_owned()),
            ("scope", SCOPES.to_owned()),
            ("state", "st-1".to_owned()),
        ]
    }

    async fn exchange(forge: &FakeForge, pairs: &[(&str, &str)]) -> (u16, Value) {
        let r = client()
            .post(format!("{}/login/oauth/access_token", forge.url()))
            .header("content-type", "application/x-www-form-urlencoded")
            .body({
                let mut u = reqwest::Url::parse("http://x/").unwrap();
                u.query_pairs_mut().extend_pairs(pairs);
                u.query().unwrap_or("").to_owned()
            })
            .send()
            .await
            .unwrap();
        (r.status().as_u16(), r.json().await.unwrap())
    }

    async fn code_for(forge: &FakeForge, redirect: &str) -> String {
        let pairs = pkce(redirect);
        let refs: Vec<(&str, &str)> = pairs.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let (status, location) = authorize(forge, &refs).await;
        assert_eq!(status, 303, "{location}");
        query_of(&location)["code"].clone()
    }

    #[tokio::test]
    async fn authorization_code_with_pkce_on_any_loopback_port() {
        let forge = FakeForge::start_gitea().await;
        for port in [51234, 40001] {
            let redirect = format!("http://127.0.0.1:{port}/callback");
            let pairs = pkce(&redirect);
            let refs: Vec<(&str, &str)> = pairs.iter().map(|(k, v)| (*k, v.as_str())).collect();
            let (status, location) = authorize(&forge, &refs).await;
            assert_eq!(status, 303);
            assert!(location.starts_with(&format!("{redirect}?")), "{location}");
            let q = query_of(&location);
            assert_eq!(q["state"], "st-1");
            let code = q["code"].clone();
            // The verifier is checked, and so is the redirect URI's equality.
            let (status, body) = exchange(
                &forge,
                &[
                    ("grant_type", "authorization_code"),
                    ("client_id", GITEA_CLIENT_ID),
                    ("code", &code),
                    ("code_verifier", "not-the-verifier"),
                    ("redirect_uri", &redirect),
                ],
            )
            .await;
            assert_eq!(
                (status, body["error_description"].as_str()),
                (400, Some("failed PKCE code challenge"))
            );
            let (status, body) = exchange(
                &forge,
                &[
                    ("grant_type", "authorization_code"),
                    ("client_id", GITEA_CLIENT_ID),
                    ("code", &code),
                    ("code_verifier", VERIFIER),
                    ("redirect_uri", "http://127.0.0.1:1/callback"),
                ],
            )
            .await;
            assert_eq!(
                (status, body["error_description"].as_str()),
                (400, Some("unexpected redirect URI"))
            );
            let ok = [
                ("grant_type", "authorization_code"),
                ("client_id", GITEA_CLIENT_ID),
                ("code", code.as_str()),
                ("code_verifier", VERIFIER),
                ("redirect_uri", redirect.as_str()),
            ];
            let (status, body) = exchange(&forge, &ok).await;
            assert_eq!(status, 200, "{body}");
            let access = body["access_token"].as_str().unwrap();
            assert!(
                access.starts_with(GITEA_ACCESS_TOKEN) && access.split('.').count() == 3,
                "{access}"
            );
            assert!(
                body["refresh_token"]
                    .as_str()
                    .unwrap()
                    .starts_with(GITEA_REFRESH_TOKEN)
            );
            assert_eq!(
                (body["token_type"].as_str(), body["expires_in"].as_u64()),
                (Some("bearer"), Some(3600))
            );
            assert!(
                body.get("scope").is_none() && body.get("refresh_token_expires_in").is_none(),
                "{body}"
            );
            // Single use.
            let (status, body) = exchange(&forge, &ok).await;
            assert_eq!(
                (status, body["error"].as_str()),
                (400, Some("unauthorized_client"))
            );
            let (status, _, me) = get(&forge, "/user", Some(access)).await;
            assert_eq!((status, me["login"].as_str()), (200, Some("alice")));
        }
    }

    #[tokio::test]
    async fn pkce_is_required_and_the_redirect_rule_holds() {
        let forge = FakeForge::start_gitea().await;
        let redirect = "http://127.0.0.1:5000/callback";
        let base = [
            ("client_id", GITEA_CLIENT_ID),
            ("redirect_uri", redirect),
            ("response_type", "code"),
            ("scope", SCOPES),
            ("state", "s"),
        ];
        let (status, location) = authorize(&forge, &base).await;
        assert_eq!(status, 303);
        let q = query_of(&location);
        assert_eq!(q["error"], "invalid_request");
        assert_eq!(
            q["error_description"],
            "PKCE is required for public clients"
        );
        assert!(!q.contains_key("code"));
        let challenge = s256(VERIFIER);
        for (uri, ok) in [
            ("http://127.0.0.1:5000/callback/", true),
            ("http://127.0.0.1/callback", true),
            ("http://localhost:5000/callback", false),
            ("http://127.0.0.1:5000/other", false),
            ("https://127.0.0.1:5000/callback", false),
        ] {
            let pairs = [
                ("client_id", GITEA_CLIENT_ID),
                ("redirect_uri", uri),
                ("response_type", "code"),
                ("code_challenge", challenge.as_str()),
                ("code_challenge_method", "S256"),
                ("state", "s"),
            ];
            let (status, _) = authorize(&forge, &pairs).await;
            assert_eq!(status == 303, ok, "{uri}: {status}");
        }
        // `localhost` works once registered exactly.
        forge.with(|s| {
            s.gitea
                .redirect_uris
                .push("http://localhost:5000/callback".into())
        });
        let pairs = [
            ("client_id", GITEA_CLIENT_ID),
            ("redirect_uri", "http://localhost:5000/callback"),
            ("response_type", "code"),
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "S256"),
        ];
        assert_eq!(authorize(&forge, &pairs).await.0, 303);
        let (status, _) = authorize(
            &forge,
            &[
                ("client_id", "git-credential-manager"),
                ("redirect_uri", redirect),
            ],
        )
        .await;
        assert_eq!(status, 404);
    }

    #[tokio::test]
    async fn refresh_and_invalidated_refresh_tokens() {
        let forge = FakeForge::start_gitea().await;
        let redirect = "http://127.0.0.1:6000/callback";
        let code = code_for(&forge, redirect).await;
        let (_, first) = exchange(
            &forge,
            &[
                ("grant_type", "authorization_code"),
                ("client_id", GITEA_CLIENT_ID),
                ("code", &code),
                ("code_verifier", VERIFIER),
                ("redirect_uri", redirect),
            ],
        )
        .await;
        let refresh = first["refresh_token"].as_str().unwrap().to_owned();
        let again = [
            ("grant_type", "refresh_token"),
            ("client_id", GITEA_CLIENT_ID),
            ("refresh_token", refresh.as_str()),
        ];
        let (status, second) = exchange(&forge, &again).await;
        assert_eq!(status, 200);
        assert_ne!(second["refresh_token"], first["refresh_token"]);
        assert!(second.get("scope").is_none());
        // Off by default: the old one still works.
        assert_eq!(exchange(&forge, &again).await.0, 200);
        forge.with(|s| s.gitea.invalidate_refresh_tokens = true);
        let fresh = second["refresh_token"].as_str().unwrap();
        let once = [
            ("grant_type", "refresh_token"),
            ("client_id", GITEA_CLIENT_ID),
            ("refresh_token", fresh),
        ];
        assert_eq!(exchange(&forge, &once).await.0, 200);
        let (status, body) = exchange(&forge, &once).await;
        assert_eq!(
            (status, body["error_description"].as_str()),
            (400, Some("token was already used"))
        );
        let (status, body) = exchange(
            &forge,
            &[("grant_type", "password"), ("client_id", GITEA_CLIENT_ID)],
        )
        .await;
        assert_eq!(
            (status, body["error"].as_str()),
            (400, Some("unsupported_grant_type"))
        );
        // The token endpoint takes JSON too.
        let r = client()
            .post(format!("{}/login/oauth/access_token", forge.url()))
            .json(
                &serde_json::json!({"grant_type": "refresh_token", "client_id": GITEA_CLIENT_ID,
                                      "refresh_token": "nope"}),
            )
            .send()
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 400);
    }

    #[tokio::test]
    async fn scopes_are_enforced_per_route_and_empty_means_all() {
        let forge = FakeForge::start_gitea().await;
        let narrow = "eyJ.narrow.token";
        forge.with(|s| {
            s.tokens.insert(narrow.into(), "alice".into());
            s.gitea
                .scopes
                .insert(narrow.into(), "read:user read:issue".into());
        });
        assert_eq!(get(&forge, "/user", Some(narrow)).await.0, 200);
        let (status, _, body) = get(&forge, "/repos/acme/billing", Some(narrow)).await;
        assert_eq!(status, 403);
        assert_eq!(
            body["message"],
            "token does not have at least one of required scope(s), required=[read:repository], token scope=read:user read:issue"
        );
        let r = client()
            .patch(api(&forge, "/repos/acme/billing/issues/1"))
            .bearer_auth(narrow)
            .body(r#"{"state":"closed"}"#)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 403);
        assert!(r.text().await.unwrap().contains("required=[write:issue]"));
        // An empty or unparsable scope is the whole account, as on Gitea.
        for all in ["", "read:everything"] {
            forge.with(|s| s.gitea.scopes.insert(narrow.into(), all.into()));
            assert_eq!(
                get(&forge, "/repos/acme/billing", Some(narrow)).await.0,
                200,
                "{all:?}"
            );
        }
        // The `token` word and `?access_token=` are accepted like `Bearer`.
        let r = client()
            .get(api(&forge, "/user"))
            .header("authorization", format!("token {GITEA_BOB_TOKEN}"))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 200);
        let r = client()
            .get(format!(
                "{}?access_token={GITEA_BOB_TOKEN}",
                api(&forge, "/user")
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 200);
        assert_eq!(get(&forge, "/user", Some("eyJ.unknown.token")).await.0, 401);
    }

    #[tokio::test]
    async fn discovery_points_at_another_host() {
        let forge = FakeForge::start_gitea().await;
        let doc: Value = client()
            .get(format!("{}/.well-known/openid-configuration", forge.url()))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let token = doc["token_endpoint"].as_str().unwrap();
        assert!(token.starts_with("https://gitea.fixture.test/"), "{token}");
        assert!(!token.contains("127.0.0.1"));
        assert!(doc.get("code_challenge_methods_supported").is_none());
    }

    #[tokio::test]
    async fn identity_version_and_sign_in_required() {
        let forge = FakeForge::start_gitea().await;
        let (status, _, me) = get(&forge, "/user", Some(GITEA_ALICE_TOKEN)).await;
        assert_eq!(status, 200);
        assert_eq!(
            (
                me["login"].as_str(),
                me["id"].as_u64(),
                me["full_name"].as_str()
            ),
            (Some("alice"), Some(1), Some("Alice A."))
        );
        assert_eq!(
            get(&forge, "/user", None).await.2["message"],
            "token is required"
        );
        assert_eq!(
            get(&forge, "/version", None).await.2["version"],
            GITEA_VERSION
        );
        forge.with(|s| s.gitea.version = FORGEJO_VERSION.into());
        let v = get(&forge, "/version", Some(GITEA_ALICE_TOKEN)).await.2;
        assert!(v["version"].as_str().unwrap().contains("+gitea-"));
        forge.with(|s| s.gitea.require_signin_view = true);
        let (status, _, body) = get(&forge, "/version", None).await;
        assert_eq!(
            (status, body["message"].as_str()),
            (403, Some("Only signed in user is allowed to call APIs."))
        );
        assert_eq!(
            get(&forge, "/version", Some(GITEA_ALICE_TOKEN)).await.0,
            200
        );
    }

    #[tokio::test]
    async fn keys_need_a_token_page_by_limit_and_filter_by_fingerprint() {
        let forge = FakeForge::start_gitea().await;
        assert_eq!(get(&forge, "/users/alice/keys", None).await.0, 401);
        let (status, headers, keys) = get(&forge, "/users/alice/keys", Some(GITEA_BOB_TOKEN)).await;
        assert_eq!(status, 200);
        assert_eq!(headers["x-total-count"], "1");
        let fp = keys[0]["fingerprint"].as_str().unwrap().to_owned();
        assert_eq!(
            fp,
            ssh_fingerprint(keys[0]["key"].as_str().unwrap()).unwrap()
        );
        assert!(keys[0].get("usage").is_none() && keys[0].get("verified").is_none());
        // Unique across users: bob cannot list alice's key as his.
        let line = keys[0]["key"].as_str().unwrap().to_owned();
        assert!(forge.with(|s| s.add_key("bob", &line, "copied")).is_err());
        // 60 more keys: `limit=100` is clamped to 50, `per_page` ignored.
        forge.with(|s| {
            for i in 0..60u8 {
                let blob = base64_line(i);
                s.add_key("bob", &blob, "k").unwrap();
            }
        });
        let (_, headers, page) = get(
            &forge,
            "/users/bob/keys?limit=100&per_page=5",
            Some(GITEA_BOB_TOKEN),
        )
        .await;
        assert_eq!(page.as_array().unwrap().len(), 50);
        assert_eq!(headers["x-total-count"], "60");
        let link = headers["link"].to_str().unwrap();
        assert!(
            link.contains("page=2") && link.contains("rel=\"next\""),
            "{link}"
        );
        let (_, _, page2) = get(
            &forge,
            "/users/bob/keys?limit=50&page=2",
            Some(GITEA_BOB_TOKEN),
        )
        .await;
        assert_eq!(page2.as_array().unwrap().len(), 10);
        let (_, _, default) = get(&forge, "/users/bob/keys", Some(GITEA_BOB_TOKEN)).await;
        assert_eq!(default.as_array().unwrap().len(), 30);
        let fp_q = fp.replace('+', "%2B").replace('/', "%2F");
        let (_, _, one) = get(
            &forge,
            &format!("/users/alice/keys?fingerprint={fp_q}"),
            Some(GITEA_BOB_TOKEN),
        )
        .await;
        assert_eq!(one.as_array().unwrap().len(), 1);
        let (_, _, none) = get(
            &forge,
            "/users/alice/keys?fingerprint=SHA256:nothing",
            Some(GITEA_BOB_TOKEN),
        )
        .await;
        assert_eq!(none.as_array().unwrap().len(), 0);
        assert_eq!(
            get(&forge, "/users/carol/keys", Some(GITEA_BOB_TOKEN))
                .await
                .0,
            404
        );
    }

    /// A distinct ed25519-shaped key line per `i` (the fake reads only its blob).
    fn base64_line(i: u8) -> String {
        use base64::Engine as _;
        let mut blob = b"\0\0\0\x0bssh-ed25519\0\0\0\x20".to_vec();
        blob.extend([i; 32]);
        format!(
            "ssh-ed25519 {}",
            base64::engine::general_purpose::STANDARD.encode(blob)
        )
    }

    #[tokio::test]
    async fn permission_endpoint_and_repository_permissions() {
        let forge = FakeForge::start_gitea().await;
        let perm = |u: &str| format!("/repos/acme/billing/collaborators/{u}/permission");
        // Self.
        let (status, _, body) = get(&forge, &perm("bob"), Some(GITEA_BOB_TOKEN)).await;
        assert_eq!(
            (
                status,
                body["permission"].as_str(),
                body["role_name"].as_str()
            ),
            (200, Some("write"), Some("write"))
        );
        // An admin about anyone.
        let (status, _, body) = get(&forge, &perm("bob"), Some(GITEA_ALICE_TOKEN)).await;
        assert_eq!((status, body["permission"].as_str()), (200, Some("write")));
        // A member about another: 403 with Gitea's text.
        let (status, _, body) = get(&forge, &perm("alice"), Some(GITEA_BOB_TOKEN)).await;
        assert_eq!(status, 403);
        assert!(
            body["message"]
                .as_str()
                .unwrap()
                .starts_with("Only admins can query all permissions")
        );
        // A removed user.
        assert_eq!(
            get(&forge, &perm("carol"), Some(GITEA_ALICE_TOKEN)).await.0,
            404
        );
        // The owner of a personal repository is `owner`.
        let (_, _, body) = get(
            &forge,
            "/repos/alice/team-knowledge/collaborators/alice/permission",
            Some(GITEA_ALICE_TOKEN),
        )
        .await;
        assert_eq!(body["permission"], "owner");
        // Repository facts with the caller's permissions and `owner.type`.
        let (_, _, repo) = get(&forge, "/repos/acme/billing", Some(GITEA_BOB_TOKEN)).await;
        assert_eq!(repo["owner"]["type"], "Organization");
        assert_eq!(
            repo["permissions"],
            serde_json::json!({"admin": false, "push": true, "pull": true})
        );
        let (_, _, repo) = get(
            &forge,
            "/repos/alice/team-knowledge",
            Some(GITEA_ALICE_TOKEN),
        )
        .await;
        assert_eq!(
            (
                repo["owner"]["type"].as_str(),
                repo["permissions"]["admin"].as_bool()
            ),
            (Some("User"), Some(true))
        );
        // A collaborator removed from a private repository sees 404, not 403.
        forge.with(|s| s.roles.remove(&("acme/billing".into(), "bob".into())));
        assert_eq!(
            get(&forge, "/repos/acme/billing", Some(GITEA_BOB_TOKEN))
                .await
                .0,
            404
        );
        assert_eq!(
            get(&forge, &perm("bob"), Some(GITEA_BOB_TOKEN)).await.0,
            404
        );
    }

    #[tokio::test]
    async fn teams_by_search_then_by_id() {
        let forge = FakeForge::start_gitea().await;
        let (status, _, found) = get(
            &forge,
            "/orgs/acme/teams/search?q=lead&include_desc=false",
            Some(GITEA_BOB_TOKEN),
        )
        .await;
        assert_eq!(status, 200);
        assert_eq!(found["ok"], true);
        let id = found["data"][0]["id"].as_u64().unwrap();
        assert_eq!(found["data"].as_array().unwrap().len(), 1);
        assert_eq!(
            get(
                &forge,
                &format!("/teams/{id}/members/alice"),
                Some(GITEA_BOB_TOKEN)
            )
            .await
            .0,
            200
        );
        assert_eq!(
            get(
                &forge,
                &format!("/teams/{id}/members/bob"),
                Some(GITEA_BOB_TOKEN)
            )
            .await
            .0,
            404
        );
        // Not an organisation member: refused.
        forge.with(|s| {
            s.gitea
                .teams
                .iter_mut()
                .for_each(|t| t.members.retain(|m| m != "bob"))
        });
        assert_eq!(
            get(
                &forge,
                "/orgs/acme/teams/search?q=lead",
                Some(GITEA_BOB_TOKEN)
            )
            .await
            .0,
            403
        );
    }

    #[tokio::test]
    async fn issues_as_gitea_lists_them() {
        let forge = FakeForge::start_gitea().await;
        let list = |q: &str| format!("/repos/acme/billing/issues?{q}");
        let numbers = |v: &Value| -> Vec<Option<u64>> {
            v.as_array()
                .unwrap()
                .iter()
                .map(|i| i["number"].as_u64())
                .collect()
        };
        // Default state is open; newest created first; the broken entry is `{}`.
        let (status, headers, open) = get(&forge, &list(""), Some(GITEA_ALICE_TOKEN)).await;
        assert_eq!(status, 200);
        assert_eq!(numbers(&open), [None, Some(5), Some(4), Some(1)]);
        assert_eq!(open[0], serde_json::json!({}));
        assert!(headers.get("etag").is_none());
        // `type` absent is both; `issues` and `pulls` filter.
        let (_, _, all) = get(&forge, &list("state=all"), Some(GITEA_ALICE_TOKEN)).await;
        assert_eq!(all.as_array().unwrap().len(), 6);
        let (_, _, pulls) = get(
            &forge,
            &list("state=all&type=pulls"),
            Some(GITEA_ALICE_TOKEN),
        )
        .await;
        assert_eq!(numbers(&pulls), [Some(5), Some(3)]);
        assert_eq!(pulls[1]["pull_request"]["merged"], true);
        let (_, _, issues) = get(
            &forge,
            &list("state=all&type=issues"),
            Some(GITEA_ALICE_TOKEN),
        )
        .await;
        assert_eq!(issues.as_array().unwrap().len(), 4);
        // `since` with an offset: 2026-12-13T08:00:00Z is 09:00+01:00, before #4 (10:00+01:00).
        let (_, _, since) = get(
            &forge,
            &list("state=all&since=2026-12-13T09%3A00%3A00%2B01%3A00"),
            Some(GITEA_ALICE_TOKEN),
        )
        .await;
        assert_eq!(numbers(&since), [None, Some(5), Some(4)]);
        let (_, _, utc) = get(
            &forge,
            &list("state=all&since=2026-12-13T09:00:01Z"),
            Some(GITEA_ALICE_TOKEN),
        )
        .await;
        assert_eq!(numbers(&utc), [None, Some(5)]);
        assert_eq!(
            get(&forge, &list("since=yesterday"), Some(GITEA_ALICE_TOKEN))
                .await
                .0,
            422
        );
        // `limit` and `page`; `per_page` ignored; `Link` on ROOT_URL, `X-Total-Count`.
        let (_, headers, page) = get(
            &forge,
            &list("state=all&limit=2&per_page=100"),
            Some(GITEA_ALICE_TOKEN),
        )
        .await;
        assert_eq!(page.as_array().unwrap().len(), 2);
        assert_eq!(headers["x-total-count"], "6");
        let link = headers["link"].to_str().unwrap();
        assert!(
            link.starts_with("<https://gitea.fixture.test/api/v1/repos/acme/billing/issues?"),
            "{link}"
        );
        assert!(
            link.contains("page=2") && link.contains("rel=\"last\""),
            "{link}"
        );
        let (_, _, page3) = get(
            &forge,
            &list("state=all&limit=2&page=3"),
            Some(GITEA_ALICE_TOKEN),
        )
        .await;
        assert_eq!(numbers(&page3), [Some(2), Some(1)]);
        // `If-None-Match` is ignored: always a full 200.
        let r = client()
            .get(api(&forge, &list("")))
            .bearer_auth(GITEA_ALICE_TOKEN)
            .header("if-none-match", "\"anything\"")
            .send()
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 200);
    }

    #[tokio::test]
    async fn pulls_one_and_listed() {
        let forge = FakeForge::start_gitea().await;
        let (status, _, pr) = get(
            &forge,
            "/repos/acme/billing/pulls/3",
            Some(GITEA_ALICE_TOKEN),
        )
        .await;
        assert_eq!(
            (status, pr["head"]["ref"].as_str(), pr["merged"].as_bool()),
            (200, Some("fix/rounding"), Some(true))
        );
        assert!(pr["body"].as_str().unwrap().contains("Closes #1"));
        let (_, _, list) = get(
            &forge,
            "/repos/acme/billing/pulls?state=all&sort=recentupdate&limit=50",
            Some(GITEA_ALICE_TOKEN),
        )
        .await;
        let n: Vec<u64> = list
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["number"].as_u64().unwrap())
            .collect();
        assert_eq!(n, [5, 3]);
        assert_eq!(
            get(
                &forge,
                "/repos/acme/billing/pulls/9",
                Some(GITEA_ALICE_TOKEN)
            )
            .await
            .0,
            404
        );
    }

    #[tokio::test]
    async fn the_two_writes_answer_201() {
        let forge = FakeForge::start_gitea().await;
        let r = client()
            .patch(api(&forge, "/repos/acme/billing/issues/1"))
            .bearer_auth(GITEA_ALICE_TOKEN)
            .json(&serde_json::json!({"state": "closed"}))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 201);
        assert_eq!(r.json::<Value>().await.unwrap()["state"], "closed");
        let r = client()
            .post(api(&forge, "/repos/acme/billing/issues/1/comments"))
            .bearer_auth(GITEA_ALICE_TOKEN)
            .json(&serde_json::json!({"body": "done"}))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 201);
        assert_eq!(
            forge.with(|s| s.comments.clone()),
            [("acme/billing".to_owned(), 1, "done".to_owned())]
        );
    }

    #[tokio::test]
    async fn organisation_and_user_repositories() {
        let forge = FakeForge::start_gitea().await;
        let (status, _, org) =
            get(&forge, "/orgs/acme/repos?limit=50", Some(GITEA_ALICE_TOKEN)).await;
        assert_eq!(status, 200);
        assert_eq!(org[0]["full_name"], "acme/billing");
        assert_eq!(org[0]["archived"], false);
        let (status, _, mine) = get(&forge, "/users/alice/repos", Some(GITEA_ALICE_TOKEN)).await;
        assert_eq!(
            (status, mine[0]["full_name"].as_str()),
            (200, Some("alice/team-knowledge"))
        );
        // An organisation's name on the user route, and a user's on the organisation route.
        assert_eq!(
            get(&forge, "/users/acme/repos", Some(GITEA_ALICE_TOKEN))
                .await
                .0,
            404
        );
        assert_eq!(
            get(&forge, "/orgs/alice/repos", Some(GITEA_ALICE_TOKEN))
                .await
                .0,
            404
        );
    }

    #[tokio::test]
    async fn knobs_throttle_redirect_down_and_the_log() {
        let forge = FakeForge::start_gitea().await;
        forge.with(|s| s.throttle = Some((429, Some(7))));
        let r = client()
            .get(api(&forge, "/user"))
            .bearer_auth(GITEA_ALICE_TOKEN)
            .send()
            .await
            .unwrap();
        assert_eq!(
            (
                r.status().as_u16(),
                r.headers()["retry-after"].to_str().unwrap()
            ),
            (429, "7")
        );
        forge.with(|s| {
            s.throttle = None;
            s.gitea.redirect_everything_to = Some("http://127.0.0.1:9".into());
        });
        let r = client()
            .get(api(&forge, "/user?x=1"))
            .bearer_auth(GITEA_ALICE_TOKEN)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 302);
        assert_eq!(
            r.headers()["location"],
            "http://127.0.0.1:9/api/v1/user?x=1"
        );
        let seen = forge.seen();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[1].uri, "/api/v1/user?x=1");
        assert_eq!(seen[1].status, 302);
        assert!(
            seen[1]
                .authorization
                .as_deref()
                .unwrap()
                .ends_with(GITEA_ALICE_TOKEN)
        );
        forge.down();
        tokio::task::yield_now().await;
        assert!(client().get(api(&forge, "/version")).send().await.is_err());
    }

    #[tokio::test]
    async fn two_fakes_side_by_side_keep_their_own_state() {
        let (a, b) = (FakeForge::start_gitea().await, FakeForge::start_tls().await);
        assert_ne!(a.url(), b.url());
        a.with(|s| s.gitea.version = "1.22.6".into());
        assert_eq!(get(&a, "/version", None).await.2["version"], "1.22.6");
        assert!(b.with(|s| s.gitea.version == GITEA_VERSION));
    }

    fn tls_client(root: bool) -> reqwest::Client {
        let mut b = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none());
        if root {
            let pem = std::fs::read(FakeForge::root_pem_path()).unwrap();
            b = b.tls_certs_only([reqwest::Certificate::from_pem(&pem).unwrap()]);
        }
        b.build().unwrap()
    }

    #[tokio::test]
    async fn tls_serves_the_same_routes_under_the_test_root() {
        let forge = FakeForge::start_tls().await;
        assert!(
            forge.url().starts_with("https://localhost:"),
            "{}",
            forge.url()
        );
        let r = tls_client(true)
            .get(api(&forge, "/user"))
            .bearer_auth(GITEA_ALICE_TOKEN)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 200);
        // Without the root: a certificate error, never an answer.
        assert!(
            tls_client(false)
                .get(api(&forge, "/version"))
                .send()
                .await
                .is_err()
        );
    }

    // --- git over HTTPS ---------------------------------------------------------------------

    /// `git` with a temporary home, the test root, no prompt, and the credential helper script
    /// `helper` (which answers `$GT1_TOKEN`); never the person's own git configuration.
    fn git(home: &Path, cwd: &Path, token: &str, args: &[&str]) -> std::process::Output {
        std::process::Command::new("git")
            .current_dir(cwd)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_SSL_CAINFO", FakeForge::root_pem_path())
            .env("GT1_TOKEN", token)
            .args(["-c", "credential.helper="])
            .args([
                "-c",
                &format!("credential.helper={}", home.join("helper.sh").display()),
            ])
            .args([
                "-c",
                "user.name=alice",
                "-c",
                "user.email=alice@example.org",
            ])
            .args(["-c", "init.defaultBranch=main", "-c", "protocol.version=2"])
            .args(args)
            .output()
            .expect("run git")
    }

    fn ok(out: &std::process::Output) -> String {
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "git failed: {err}");
        err
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn git_clone_and_push_over_https_with_the_token() {
        hae_fixture_forge::git_http_backend();
        let forge = FakeForge::start_tls().await;
        let tmp = std::env::temp_dir().join(format!("gt1-git-{}-{}", std::process::id(), line!()));
        let _ = std::fs::remove_dir_all(&tmp);
        let (home, root) = (tmp.join("home"), tmp.join("srv"));
        std::fs::create_dir_all(home.join(".config")).unwrap();
        std::fs::create_dir_all(root.join("alice")).unwrap();
        let helper = home.join("helper.sh");
        hae_testkit::write_program_mode(
            &helper,
            "#!/bin/sh\necho username=x-access-token\necho \"password=$GT1_TOKEN\"\n",
            0o700,
        )
        .unwrap();
        let bare = root.join("alice/team-knowledge.git");
        let bare_s = bare.to_str().unwrap().to_owned();
        ok(&git(&home, &tmp, "", &["init", "--bare", "-q", &bare_s]));
        // The stand-in for branch protection: no force push.
        ok(&git(
            &home,
            &tmp,
            "",
            &[
                "--git-dir",
                &bare_s,
                "config",
                "receive.denyNonFastForwards",
                "true",
            ],
        ));
        forge.with(|s| s.gitea.git_root = Some(root.clone()));
        let remote = format!("{}/alice/team-knowledge.git", forge.url());
        let readonly = "eyJ.read-only.token";
        forge.with(|s| {
            s.tokens.insert(readonly.into(), "bob".into());
            s.gitea
                .scopes
                .insert(readonly.into(), "read:repository".into());
        });
        let (h, t, r) = (home.clone(), tmp.clone(), remote.clone());
        tokio::task::spawn_blocking(move || {
            let work = t.join("work");
            let work_s = work.to_str().unwrap();
            // A wrong token: 401, nothing cloned.
            let out = git(&h, &t, "eyJ.wrong.token", &["clone", "-q", &r, work_s]);
            assert!(!out.status.success());
            ok(&git(
                &h,
                &t,
                GITEA_ALICE_TOKEN,
                &["clone", "-q", &r, work_s],
            ));
            std::fs::write(work.join("roster.json"), "{}\n").unwrap();
            ok(&git(&h, &work, "", &["add", "roster.json"]));
            ok(&git(&h, &work, "", &["commit", "-q", "-m", "first"]));
            // A token without write:repository can read but not push.
            let out = git(&h, &work, readonly, &["push", "-q", "origin", "main"]);
            assert!(!out.status.success(), "a read-only token pushed");
            ok(&git(
                &h,
                &work,
                GITEA_BOB_TOKEN,
                &["push", "-q", "origin", "main"],
            ));
            // The token as the user name, the password empty, is accepted too.
            let as_user = r.replacen("https://", &format!("https://{GITEA_ALICE_TOKEN}@"), 1);
            ok(&git(
                &h,
                &t,
                "",
                &["-c", "credential.helper=", "ls-remote", &as_user],
            ));
            // A force push is refused.
            ok(&git(
                &h,
                &work,
                "",
                &["commit", "-q", "--amend", "-m", "rewritten"],
            ));
            let out = git(
                &h,
                &work,
                GITEA_ALICE_TOKEN,
                &["push", "-q", "--force", "origin", "main"],
            );
            assert!(!out.status.success(), "a force push went through");
            // A fresh clone sees the first commit.
            let again = t.join("again");
            ok(&git(
                &h,
                &t,
                GITEA_ALICE_TOKEN,
                &["clone", "-q", &r, again.to_str().unwrap()],
            ));
            let log = git(&h, &again, "", &["log", "--format=%s", "-1"]);
            assert_eq!(String::from_utf8_lossy(&log.stdout).trim(), "first");
        })
        .await
        .unwrap();
        let seen = forge.seen();
        assert!(
            seen.iter()
                .any(|s| s.uri.contains("service=git-receive-pack") && s.status == 200)
        );
        assert!(seen.iter().any(|s| s.status == 401));
        assert!(
            seen.iter().any(|s| s.status == 403),
            "the read-only push was not refused by scope"
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
