//! The HTTP client builder for hae's HTTP clients. It keeps the system's certificate store,
//! which honours `SSL_CERT_FILE` and `SSL_CERT_DIR` on Linux, and uses the public Mozilla roots
//! when that store is missing or empty, as in a plain `ubuntu:24.04` container. The roots in
//! `SSL_CERT_FILE` are also added explicitly, so they are trusted on every platform (macOS's
//! verifier ignores the variable); the sandbox proxy injects its CA that way.

use std::error::Error;
use std::path::Path;

use reqwest::{Certificate, Client, ClientBuilder};

/// Build `builder` with usable TLS roots. The error names the cause, not just `builder error`.
pub fn build_client(builder: ClientBuilder) -> Result<Client, String> {
    let builder = match std::env::var_os("SSL_CERT_FILE") {
        Some(path) => builder.tls_certs_merge(cert_file(Path::new(&path))?),
        None => builder,
    };
    client_with(builder, platform_roots() > 0)
}

/// UPDATE.md §5.1 `[U22]`: no variable chooses whom https trusts. Where one names certificates
/// (the system's store would read it on Linux), the public Mozilla roots are used.
pub fn build_client_for_an_update(builder: ClientBuilder) -> Result<Client, String> {
    let named = |v: &str| std::env::var_os(v).is_some();
    let system = !named("SSL_CERT_FILE") && !named("SSL_CERT_DIR") && platform_roots() > 0;
    client_with(builder, system)
}

/// T56-007: a provider on this machine is dialled directly, never through `HTTP_PROXY` and kin
/// (the proxy would get the key in clear across the network). Same parser as the request's.
pub fn direct_if_local(builder: ClientBuilder, base_url: &str) -> ClientBuilder {
    use reqwest::Url;
    use std::net::IpAddr;
    let local = Url::parse(base_url).is_ok_and(|u| match u.host() {
        Some(url::Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => IpAddr::V4(ip).is_loopback(),
        Some(url::Host::Ipv6(ip)) => IpAddr::V6(ip).is_loopback(),
        None => false,
    });
    if local { builder.no_proxy() } else { builder }
}

/// The certificates in `SSL_CERT_FILE`. A file that is set but unusable is an error, not a
/// silent fallback to other roots.
fn cert_file(path: &Path) -> Result<Vec<Certificate>, String> {
    let named = |why: String| format!("SSL_CERT_FILE={}: {why}", path.display());
    let pem = std::fs::read(path).map_err(|e| named(e.to_string()))?;
    let certs = Certificate::from_pem_bundle(&pem).map_err(|e| named(chain(&e)))?;
    if certs.is_empty() {
        return Err(named("no PEM certificate in the file".into()));
    }
    Ok(certs)
}

fn client_with(builder: ClientBuilder, platform_roots: bool) -> Result<Client, String> {
    let builder = if platform_roots {
        builder
    } else {
        let public = webpki_root_certs::TLS_SERVER_ROOT_CERTS
            .iter()
            .map(|der| Certificate::from_der(der))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| chain(&e))?;
        builder.tls_certs_only(public)
    };
    builder.build().map_err(|e| chain(&e))
}

/// Certificates in the system store. Logs a warning when there are none.
fn platform_roots() -> usize {
    let loaded = rustls_native_certs::load_native_certs();
    if loaded.certs.is_empty() {
        tracing::warn!(
            errors = ?loaded.errors,
            "no CA certificates in the system store; using the public web PKI roots"
        );
    }
    loaded.certs.len()
}

/// The error and its causes. reqwest reports a build failure only as `builder error`.
fn chain(error: &dyn Error) -> String {
    let mut text = error.to_string();
    let mut cause = error.source();
    while let Some(next) = cause {
        text.push_str(": ");
        text.push_str(&next.to_string());
        cause = next.source();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// UPDATE.md `[U22]`: a file named in the environment neither adds a root nor stops the build.
    #[test]
    fn an_update_trusts_nobody_a_variable_names() {
        if std::env::var_os(CHILD).is_none() {
            return in_child(
                "http::tests::an_update_trusts_nobody_a_variable_names",
                &[("SSL_CERT_FILE", Some("/dev/null")), ("SSL_CERT_DIR", None)],
            );
        }
        assert!(build_client(Client::builder()).is_err(), "it is read there");
        assert!(build_client_for_an_update(Client::builder()).is_ok());
    }

    const CHILD: &str = "HAE_HTTP_TEST_CHILD";

    /// Runs `test` in a child process with `env` set (`None` removes the variable). The
    /// environment cannot be changed in-process: `unsafe_code` is forbidden in this workspace.
    fn in_child(test: &str, env: &[(&str, Option<&str>)]) {
        let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
        cmd.args(["--exact", test, "--nocapture"]).env(CHILD, "1");
        for (key, value) in env {
            match value {
                Some(value) => cmd.env(key, value),
                None => cmd.env_remove(key),
            };
        }
        let out = cmd.output().unwrap();
        assert!(
            out.status.success(),
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn empty_cert_dir_builds_without_ssl_cert_file() {
        if std::env::var_os(CHILD).is_none() {
            let empty = tempfile::tempdir().unwrap();
            let dir = empty.path().to_str().unwrap();
            let test = "http::tests::empty_cert_dir_builds_without_ssl_cert_file";
            return in_child(
                test,
                &[("SSL_CERT_DIR", Some(dir)), ("SSL_CERT_FILE", None)],
            );
        }
        build_client(Client::builder()).expect("builds with an empty certificate directory");
    }

    #[test]
    fn ssl_cert_file_is_honoured() {
        if std::env::var_os(CHILD).is_none() {
            let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/test-root.pem");
            let test = "http::tests::ssl_cert_file_is_honoured";
            let env = [("SSL_CERT_FILE", Some(fixture)), ("SSL_CERT_DIR", None)];
            return in_child(test, &env);
        }
        assert_eq!(platform_roots(), 1, "the fixture root is the system store");
        build_client(Client::builder()).expect("builds with SSL_CERT_FILE");
    }

    #[test]
    fn unusable_ssl_cert_file_names_variable_and_path() {
        let err = cert_file(Path::new("/nonexistent/roots.pem")).unwrap_err();
        assert!(
            err.starts_with("SSL_CERT_FILE=/nonexistent/roots.pem: "),
            "{err}"
        );
        let empty = tempfile::NamedTempFile::new().unwrap();
        let err = cert_file(empty.path()).unwrap_err();
        let expected = format!(
            "SSL_CERT_FILE={}: no PEM certificate",
            empty.path().display()
        );
        assert!(err.starts_with(&expected), "{err}");
    }

    #[test]
    fn public_roots_build_without_platform_roots() {
        client_with(Client::builder(), false).expect("public roots build");
    }

    #[test]
    fn forced_build_failure_names_the_cause() {
        let err = client_with(Client::builder().tls_backend_preconfigured(0u8), true).unwrap_err();
        assert!(err.contains("Unknown TLS backend"), "{err}");
    }
}
