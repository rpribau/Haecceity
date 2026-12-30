//! FR2 (`docs/design/V0.3.1.md` §5.4): the set-up state without an engine, on temporary folders
//! and an environment of the test's own (no real home, no real provider: mock servers on this
//! machine only). A planted key is grepped out of every answer.
#![cfg(unix)]

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use hae_config::keys::{self, Secret};
use hae_host::{Host, SpawnOptions, setup};
use hae_protocol::wire::{
    ReadingPhase, SetupCli, SetupErrorKind, SetupKeySource, SetupKeyState, codes,
};
use hae_protocol::{AgentEvent, Op, PermissionMode};
use serde_json::{Value, json};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const PLANTED: &str = "planted-key-7Hq2Lw9XzR4m";

struct Fx {
    dir: tempfile::TempDir,
}

impl Fx {
    fn new() -> Self {
        let fx = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        std::fs::create_dir_all(fx.project().join(".git")).unwrap();
        std::fs::write(fx.project().join("main.rs"), "fn main() {}\n").unwrap();
        std::fs::write(fx.project().join("lib.rs"), "pub fn add() {}\n").unwrap();
        for d in ["config", "bin", "home", "state"] {
            std::fs::create_dir_all(fx.dir.path().join(d)).unwrap();
        }
        fx
    }

    fn project(&self) -> PathBuf {
        self.dir.path().join("project")
    }

    fn data(&self) -> PathBuf {
        self.dir.path().join("xdg-data/hae")
    }

    fn env(&self, extra: &[(&str, &str)]) -> BTreeMap<String, String> {
        let p = |d: &str| self.dir.path().join(d).display().to_string();
        let mut env = BTreeMap::from([
            ("HOME".to_owned(), p("home")),
            ("XDG_DATA_HOME".to_owned(), p("xdg-data")),
            ("XDG_CONFIG_HOME".to_owned(), p("config")),
            ("XDG_STATE_HOME".to_owned(), p("state")),
            ("PATH".to_owned(), p("bin")),
            ("HAE_NO_REAL_CLAUDE".to_owned(), "1".to_owned()),
        ]);
        env.extend(
            extra
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned())),
        );
        env
    }

    /// A set-up host on `config` (the user's file) and the environment with `extra`.
    fn host(&self, config: Value, extra: &[(&str, &str)]) -> Host {
        std::fs::write(self.dir.path().join("config/hae.jsonc"), config.to_string()).unwrap();
        let options = hae_config::LoadOptions {
            cwd: self.project(),
            global_dir: Some(self.dir.path().join("config")),
            env: self.env(extra),
            cli_overrides: None,
        };
        let loaded = hae_config::load(&options).unwrap();
        let set = hae_host::providers(&loaded, &options);
        Host::setup_in(
            loaded,
            set,
            self.project(),
            Vec::new(),
            self.data(),
            Some(self.dir.path().join("state")),
        )
        .unwrap()
    }
}

/// T99-011: the picker says which models no key serves.
#[test]
fn a_model_of_a_provider_with_no_key_says_so() {
    let fx = Fx::new();
    let notes = |extra: &[(&str, &str)]| -> Vec<Option<String>> {
        let models = fx.host(quiet(json!({})), extra).models();
        (models.into_iter())
            .filter(|m| m.provider == "nvidia")
            .map(|m| m.note)
            .collect()
    };
    let no_key = Some("no key".to_owned());
    let without = notes(&[]);
    assert!(without.contains(&no_key), "{without:?}");
    // T108-007: also the rows that say something else.
    let every = |notes: &[Option<String>]| {
        (notes.iter()).all(|n| n.as_deref().is_some_and(|n| n.starts_with("no key")))
    };
    assert!(every(&without), "{without:?}");
    assert!(without.iter().any(|n| *n != no_key), "{without:?}");
    let with = notes(&[("NVIDIA_API_KEY", "nvapi-test")]);
    assert!(
        with.iter().flatten().all(|n| !n.contains("no key")),
        "{with:?}"
    );
}

