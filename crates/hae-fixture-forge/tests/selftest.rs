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
    for (method, path) in ROUTES {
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
