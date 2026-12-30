//! The mock authorization server of the sign-in tests (`oauth.rs`, and `hae-host`'s `signin.rs`):
//! what it saw, what it answers, and the redirect it sends a browser to.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use base64::Engine;
use sha2::Digest;
use wiremock::{Request, Respond, ResponseTemplate};

/// What the mock authorization server saw and decides.
#[derive(Default)]
pub struct AsState {
    /// `code` → (code_challenge, redirect_uri, client_id, resource, scope)
    pub codes: BTreeMap<String, (String, String, String, String, String)>,
    /// Valid access tokens and whether each has the wide scope.
    pub tokens: BTreeMap<String, bool>,
    pub refresh: BTreeSet<String>,
    pub next: u32,
    /// Answers of the token endpoint: lifetime of new access tokens.
    pub expires_in: u64,
    /// Clients the authorize endpoint saw.
    pub clients: Vec<String>,
    /// The `iss` the authorize redirect carries (None: none).
    pub iss: Option<String>,
    /// A different `state` in the redirect (a forged answer).
    pub forge_state: bool,
    /// Grants the token endpoint got.
    pub grants: Vec<String>,
}

pub type Shared = Arc<Mutex<AsState>>;

fn form(request: &Request) -> BTreeMap<String, String> {
    let body = String::from_utf8_lossy(&request.body);
    reqwest::Url::parse(&format!("http://form/?{body}"))
        .unwrap()
        .query_pairs()
        .into_owned()
        .collect()
}

pub struct Authorize(pub Shared, pub String);

impl Respond for Authorize {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let q: BTreeMap<String, String> = request.url.query_pairs().into_owned().collect();
        let mut s = self.0.lock().unwrap();
        assert_eq!(q["response_type"], "code");
        assert_eq!(q["code_challenge_method"], "S256");
        s.next += 1;
        let code = format!("code-{}", s.next);
        s.clients.push(q["client_id"].clone());
        s.codes.insert(
            code.clone(),
            (
                q["code_challenge"].clone(),
                q["redirect_uri"].clone(),
                q["client_id"].clone(),
                q["resource"].clone(),
                q.get("scope").cloned().unwrap_or_default(),
            ),
        );
        let state = if s.forge_state {
            "forged".to_owned()
        } else {
            q["state"].clone()
        };
        let mut location = reqwest::Url::parse(&q["redirect_uri"]).unwrap();
        location
            .query_pairs_mut()
            .append_pair("code", &code)
            .append_pair("state", &state);
        if let Some(iss) = &s.iss {
            location.query_pairs_mut().append_pair("iss", iss);
        }
        let _ = &self.1;
        ResponseTemplate::new(302).insert_header("Location", location.as_str())
    }
}

pub struct Token(pub Shared);

impl Respond for Token {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let f = form(request);
        let mut s = self.0.lock().unwrap();
        s.grants.push(f["grant_type"].clone());
        let refuse = || {
            ResponseTemplate::new(400).set_body_json(
                serde_json::json!({"error": "invalid_grant", "error_description": "no\u{1b}[2J"}),
            )
        };
        let wide = match f["grant_type"].as_str() {
            "authorization_code" => {
                let Some((challenge, redirect, client, resource, scope)) =
                    s.codes.remove(&f["code"])
                else {
                    return refuse();
                };
                let digest = sha2::Sha256::digest(f["code_verifier"].as_bytes());
                let expected = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest);
                if expected != challenge
                    || redirect != f["redirect_uri"]
                    || client != f["client_id"]
                    || resource != f["resource"]
                {
                    return refuse();
                }
                scope.contains("admin")
            }
            "refresh_token" => {
                if !s.refresh.remove(&f["refresh_token"]) {
                    return refuse();
                }
                true
            }
            _ => return refuse(),
        };
        s.next += 1;
        let access = format!("AT-{}", s.next);
        let refresh = format!("RT-{}", s.next);
        s.tokens.insert(access.clone(), wide);
        s.refresh.insert(refresh.clone());
        ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": access, "token_type": "Bearer", "expires_in": s.expires_in,
            "refresh_token": refresh, "scope": if wide { "read admin" } else { "read" },
        }))
    }
}

/// The address the authorization server sends the browser to.
pub async fn follow(url: &str) -> String {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let response = client.get(url).send().await.unwrap();
    response.headers()["location"].to_str().unwrap().to_owned()
}
