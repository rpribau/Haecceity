//! GT0: the forge host rule in the real code path (`host::rule`, `host::client` as shipped, no test hook).
//! `localhost` is a reserved name that resolves to 127.0.0.1, an allowed class under the opt-in; the TLS
//! listeners here serve the test certificates of `crates/hae-tools/tests/fixtures/` (made by `make-tls.sh`).
//! Nothing leaves the machine.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use hae_forge::host;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::pki_types::pem::PemObject;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};

const TOKEN: &str = "planted-forge-token-7f3a9c";

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../hae-tools/tests/fixtures")
        .join(name)
}

/// A TLS listener on 127.0.0.1 serving `leaf`: every request gets `answer` (its `{port}` filled). The
/// counter counts TCP connections, before any handshake.
async fn tls(leaf: &str, key: &str, answer: String) -> (u16, Arc<AtomicUsize>) {
    let certs = CertificateDer::pem_file_iter(fixture(leaf))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let key = PrivateKeyDer::from_pem_file(fixture(key)).unwrap();
    let provider = tokio_rustls::rustls::crypto::CryptoProvider::get_default()
        .cloned()
        .unwrap_or_else(|| Arc::new(tokio_rustls::rustls::crypto::aws_lc_rs::default_provider()));
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(AtomicUsize::new(0));
    let count = seen.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            count.fetch_add(1, Ordering::SeqCst);
            let (acceptor, answer) = (acceptor.clone(), answer.clone());
            tokio::spawn(async move {
                let Ok(mut s) = acceptor.accept(stream).await else {
                    return;
                };
                let mut buf = Vec::new();
                let mut chunk = [0u8; 1024];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                let _ = s.write_all(answer.as_bytes()).await;
                let _ = s.shutdown().await;
            });
        }
    });
    (port, seen)
}

fn ok() -> String {
    "HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok".to_owned()
}

fn gitea(allow_private: bool, ca: Option<&str>) -> hae_config::ForgeConfig {
    hae_config::ForgeConfig {
        kind: Some("gitea".into()),
        allow_private,
        ca_file: ca.map(|c| fixture(c).display().to_string()),
        ..Default::default()
    }
}

/// What a request through the rule's client answers: the status, or the shown error text.
async fn get(host: &str, config: &hae_config::ForgeConfig) -> Result<u16, String> {
    let rule = host::rule(host, Some(config)).map_err(|e| e.to_string())?;
    let url = url::Url::parse(&format!("https://{host}/api/v1/version")).unwrap();
    let client = host::client(&url, &rule).await.map_err(|e| e.to_string())?;
    match client.get(url).bearer_auth(TOKEN).send().await {
        Ok(r) => Ok(r.status().as_u16()),
        Err(e) => Err(host::certificate_problem(&e).unwrap_or_else(|| format!("transport: {e}"))),
    }
}

#[tokio::test]
async fn the_whole_rule_on_one_listener_refused_untrusted_then_200() {
    let (port, seen) = tls("tls-localhost.pem", "tls-localhost.key", ok()).await;
    let host = format!("localhost:{port}");
    let plain = hae_config::ForgeConfig {
        kind: Some("gitea".into()),
        ..Default::default()
    };
    assert_eq!(
        get(&host, &plain).await.unwrap_err(),
        format!(
            "{host} is a private name. If it is your own Gitea, say so in the web \
             page: Settings › Team and forges › {host} (or Add your own Gitea) › It is on my own \
             network. A project cannot say it for you."
        )
    );
    assert_eq!(
        seen.load(Ordering::SeqCst),
        0,
        "refused before any connection"
    );
    let e = get(&host, &gitea(true, None)).await.unwrap_err();
    assert!(
        e.starts_with(&format!("{host}: its certificate is not trusted"))
            && e.ends_with(&format!(
                "give Haecceity that authority's root certificate (PEM) in the web page: Settings \
                 › Team and forges › {host} › It uses our own certificate."
            )),
        "{e}"
    );
    assert!(!e.contains(TOKEN));
    // Same listener, the third rule: the cache is keyed by the policy, so the root is used at once.
    assert_eq!(
        get(&host, &gitea(true, Some("tls-root.pem"))).await,
        Ok(200)
    );
    // The opt-in reaches a gitea only.
    let ghe = hae_config::ForgeConfig {
        kind: Some("github".into()),
        allow_private: true,
        ca_file: Some(fixture("tls-root.pem").display().to_string()),
        ..Default::default()
    };
    let e = get(&host, &ghe).await.unwrap_err();
    assert!(
        e.contains("GitHub Enterprise on a private network is not supported"),
        "{e}"
    );
}

#[tokio::test]
async fn a_private_root_vouches_for_its_own_host_only() {
    let (a, _) = tls("tls-localhost.pem", "tls-localhost.key", ok()).await;
    let (b, _) = tls("tls-localhost-root2.pem", "tls-localhost-root2.key", ok()).await;
    let (host_a, host_b) = (format!("localhost:{a}"), format!("localhost:{b}"));
    assert_eq!(
        get(&host_a, &gitea(true, Some("tls-root.pem"))).await,
        Ok(200)
    );
    assert_eq!(
        get(&host_b, &gitea(true, Some("tls-root2.pem"))).await,
        Ok(200)
    );
    // A's root on B, and B's on A: not trusted.
    for (host, root) in [(&host_b, "tls-root.pem"), (&host_a, "tls-root2.pem")] {
        let e = get(host, &gitea(true, Some(root))).await.unwrap_err();
        assert!(e.contains("its certificate is not trusted"), "{host}: {e}");
    }
    // A's rule never serves a URL of B.
    let rule = host::rule(&host_a, Some(&gitea(true, Some("tls-root.pem")))).unwrap();
    let other = url::Url::parse(&format!("https://{host_b}/")).unwrap();
    assert!(host::client(&other, &rule).await.is_err());
}

#[tokio::test]
async fn verification_is_never_weakened() {
    // Another name under the trusted root; an expired leaf under its root; a server's own self-signed
    // certificate with CA:TRUE named as the ca_file.
    for (leaf, key, root) in [
        ("tls-fixture-web.pem", "tls-fixture-web.key", "tls-root.pem"),
        (
            "tls-localhost-expired.pem",
            "tls-localhost-expired.key",
            "tls-root2.pem",
        ),
        (
            "tls-localhost-selfsigned.pem",
            "tls-localhost-selfsigned.key",
            "tls-localhost-selfsigned.pem",
        ),
    ] {
        let (port, _) = tls(leaf, key, ok()).await;
        let e = get(&format!("localhost:{port}"), &gitea(true, Some(root)))
            .await
            .unwrap_err();
        assert!(e.contains("its certificate is not trusted"), "{leaf}: {e}");
        assert!(!e.contains(TOKEN), "{leaf}: {e}");
    }
}

#[tokio::test]
async fn a_redirect_to_another_listener_is_not_followed() {
    let (second, seen) = tls("tls-localhost.pem", "tls-localhost.key", ok()).await;
    let moved = format!(
        "HTTP/1.1 302 Found\r\nlocation: https://localhost:{second}/stolen\r\ncontent-length: 0\r\n\
         connection: close\r\n\r\n"
    );
    let (first, _) = tls("tls-localhost.pem", "tls-localhost.key", moved).await;
    assert_eq!(
        get(
            &format!("localhost:{first}"),
            &gitea(true, Some("tls-root.pem"))
        )
        .await,
        Ok(302)
    );
    assert_eq!(
        seen.load(Ordering::SeqCst),
        0,
        "the second listener saw no connection"
    );
}