/// No knowledge build unless a test asks for one.
fn quiet(extra: Value) -> Value {
    let mut config = json!({"knowledge": {"enabled": false}});
    for (k, v) in extra.as_object().unwrap() {
        config[k] = v.clone();
    }
    config
}

fn openai_at(server: &str) -> Value {
    quiet(json!({"providers": {"openai": {"base_url": format!("{server}/v1"), "max_retries": 0}}}))
}

fn holds_no_key(value: &impl std::fmt::Debug) {
    let text = format!("{value:?}");
    let chars: Vec<char> = PLANTED.chars().collect();
    for w in chars.windows(8) {
        let run: String = w.iter().collect();
        assert!(!text.contains(&run), "a part of the key in {text}");
    }
}

#[test]
fn nothing_set_needs_a_key_and_every_row_is_not_set() {
    let fx = Fx::new();
    let host = fx.host(quiet(json!({})), &[]);
    let s = setup::state(&host);
    assert!(s.needed);
    let ids: Vec<&str> = s.providers.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "nvidia",
            "openai",
            "anthropic",
            "openrouter",
            "ollama",
            "lmstudio",
            "vllm",
            "llamacpp",
            "claude-subscription"
        ]
    );
    for p in &s.providers {
        let want = match p.id.as_str() {
            "nvidia" | "openai" | "anthropic" | "openrouter" => SetupKeyState::NotSet,
            _ => SetupKeyState::NotNeeded,
        };
        assert_eq!(p.key, want, "{}", p.id);
        assert_eq!(p.key_source, None);
    }
    let nvidia = &s.providers[0];
    assert!(nvidia.main);
    assert_eq!(nvidia.key_vars, ["NVIDIA_API_KEY"]);
    assert_eq!(
        nvidia.host.as_deref(),
        Some("https://integrate.api.nvidia.com")
    );
    assert_eq!(nvidia.host_note, None);
    assert!(
        nvidia
            .where_key
            .as_deref()
            .unwrap()
            .contains("build.nvidia.com")
    );
    assert!(s.providers[4].local, "ollama is on this machine");
    let claude = s.providers.last().unwrap();
    assert_eq!(claude.cli, Some(SetupCli::NotFound));
    assert_eq!(claude.experimental, Some(true));
    assert_eq!(
        s.key_file.as_deref(),
        Some(fx.data().join("model-keys/keys.json").to_str().unwrap())
    );
    assert_eq!(s.reading.phase, ReadingPhase::Off);
}

#[test]
fn a_key_in_the_environment_is_named_by_its_source_only() {
    let fx = Fx::new();
    let host = fx.host(quiet(json!({})), &[("OPENAI_API_KEY", PLANTED)]);
    let s = setup::state(&host);
    let openai = s.providers.iter().find(|p| p.id == "openai").unwrap();
    assert_eq!(
        (openai.key, openai.key_source),
        (SetupKeyState::Set, Some(SetupKeySource::Env))
    );
    holds_no_key(&s);
}

#[test]
fn a_key_in_the_file_is_file_and_the_environment_wins() {
    let fx = Fx::new();
    let saved = keys::save(
        &fx.data(),
        &[&fx.project()],
        "openai",
        &Secret::new(PLANTED.into()),
        "https://api.openai.com",
        1_766_300_000,
    )
    .unwrap();
    assert!(saved.ends_with("model-keys/keys.json"));
    let s = setup::state(&fx.host(quiet(json!({})), &[]));
    let openai = s.providers.iter().find(|p| p.id == "openai").unwrap();
    assert_eq!(openai.key_source, Some(SetupKeySource::File));
    assert_eq!(openai.saved_at_ms, Some(1_766_300_000_000));
    holds_no_key(&s);
    let s = setup::state(&fx.host(quiet(json!({})), &[("OPENAI_API_KEY", "another-value-1")]));
    let openai = s.providers.iter().find(|p| p.id == "openai").unwrap();
    assert_eq!(openai.key_source, Some(SetupKeySource::Env));
    assert_eq!(openai.saved_at_ms, None);
}

