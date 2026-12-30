//! Pure logic: API-key resolution and the model allowlist (ARCHITECTURE §9.1 8, 9).

use std::collections::BTreeMap;

use hae_config::ProviderConfig;
use hae_provider::{ApiKey, KNOWN_MODELS, ProviderError, looks_like_chat};

fn config(api_key: Option<&str>, env_file: Option<&str>) -> ProviderConfig {
    ProviderConfig {
        api_key: api_key.map(Into::into),
        api_key_env: vec!["NVIDIA_API_KEY".into(), "key".into()],
        env_file: env_file.map(Into::into),
        ..ProviderConfig::default()
    }
}

fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[test]
fn api_key_resolution() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(".env"), "# secrets\nkey=from-file-secret\n").unwrap();
    let root = dir.path();
    let resolve = |c: &ProviderConfig, e: &BTreeMap<String, String>| {
        ApiKey::resolve(c, e, root).map(|k| k.expose().to_owned())
    };
    let full_env = env(&[
        ("NVIDIA_API_KEY", "env-primary-secret"),
        ("key", "env-fallback-secret"),
    ]);

    // api_key wins over everything.
    assert_eq!(
        resolve(&config(Some("cfg-secret"), Some(".env")), &full_env).unwrap(),
        "cfg-secret"
    );
    // Env names in order.
    assert_eq!(
        resolve(&config(None, Some(".env")), &full_env).unwrap(),
        "env-primary-secret"
    );
    // Empty values are skipped (config and env).
    let partial = env(&[("NVIDIA_API_KEY", ""), ("key", "env-fallback-secret")]);
    assert_eq!(
        resolve(&config(Some(""), Some(".env")), &partial).unwrap(),
        "env-fallback-secret"
    );
    // Env file last.
    let empty = env(&[("NVIDIA_API_KEY", ""), ("key", "")]);
    assert_eq!(
        resolve(&config(None, Some(".env")), &empty).unwrap(),
        "from-file-secret"
    );

    // Nothing found: tried lists the names (and the env file).
    match resolve(&config(None, Some("missing.env")), &empty) {
        Err(ProviderError::MissingApiKey { tried }) => {
            assert_eq!(
                tried[..2],
                ["NVIDIA_API_KEY".to_string(), "key".to_string()]
            );
            assert!(tried[2].ends_with("missing.env"));
        }
        other => panic!("expected MissingApiKey, got {other:?}"),
    }
    assert_eq!(
        resolve(&config(None, None), &empty),
        Err(ProviderError::MissingApiKey {
            tried: vec!["NVIDIA_API_KEY".into(), "key".into()]
        })
    );

    // PV4: one line that names the variable to set
    let missing = |tried: &[&str]| {
        ProviderError::MissingApiKey {
            tried: tried.iter().map(|t| t.to_string()).collect(),
        }
        .to_string()
    };
    assert_eq!(
        missing(&["NVIDIA_API_KEY", "key", "/p/.env"]),
        "no API key found: set NVIDIA_API_KEY (tried: NVIDIA_API_KEY, key, /p/.env)"
    );
    assert_eq!(
        missing(&["/p/.env"]),
        "no API key found: save one in the web page (Settings › Providers and keys) or with hae key set (tried: /p/.env)"
    );

    let key = ApiKey::resolve(&config(None, Some(".env")), &empty, root).unwrap();
    assert!(!format!("{key:?}").contains("secret"));
    assert!(!format!("{:?}", Some(&key)).contains("from-file"));
}

#[test]
fn model_ids() {
    for m in KNOWN_MODELS {
        assert!(looks_like_chat(m.id), "{}", m.id);
        assert_eq!(hae_provider::model_info(m.id), Some(m));
    }
    // PV0: nothing is refused; the name filter only hides non-chat models from lists.
    for id in [
        "nvidia/nemotron-3.5-new-x",
        "nvidia/llama-3.1-nemotron-70b-instruct",
        "nvidia/nemotron-4-340b-instruct",
        "meta/llama-3.1-8b",
        "minimaxai/minimax-m3.1-flash",
        "qwen3-coder",
    ] {
        assert!(looks_like_chat(id), "{id}");
    }
    for id in [
        "nvidia/nemotron-3-embed-1b",
        "nvidia/nemotron-3.5-content-safety",
        "nvidia/llama-3.2-nv-rerankqa-1b-v2",
        "meta/llama-guard-4-12b",
        "nvidia/nvclip",
        "fastino/gliner2-pii",
        "nvidia/ai-synthetic-video-detector",
        "nvidia/riva-translate-4b-instruct-v2",
        "openai/whisper-large-v3",
    ] {
        assert!(!looks_like_chat(id), "{id}");
    }
    assert_eq!(hae_provider::model_info("meta/llama-3.1-8b"), None);
}