#[test]
fn a_changed_address_is_named_with_its_layer() {
    let fx = Fx::new();
    let s = setup::state(&fx.host(openai_at("http://127.0.0.1:9"), &[]));
    let openai = s.providers.iter().find(|p| p.id == "openai").unwrap();
    assert_eq!(openai.host.as_deref(), Some("http://127.0.0.1:9"));
    assert_eq!(
        openai.host_note.as_deref(),
        Some("not OpenAI's own address; set in your settings file")
    );
}

#[test]
fn the_claude_program_is_found_without_being_started() {
    let fx = Fx::new();
    let marker = fx.dir.path().join("claude-was-started");
    let claude = fx.dir.path().join("bin/claude");
    hae_testkit::write_program(
        &claude,
        format!("#!/bin/sh\ntouch '{}'\necho '{{}}'\n", marker.display()),
    )
    .unwrap();
    let host = fx.host(
        quiet(json!({})),
        &[(
            hae_provider::claude_code::setup::OVERRIDE_ENV,
            claude.to_str().unwrap(),
        )],
    );
    let s = setup::state(&host);
    assert_eq!(s.providers.last().unwrap().cli, Some(SetupCli::Found));
    assert!(!marker.exists(), "status started the claude program");
}

/// A port nothing listens on.
fn closed_port() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

#[tokio::test(flavor = "multi_thread")]
async fn local_servers_answer_within_the_deadline() {
    let fx = Fx::new();
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"data": [{"id": "llama3:8b"}, {"id": "bad\u{1b}[31mid"}, {"id": "x".repeat(200)}]}),
        ))
        .mount(&server)
        .await;
    let closed = |p: u16| json!({"base_url": format!("http://127.0.0.1:{p}/v1")});
    let host = fx.host(
        quiet(json!({"providers": {
            "ollama": {"base_url": format!("{}/v1", server.uri())},
            "lmstudio": closed(closed_port()),
            "vllm": closed(closed_port()),
            "llamacpp": {"base_url": "http://gateway.example.org:8080/v1"},
        }})),
        &[],
    );
    let started = Instant::now();
    let found = setup::find_local(&host).await;
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].provider, "ollama");
    assert_eq!(found[0].models, ["llama3:8b"]);
    // The address that is not on this machine was never asked.
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

fn bearer(r: &Request) -> Option<String> {
    r.headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_list_that_needs_the_key_proves_it() {
    let fx = Fx::new();
    let server = MockServer::start().await;
    Mock::given(path("/v1/models"))
        .and(header(
            "authorization",
            format!("Bearer {PLANTED}").as_str(),
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"data": [{"id": "gpt-5"}, {"id": "gpt-4.1"}]})),
        )
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(path("/v1/models"))
        .respond_with(
            ResponseTemplate::new(401).set_body_json(json!({"error": {"message": "no key"}})),
        )
        .with_priority(2)
        .mount(&server)
        .await;
    let host = fx.host(openai_at(&server.uri()), &[]);
    let got = setup::check(&host, "openai", Some(&Secret::new(PLANTED.into())))
        .await
        .unwrap();
    assert_eq!(got.error, None);
    assert_eq!(got.key_verified, Some(true));
    assert_eq!(got.models, ["gpt-4.1", "gpt-5"]);
    assert_eq!(got.measured, Some(0));
    let seen = server.received_requests().await.unwrap();
    assert_eq!(seen.len(), 2);
    assert_eq!(bearer(&seen[0]), Some(format!("Bearer {PLANTED}")));
    assert_eq!(
        bearer(&seen[1]),
        None,
        "the second request carries no credential"
    );
    holds_no_key(&got);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_list_anyone_gets_proves_nothing() {
    let fx = Fx::new();
    let server = MockServer::start().await;
    Mock::given(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": [{"id": "m-1"}]})))
        .mount(&server)
        .await;
    let host = fx.host(openai_at(&server.uri()), &[]);
    let got = setup::check(&host, "openai", Some(&Secret::new(PLANTED.into())))
        .await
        .unwrap();
    assert_eq!(got.key_verified, Some(false));
    let seen = server.received_requests().await.unwrap();
    assert_eq!(bearer(&seen[1]), None);
    assert!(seen[1].headers.get("x-api-key").is_none());
}

async fn failing(status: u16, body: Value) -> (setup::KeyCheck, Fx) {
    let fx = Fx::new();
    let server = MockServer::start().await;
    Mock::given(path("/v1/models"))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(&server)
        .await;
    let host = fx.host(openai_at(&server.uri()), &[]);
    let got = setup::check(&host, "openai", Some(&Secret::new(PLANTED.into())))
        .await
        .unwrap();
    (got, fx)
}

#[tokio::test(flavor = "multi_thread")]
async fn each_failure_has_its_kind() {
    for (status, kind, words) in [
        (401, SetupErrorKind::WrongKey, "refused this key (401)"),
        (403, SetupErrorKind::WrongKey, "refused this key (403)"),
        (
            402,
            SetupErrorKind::NoCredit,
            "cannot pay for requests (402)",
        ),
        (
            429,
            SetupErrorKind::RateLimited,
            "limiting requests right now (429)",
        ),
        (407, SetupErrorKind::Proxy, "a proxy refused the request"),
        (500, SetupErrorKind::Other, "did not give its model list"),
    ] {
        let (got, _fx) = failing(status, json!({"error": {"message": "nope"}})).await;
        assert_eq!(got.error_kind, Some(kind), "{status}");
        let error = got.error.as_deref().unwrap();
        assert!(error.contains(words), "{status}: {error}");
        assert!(error.ends_with("\nnope"), "{status}: {error}");
        assert!(got.models.is_empty());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_provider_that_echoes_the_key_never_shows_it() {
    let (got, _fx) = failing(
        401,
        json!({"error": {"message": format!("Incorrect API key provided: {PLANTED}.")}}),
    )
    .await;
    assert!(
        got.error.as_deref().unwrap().contains("provided: [key]."),
        "{got:?}"
    );
    holds_no_key(&got);
    // Only the start of it, cut: replaced whole by the product's fixed sentence (T56-011).
    let (got, _fx) = failing(
        401,
        json!({"error": {"message": format!("Incorrect API key provided: {}****", &PLANTED[..14])}}),
    )
    .await;
    assert!(
        got.error
            .as_deref()
            .unwrap()
            .contains(hae_config::keys::NOT_SHOWN),
        "{got:?}"
    );
    holds_no_key(&got);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_closed_port_is_no_network() {
    let fx = Fx::new();
    let host = fx.host(
        openai_at(&format!("http://127.0.0.1:{}", closed_port())),
        &[],
    );
    let got = setup::check(&host, "openai", Some(&Secret::new(PLANTED.into())))
        .await
        .unwrap();
    assert_eq!(got.error_kind, Some(SetupErrorKind::NoNetwork), "{got:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_certificate_of_an_unknown_root_is_tls() {
    let web = hae_fixture_web::FixtureWeb::start().await;
    let fx = Fx::new();
    let host = fx.host(
        openai_at(&format!("https://127.0.0.1:{}", web.addr().port())),
        &[],
    );
    let got = setup::check(&host, "openai", Some(&Secret::new(PLANTED.into())))
        .await
        .unwrap();
    assert_eq!(got.error_kind, Some(SetupErrorKind::Tls), "{got:?}");
    assert!(got.error.unwrap().contains("SSL_CERT_FILE"));
}

#[tokio::test(flavor = "multi_thread")]
async fn plain_http_to_another_machine_is_refused_before_anything_is_sent() {
    let fx = Fx::new();
    let host = fx.host(openai_at("http://gateway.example.org"), &[]);
    let err = setup::check(&host, "openai", Some(&Secret::new(PLANTED.into())))
        .await
        .unwrap_err();
    assert_eq!(err.code, codes::SETUP_REFUSED);
    assert_eq!(err.data.unwrap()["reason"], "insecure_address");
    let err = setup::check(&host, "nope", None).await.unwrap_err();
    assert_eq!(err.code, codes::INVALID_PARAMS);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_measured_models_come_first() {
    let fx = Fx::new();
    let server = MockServer::start().await;
    Mock::given(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": [
            {"id": "acme/zeta-chat"}, {"id": "nvidia/nemotron-3-ultra-550b-a55b"}, {"id": "acme/alpha-chat"}
        ]})))
        .mount(&server)
        .await;
    let host = fx.host(
        quiet(json!({"provider": {"base_url": format!("{}/v1", server.uri()), "max_retries": 0}})),
        &[("NVIDIA_API_KEY", PLANTED)],
    );
    let got = setup::list_models(&host, "nvidia").await.unwrap();
    assert_eq!(got.measured, Some(1));
    assert_eq!(
        got.models,
        [
            "nvidia/nemotron-3-ultra-550b-a55b",
            "acme/alpha-chat",
            "acme/zeta-chat"
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_key_is_never_written_and_an_accepted_one_is_used_at_once() {
    let fx = Fx::new();
    let server = MockServer::start().await;
    Mock::given(path("/v1/models"))
        .and(header(
            "authorization",
            format!("Bearer {PLANTED}").as_str(),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": [{"id": "gpt-5"}]})))
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(path("/v1/models"))
        .respond_with(
            ResponseTemplate::new(401).set_body_json(json!({"error": {"message": "bad"}})),
        )
        .with_priority(2)
        .mount(&server)
        .await;
    let host = fx.host(openai_at(&server.uri()), &[]);
    let file = keys::path(&fx.data());
    // Nothing yet: the provider cannot be built.
    assert!(host.provider_set().unwrap().get("openai").is_err());

    let refused = setup::save_key(
        &host,
        "openai",
        Secret::new("planted-key-wrong-01".into()),
        true,
    )
    .await
    .unwrap();
    assert!(!refused.saved);
    assert_eq!(
        refused.check.unwrap().error_kind,
        Some(SetupErrorKind::WrongKey)
    );
    assert!(!file.exists(), "a refused key was written");

    let saved = setup::save_key(&host, "openai", Secret::new(PLANTED.into()), true)
        .await
        .unwrap();
    assert!(saved.saved, "{saved:?}");
    holds_no_key(&saved);
    let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    // The next request of this process uses it, with no restart.
    let listed = setup::list_models(&host, "openai").await.unwrap();
    assert_eq!(listed.models, ["gpt-5"]);
    assert!(host.provider_set().unwrap().get("openai").is_ok());
    let s = setup::state(&host);
    let openai = s.providers.iter().find(|p| p.id == "openai").unwrap();
    assert_eq!(openai.key_source, Some(SetupKeySource::File));

    let removed = setup::remove_key(&host, "openai").unwrap();
    assert!(removed.removed);
    assert_eq!(removed.provider.key, SetupKeyState::NotSet);
    assert!(!file.exists());
    assert!(host.provider_set().unwrap().get("openai").is_err());
    assert!(!setup::remove_key(&host, "openai").unwrap().removed);
}

#[tokio::test(flavor = "multi_thread")]
async fn save_without_checking_and_the_refusals() {
    let fx = Fx::new();
    let host = fx.host(openai_at("http://127.0.0.1:9"), &[]);
    let reason = |e: hae_protocol::wire::RpcError| {
        assert_eq!(e.code, codes::SETUP_REFUSED, "{e:?}");
        assert!(!e.message.contains(PLANTED));
        e.data.unwrap()["reason"].as_str().unwrap().to_owned()
    };
    let key = || Secret::new(PLANTED.into());
    let e = setup::save_key(&host, "ollama", key(), false)
        .await
        .unwrap_err();
    assert_eq!(reason(e), "no_key_needed");
    let e = setup::save_key(&host, "acme", key(), false)
        .await
        .unwrap_err();
    assert_eq!(reason(e), "unknown_provider");
    for bad in ["", "short", &"k".repeat(600), "line\nbreak-1234"] {
        let e = setup::save_key(&host, "openai", Secret::new(bad.into()), false)
            .await
            .unwrap_err();
        assert_eq!(reason(e), "bad_key");
    }
    let saved = setup::save_key(&host, "openai", key(), false)
        .await
        .unwrap();
    assert!(saved.saved && saved.check.is_none());
    let text = std::fs::read_to_string(keys::path(&fx.data())).unwrap();
    assert!(text.contains("\"host\": \"http://127.0.0.1:9\""), "{text}");
}

#[test]
fn the_reading_reaches_done() {
    let fx = Fx::new();
    let host = fx.host(json!({}), &[]);
    let started = Instant::now();
    loop {
        let r = setup::state(&host).reading;
        if r.phase == ReadingPhase::Done {
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(60), "{r:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(fx.data().join("knowledge").exists() || fx.data().exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_engine_of_the_set_up_host_saves_the_model() {
    let fx = Fx::new();
    let host = fx.host(quiet(json!({})), &[]);
    let model = hae_provider::profile::builtin_ids()
        .into_iter()
        .find(|m| !hae_config::DEFAULT_MODEL.ends_with(m))
        .unwrap();
    let mut handle = host.spawn(SpawnOptions {
        resume: None,
        mode: PermissionMode::Manual,
        yolo: false,
        headless: false,
        person: true,
        questions: false,
        snippet_ask: false,
        uploads: Default::default(),
    });
    handle
        .ops
        .send(Op::Command {
            name: "config".into(),
            args: format!("set model \"{model}\""),
        })
        .await
        .unwrap();
    let text = loop {
        let e = tokio::time::timeout(Duration::from_secs(30), handle.events.recv())
            .await
            .unwrap()
            .unwrap();
        if let AgentEvent::CommandReply { text, .. } = e {
            break text;
        }
    };
    let file = fx.dir.path().join("config/hae.jsonc");
    let written = std::fs::read_to_string(&file).unwrap();
    assert!(written.contains(model), "{text}\n{written}");
}

/// P5: the page adds and removes providers, so every one of your own is a row, with a key or not.
#[tokio::test(flavor = "multi_thread")]
async fn a_provider_with_no_key_is_listed() {
    let fx = Fx::new();
    let host = fx.host(
        quiet(json!({"model": "lab/m1", "providers": {
            "lab": {"base_url": "http://127.0.0.1:9/v1"},
            "open": {"base_url": "http://127.0.0.1:9/v1", "api_key_env": []},
        }})),
        &[],
    );
    let row = |s: &hae_protocol::wire::SetupStatusResult, id: &str| {
        s.providers.iter().find(|p| p.id == id).unwrap().clone()
    };
    let s = setup::state(&host);
    assert_eq!(row(&s, "open").key, SetupKeyState::NotNeeded);
    // One that may hold a key and has none is used without it: no set-up is asked for.
    let lab = row(&s, "lab");
    assert_eq!((lab.key, lab.key_source), (SetupKeyState::NotSet, None));
    assert!(lab.main && lab.key_vars.is_empty());
    assert!(!s.needed && !setup::needed(&host));
    let e = setup::save_key(&host, "open", Secret::new(PLANTED.into()), false)
        .await
        .unwrap_err();
    assert_eq!(e.data.unwrap()["reason"], "no_key_needed");
    let saved = setup::save_key(&host, "lab", Secret::new(PLANTED.into()), false)
        .await
        .unwrap();
    assert!(saved.saved);
    let s = setup::state(&host);
    assert_eq!(row(&s, "lab").key_source, Some(SetupKeySource::File));
    holds_no_key(&s);
}
