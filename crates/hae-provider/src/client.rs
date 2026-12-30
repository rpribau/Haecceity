//! The HTTP implementation of [`Provider`].

use std::time::{Duration, SystemTime};

use futures::future::BoxFuture;
use futures::{FutureExt, StreamExt};
use hae_config::ProviderConfig;
use tokio::time::Instant;

#[cfg(test)]
use crate::ProviderEvent;
use crate::{ChatRequest, EventStream, Provider, ProviderError, looks_like_chat};

/// The API key. `Debug` is redacted; never log [`ApiKey::expose`].
#[derive(Clone)]
pub struct ApiKey(String);

/// Why a command a session started does not use the person's keys (T56-010, T56-014).
const SESSION_STARTED: &str = "a Haecceity session started this command; run it in your own terminal, or put the key in the environment";

impl ApiKey {
    /// Resolution order: `config.api_key` (already substituted), then each name in
    /// `config.api_key_env` from `env`, then the same names from `config.env_file`
    /// (resolved against `project_root`). Empty values are skipped.
    pub fn resolve(
        config: &ProviderConfig,
        env: &std::collections::BTreeMap<String, String>,
        project_root: &std::path::Path,
    ) -> Result<Self, ProviderError> {
        Self::resolve_with(config, env, project_root, None)
    }

    /// [`ApiKey::resolve`], then (FR5) the key stored in the key file for this provider: only
    /// when the provider takes a key, the stored origin is the origin of `config.base_url`
    /// (`[P3]`: scheme, host and port), and that origin is `https` or this machine. Otherwise the
    /// `tried` list of `MissingApiKey` ends with why the stored key was not used.
    pub fn resolve_with(
        config: &ProviderConfig,
        env: &std::collections::BTreeMap<String, String>,
        project_root: &std::path::Path,
        stored: Option<&hae_config::keys::Stored>,
    ) -> Result<Self, ProviderError> {
        Self::resolve_stored(
            config,
            env,
            project_root,
            stored,
            hae_config::keys::under_session(),
        )
    }

    fn resolve_stored(
        config: &ProviderConfig,
        env: &std::collections::BTreeMap<String, String>,
        project_root: &std::path::Path,
        stored: Option<&hae_config::keys::Stored>,
        under_session: bool,
    ) -> Result<Self, ProviderError> {
        // T56-014: a command a session started uses no key the person wrote down anywhere: not
        // the key file's, not an `api_key` of a config layer (literal, `{file:}` or `{env:}`), not
        // an `env_file`. A key in its own environment is what the command's author gave it.
        let given = config.api_key.as_deref().is_some_and(|k| !k.is_empty());
        let stripped;
        let config = if under_session && (given || config.env_file.is_some()) {
            stripped = ProviderConfig {
                api_key: None,
                env_file: None,
                ..config.clone()
            };
            &stripped
        } else {
            config
        };
        // A provider of your own with no variable: a saved key is judged like any other, and
        // with none saved nothing is sent.
        let first = match Self::resolve_first(config, env, project_root) {
            Ok(k) if config.optional_key && stored.is_some() && k.0.is_empty() => {
                Err(ProviderError::MissingApiKey { tried: Vec::new() })
            }
            other => other,
        };
        match first {
            Err(ProviderError::MissingApiKey { mut tried }) => {
                if under_session && given {
                    tried.push(format!(
                        "the key written in your settings file (not used: {SESSION_STARTED})"
                    ));
                }
                let Some(stored) = stored else {
                    return Err(ProviderError::MissingApiKey { tried });
                };
                let now = hae_config::keys::origin(&config.base_url).unwrap_or_default();
                // T56-010: TLS proves the server only while the proxy and the roots are the
                // person's; a command a session started may have set both. The stored key is the
                // person's: a nested `hae` does not use it.
                if under_session {
                    tried.push(format!(
                        "{} (not used: {SESSION_STARTED})",
                        hae_config::keys::FILE
                    ));
                } else if now != stored.host {
                    tried.push(format!(
                        "{} (saved for {}; this provider's address is now {}: save the key again)",
                        hae_config::keys::FILE,
                        stored.host,
                        if now.is_empty() { "not set" } else { &now }
                    ));
                } else if config.foreign_base_url {
                    tried.push(format!(
                        "{} (not used: this provider's address was set where Haecceity was started, not in your own settings)",
                        hae_config::keys::FILE
                    ));
                } else if !hae_config::keys::secure(&now) {
                    tried.push(format!(
                        "{} (not used: {now} is plain http to another machine)",
                        hae_config::keys::FILE
                    ));
                } else {
                    return Ok(Self(stored.key.expose().to_owned()));
                }
                Err(ProviderError::MissingApiKey { tried })
            }
            other => other,
        }
    }

    /// A key given directly (FR2's one-call provider for the check).
    pub fn new(key: hae_config::keys::Secret) -> Self {
        Self(key.expose().to_owned())
    }

    fn resolve_first(
        config: &ProviderConfig,
        env: &std::collections::BTreeMap<String, String>,
        project_root: &std::path::Path,
    ) -> Result<Self, ProviderError> {
        if let Some(key) = config.api_key.as_deref().filter(|k| !k.is_empty()) {
            return Ok(Self(key.to_owned()));
        }
        let names = &config.api_key_env;
        // No names: a provider that needs no key (local servers); nothing is sent.
        if names.is_empty() && config.env_file.is_none() {
            return Ok(Self(String::new()));
        }
        if let Some(key) = names
            .iter()
            .find_map(|n| env.get(n).filter(|v| !v.is_empty() && !config.page_address))
        {
            return Ok(Self(key.clone()));
        }
        let mut tried = names.clone();
        // T143-002: nothing this computer provides goes to an address the settings page wrote.
        if config.page_address {
            if let Some(first) = tried.first_mut() {
                first.push_str(" (not sent: this address was set from the settings page)");
            }
            return Err(ProviderError::MissingApiKey { tried });
        }
        if let Some(file) = &config.env_file {
            let path = project_root.join(file);
            // fix-T91r: the one door (inside the project as opened, never a no-read place). Not
            // `read_in`, whose `.env` rule keeps such a file from the model: this is the
            // provider's own key file, sent to no model.
            let vars = hae_config::opened::open_judged(Some(project_root), &path, true)
                .and_then(|(f, _)| hae_config::opened::read_at_most(&f, u64::MAX))
                .map(|bytes| parse_dotenv(&String::from_utf8_lossy(&bytes)))
                .unwrap_or_default();
            if let Some(key) = names
                .iter()
                .find_map(|n| vars.get(n).filter(|v| !v.is_empty()))
            {
                return Ok(Self(key.clone()));
            }
            tried.push(path.display().to_string());
        }
        Err(ProviderError::MissingApiKey { tried })
    }

    /// The secret, for the `Authorization: Bearer` header only.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ApiKey(<redacted>)")
    }
}

/// The most of a local server's model list that is read (FR2).
const LOCAL_LIST_CAP: usize = 1024 * 1024;

/// FR2 `setup/local`: the model ids of the OpenAI-compatible server at `base_url`, which must be a
/// loopback literal or `localhost` (else `Config`). The connection is dialled at the loopback
/// address itself (never what `localhost` resolves to), with no proxy, no redirect, no key and
/// `deadline` for the whole request; at most 1 MiB is read.
pub async fn local_models(
    base_url: &str,
    deadline: Duration,
) -> Result<Vec<String>, ProviderError> {
    let refuse = |message: &str| ProviderError::Config {
        provider: "local".into(),
        message: message.into(),
    };
    let url = reqwest::Url::parse(&format!("{}/models", base_url.trim_end_matches('/')))
        .map_err(|_| refuse("not an address"))?;
    let port = url
        .port_or_known_default()
        .ok_or_else(|| refuse("no port"))?;
    let host = url.host_str().unwrap_or_default().to_owned();
    let localhost = host.eq_ignore_ascii_case("localhost");
    let ip: std::net::IpAddr = if localhost {
        std::net::Ipv4Addr::LOCALHOST.into()
    } else {
        (host.trim_start_matches('[').trim_end_matches(']'))
            .parse::<std::net::IpAddr>()
            .ok()
            .filter(|ip| ip.is_loopback())
            .ok_or_else(|| refuse("not on this machine"))?
    };
    let mut builder = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(deadline);
    if localhost {
        builder = builder.resolve(&host, std::net::SocketAddr::new(ip, port));
    }
    let http = crate::build_client(builder).map_err(ProviderError::Transport)?;
    let response = http
        .get(url)
        .send()
        .await
        .map_err(crate::error::transport)?;
    if !response.status().is_success() {
        return Err(ProviderError::from_status(
            response.status().as_u16(),
            "",
            "",
            None,
        ));
    }
    let body = crate::error::capped_body(response, LOCAL_LIST_CAP).await?;
    let page: serde_json::Value =
        serde_json::from_slice(&body).map_err(|e| ProviderError::Decode(e.to_string()))?;
    Ok(page["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["id"].as_str().map(str::to_owned))
        .collect())
}

/// `KEY=value` lines; `#` comments, `export ` prefixes and surrounding quotes are handled.
fn parse_dotenv(text: &str) -> std::collections::BTreeMap<String, String> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            let line = line.strip_prefix("export ").unwrap_or(line);
            let (k, v) = line.split_once('=').filter(|_| !line.starts_with('#'))?;
            let v = v.trim();
            let v = [('"', '"'), ('\'', '\'')]
                .iter()
                .find_map(|(a, b)| v.strip_prefix(*a)?.strip_suffix(*b))
                .unwrap_or(v);
            Some((k.trim().to_owned(), v.to_owned()))
        })
        .collect()
}

/// A `Retry-After` value: delta-seconds, or an HTTP date (RFC 9110 §10.2.3) measured from `now`.
/// A date already past means no wait.
fn retry_after(value: &str, now: SystemTime) -> Option<Duration> {
    let value = value.trim();
    match value.parse::<u64>() {
        Ok(secs) => Some(Duration::from_secs(secs)),
        Err(_) => httpdate::parse_http_date(value)
            .ok()
            .map(|at| at.duration_since(now).unwrap_or_default()),
    }
}

/// Streaming client for `POST {base_url}/chat/completions`.
pub struct NvidiaProvider {
    http: reqwest::Client,
    base_url: String,
    api_key: ApiKey,
    first_byte: Duration,
    idle: Duration,
    limiter: Option<Limiter>,
}

/// Rate limits in a row that start pacing.
const PACE_AFTER: u32 = 3;
/// How long the halved rate lasts after the last burst.
const PACE_FOR: Duration = Duration::from_secs(60);

/// Spaces request starts at least `60s / rpm` apart. After `PACE_AFTER` rate limits in a row the
/// spacing doubles (the rate halves) for `PACE_FOR`.
struct Limiter {
    interval: Duration,
    next: tokio::sync::Mutex<Instant>,
    /// Rate limits in a row, and the end of the current pacing window.
    pacing: std::sync::Mutex<(u32, Option<Instant>)>,
}

impl Limiter {
    fn new(interval: Duration) -> Self {
        Self {
            interval,
            next: tokio::sync::Mutex::new(Instant::now()),
            pacing: std::sync::Mutex::new((0, None)),
        }
    }

    async fn acquire(&self) {
        let mut next = self.next.lock().await;
        tokio::time::sleep_until(*next).await;
        let now = Instant::now();
        let paced = self
            .pacing
            .lock()
            .unwrap()
            .1
            .is_some_and(|until| now < until);
        *next = now
            + if paced {
                self.interval * 2
            } else {
                self.interval
            };
    }

    /// Count one response. Returns a note for the error message when this rate limit starts or
    /// extends pacing; any other response ends the run of rate limits.
    fn record(&self, rate_limited: bool) -> Option<String> {
        let mut pacing = self.pacing.lock().unwrap();
        if !rate_limited {
            pacing.0 = 0;
            return None;
        }
        pacing.0 += 1;
        if pacing.0 < PACE_AFTER {
            return None;
        }
        pacing.0 = 0;
        pacing.1 = Some(Instant::now() + PACE_FOR);
        let rpm = Duration::from_secs(60).as_secs_f64() / (self.interval * 2).as_secs_f64();
        Some(format!(
            "{PACE_AFTER} rate limits in a row; pacing at {rpm:.0} requests per minute (half the limit) for {} s",
            PACE_FOR.as_secs()
        ))
    }
}

impl NvidiaProvider {
    /// Build the HTTP client (rustls, `connect_timeout`, no total timeout) and rate limiter.
    pub fn new(config: &ProviderConfig, api_key: ApiKey) -> Result<Self, ProviderError> {
        let mut headers = reqwest::header::HeaderMap::new();
        // T56-014: under a session's mark no header the person wrote goes out (one may be a key).
        let written = if hae_config::keys::under_session() {
            None
        } else {
            Some(&config.headers)
        };
        for (k, v) in written.into_iter().flatten() {
            let name = reqwest::header::HeaderName::from_bytes(k.as_bytes())
                .map_err(|e| ProviderError::Transport(format!("invalid header {k}: {e}")))?;
            let value = reqwest::header::HeaderValue::from_str(v)
                .map_err(|e| ProviderError::Transport(format!("invalid header {k}: {e}")))?;
            headers.insert(name, value);
        }
        let http = crate::build_client(crate::direct_if_local(
            reqwest::Client::builder()
                .connect_timeout(Duration::from_millis(config.connect_timeout_ms))
                // No redirect is followed: the next hop would get the key headers (T43-002).
                .redirect(reqwest::redirect::Policy::none())
                .default_headers(headers),
            &config.base_url,
        ))
        .map_err(|e| ProviderError::Transport(format!("cannot build the HTTP client: {e}")))?;
        Ok(Self {
            http,
            base_url: config.base_url.trim_end_matches('/').to_owned(),
            api_key,
            first_byte: Duration::from_millis(config.first_byte_timeout_ms),
            idle: Duration::from_millis(config.stream_idle_timeout_ms),
            limiter: config
                .requests_per_minute
                .filter(|&n| n > 0)
                .map(|n| Limiter::new(Duration::from_secs(60) / n)),
        })
    }

    /// Rate-limit, send, and turn non-2xx responses into errors.
    async fn send(
        &self,
        request: reqwest::RequestBuilder,
        model: &str,
        first_byte: Option<Duration>,
    ) -> Result<reqwest::Response, ProviderError> {
        let first_byte = first_byte.unwrap_or(self.first_byte);
        if let Some(limiter) = &self.limiter {
            limiter.acquire().await;
        }
        tracing::debug!(model, "sending request");
        // bearer_auth marks the header sensitive, so it never shows up in Debug output.
        let request = match self.api_key.expose() {
            "" => request,
            key => request.bearer_auth(key),
        };
        let send = request.send();
        let response = tokio::time::timeout(first_byte, send)
            .await
            .map_err(|_| ProviderError::FirstByteTimeout {
                ms: first_byte.as_millis() as u64,
            })?
            .map_err(crate::error::transport)?;
        let status = response.status();
        if status.is_success() {
            if let Some(limiter) = &self.limiter {
                limiter.record(false);
            }
            tracing::debug!(model, status = status.as_u16(), "response headers received");
            return Ok(response);
        }
        tracing::warn!(
            model,
            status = status.as_u16(),
            "provider returned an error status"
        );
        let retry_after = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| retry_after(v, SystemTime::now()));
        if let Some(error) = crate::error::redirected(&response) {
            return Err(error);
        }
        let body = crate::error::error_body(response, self.idle).await;
        let mut error = ProviderError::from_status(status.as_u16(), &body, model, retry_after);
        if let Some(limiter) = &self.limiter {
            let rate_limited = matches!(error, ProviderError::RateLimited { .. });
            if let (Some(note), ProviderError::RateLimited { message, .. }) =
                (limiter.record(rate_limited), &mut error)
            {
                tracing::warn!(model, "{note}");
                // Core puts the error text in `Retrying.message`, so the user sees the pacing.
                message.push_str(&format!(" ({note})"));
            }
        }
        Err(error)
    }
}

impl Provider for NvidiaProvider {
    fn stream_chat(
        &self,
        request: ChatRequest,
    ) -> BoxFuture<'_, Result<EventStream, ProviderError>> {
        async move {
            let url = format!("{}/chat/completions", self.base_url);
            let body = crate::wire::request_body(&request);
            let response = self
                .send(
                    self.http.post(url).json(&body),
                    &request.model,
                    request.first_byte_timeout_ms.map(Duration::from_millis),
                )
                .await
                .map_err(|e| e.without_key(self.api_key.expose()))?;
            let key = self.api_key.clone();
            Ok(crate::sse::event_stream(
                response,
                self.idle,
                &request.model,
                request.reasoning.think_tags,
            )
            .map(move |r| match r {
                Ok(event) => Ok(event.without_key(key.expose())),
                Err(e) => Err(e.without_key(key.expose())),
            })
            .boxed())
        }
        .boxed()
    }

    fn list_models(&self) -> BoxFuture<'_, Result<Vec<String>, ProviderError>> {
        async move {
            #[derive(serde::Deserialize)]
            struct Models {
                data: Vec<Entry>,
            }
            #[derive(serde::Deserialize)]
            struct Entry {
                id: String,
            }
            let url = format!("{}/models", self.base_url);
            let response = self
                .send(self.http.get(url), "", None)
                .await
                .map_err(|e| e.without_key(self.api_key.expose()))?;
            let body = crate::error::capped_body(response, crate::error::MODEL_LIST_CAP).await?;
            let models: Models =
                serde_json::from_slice(&body).map_err(|e| ProviderError::Decode(e.to_string()))?;
            Ok(models
                .data
                .into_iter()
                .map(|m| m.id)
                .filter(|id| looks_like_chat(id))
                .collect())
        }
        .boxed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// T56-010: a command a session started never uses the key file's key; one the person
    /// started does; a key from the environment is the process's own and still works.
    #[test]
    fn the_stored_key_is_not_used_under_a_session() {
        let stored = hae_config::keys::Stored {
            key: hae_config::keys::Secret::new("planted-key-t56x0010abc".into()),
            host: "https://integrate.api.nvidia.com".into(),
            saved_at: 1,
        };
        let config = ProviderConfig {
            base_url: "https://integrate.api.nvidia.com/v1".into(),
            api_key_env: vec!["NVIDIA_API_KEY".into()],
            ..ProviderConfig::default()
        };
        let root = std::path::Path::new(".");
        let none = Default::default();
        let own = ApiKey::resolve_stored(&config, &none, root, Some(&stored), false);
        assert_eq!(own.unwrap().expose(), "planted-key-t56x0010abc");
        let nested = ApiKey::resolve_stored(&config, &none, root, Some(&stored), true);
        let Err(ProviderError::MissingApiKey { tried }) = nested else {
            panic!("the stored key was used under a session");
        };
        assert!(
            tried
                .iter()
                .any(|t| t.contains("a Haecceity session started"))
        );
        let env = [("NVIDIA_API_KEY".to_owned(), "from-environment".to_owned())].into();
        let given = ApiKey::resolve_stored(&config, &env, root, Some(&stored), true);
        assert_eq!(given.unwrap().expose(), "from-environment");
    }

    /// T56-014: a key the person wrote in a config layer (a literal, or a `{file:}` or `{env:}`
    /// reference, all resolved into `api_key`) is not used by a command a session started either.
    #[test]
    fn a_config_key_is_not_used_under_a_session() {
        let config = ProviderConfig {
            base_url: "https://integrate.api.nvidia.com/v1".into(),
            api_key: Some("planted-key-t56second0042stored".into()),
            api_key_env: vec!["NVIDIA_API_KEY".into()],
            ..ProviderConfig::default()
        };
        let root = std::path::Path::new(".");
        let none = Default::default();
        let own = ApiKey::resolve_stored(&config, &none, root, None, false);
        assert_eq!(own.unwrap().expose(), "planted-key-t56second0042stored");
        let nested = ApiKey::resolve_stored(&config, &none, root, None, true);
        let Err(ProviderError::MissingApiKey { tried }) = nested else {
            panic!("the config's key was used under a session");
        };
        assert!(
            tried
                .iter()
                .any(|t| t.contains("the key written in your settings file")
                    && t.contains("a Haecceity session started"))
        );
        // A key the command's own environment holds is still its own.
        let env = [("NVIDIA_API_KEY".to_owned(), "from-environment".to_owned())].into();
        let given = ApiKey::resolve_stored(&config, &env, root, None, true);
        assert_eq!(given.unwrap().expose(), "from-environment");
    }

    /// T56-011: the key in other forms, and in a successful answer, is not shown.
    #[test]
    fn a_re_encoded_echo_of_the_key_is_cut_in_errors_and_answers() {
        use base64::Engine;
        let key = "planted-key-t56retest0042stored";
        let b64 = |k: u8| {
            let mut raw = vec![b'x'; k as usize];
            raw.extend(key.bytes());
            base64::engine::general_purpose::STANDARD.encode(raw)
        };
        let url: String = key.bytes().map(|b| format!("%{b:02x}")).collect();
        let pieces = key
            .as_bytes()
            .chunks(7)
            .map(|c| std::str::from_utf8(c).unwrap())
            .collect::<Vec<_>>()
            .join(" ");
        let forms = [
            key.to_uppercase(),
            url,
            b64(0),
            b64(1),
            b64(2),
            b64(0).replace('+', "-").replace('/', "_"),
            pieces,
        ];
        for form in forms {
            let error = ProviderError::Auth {
                status: 401,
                message: format!("bad: {form}"),
            }
            .without_key(key);
            let text = error.to_string();
            assert!(
                text.contains("401") && text.contains(hae_config::keys::NOT_SHOWN),
                "{text}"
            );
            for event in [
                ProviderEvent::TextDelta(form.clone()),
                ProviderEvent::ReasoningDelta(form.clone()),
            ] {
                assert_ne!(event.clone().without_key(key), event, "{form}");
            }
        }
        let plain = ProviderEvent::TextDelta(format!("your key is {key}"));
        assert_ne!(plain.clone().without_key(key), plain);
        let fine = ProviderEvent::TextDelta("an ordinary answer, 8 words long".into());
        assert_eq!(fine.clone().without_key(key), fine);
    }

    #[tokio::test]
    async fn limiter_spaces_requests() {
        let limiter = Limiter::new(Duration::from_millis(50));
        let start = Instant::now();
        for _ in 0..3 {
            limiter.acquire().await;
        }
        assert!(start.elapsed() >= Duration::from_millis(100));
    }

    /// Spacing of `count` acquires after the first, on the paused clock.
    async fn spacing(limiter: &Limiter, count: u32) -> Duration {
        limiter.acquire().await;
        let start = Instant::now();
        for _ in 0..count {
            limiter.acquire().await;
        }
        (Instant::now() - start) / count
    }

    #[tokio::test(start_paused = true)]
    async fn limiter_halves_the_rate_after_a_burst_for_60_seconds() {
        let limiter = Limiter::new(Duration::from_secs(2));
        assert_eq!(spacing(&limiter, 2).await, Duration::from_secs(2));
        // Two in a row, then a success: the run is broken, no pacing.
        assert_eq!(limiter.record(true), None);
        assert_eq!(limiter.record(true), None);
        assert_eq!(limiter.record(false), None);
        assert_eq!(limiter.record(true), None);
        assert_eq!(limiter.record(true), None);
        assert_eq!(spacing(&limiter, 2).await, Duration::from_secs(2));
        let note = limiter.record(true).expect("third in a row starts pacing");
        assert!(note.contains("15 requests per minute"), "{note}");
        assert!(note.contains("60 s"), "{note}");
        assert_eq!(spacing(&limiter, 2).await, Duration::from_secs(4));
        // The count restarted: one more rate limit does not extend the window.
        assert_eq!(limiter.record(true), None);
        tokio::time::advance(PACE_FOR).await;
        assert_eq!(spacing(&limiter, 2).await, Duration::from_secs(2));
    }

    #[tokio::test(start_paused = true)]
    async fn limiter_extends_pacing_on_a_new_burst() {
        let limiter = Limiter::new(Duration::from_secs(2));
        for _ in 0..PACE_AFTER {
            limiter.record(true);
        }
        tokio::time::advance(Duration::from_secs(50)).await;
        for _ in 0..PACE_AFTER - 1 {
            assert_eq!(limiter.record(true), None);
        }
        assert!(limiter.record(true).is_some());
        tokio::time::advance(Duration::from_secs(50)).await;
        assert_eq!(spacing(&limiter, 2).await, Duration::from_secs(4));
    }

    /// A 429 sequence from the mock server: the third in a row says so in the error, a success
    /// resets the count.
    #[tokio::test]
    async fn limiter_paces_after_429_responses() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/models"))
            .respond_with(ResponseTemplate::new(429).set_body_string("Too Many Requests"))
            .up_to_n_times(3)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/models"))
            .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"data":[]}"#))
            .mount(&server)
            .await;
        let config = ProviderConfig {
            base_url: server.uri(),
            api_key: Some("test-key".into()),
            requests_per_minute: Some(6000),
            ..ProviderConfig::default()
        };
        let key = ApiKey::resolve(&config, &Default::default(), std::path::Path::new(".")).unwrap();
        let provider = NvidiaProvider::new(&config, key).unwrap();
        let mut messages = Vec::new();
        for _ in 0..3 {
            match provider.list_models().await {
                Err(ProviderError::RateLimited { message, .. }) => messages.push(message),
                other => panic!("expected a rate limit, got {other:?}"),
            }
        }
        assert_eq!(messages[0], "Too Many Requests");
        assert_eq!(messages[1], "Too Many Requests");
        assert!(
            messages[2].contains("3 rate limits in a row; pacing at 3000 requests per minute"),
            "{}",
            messages[2]
        );
        assert!(provider.list_models().await.is_ok());
        let limiter = provider.limiter.as_ref().unwrap();
        assert_eq!(limiter.pacing.lock().unwrap().0, 0);
        assert!(limiter.pacing.lock().unwrap().1.is_some());
    }

    #[test]
    fn retry_after_takes_seconds_or_a_date() {
        // Sun, 06 Nov 1994 08:49:37 GMT
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(784_111_777);
        assert_eq!(retry_after(" 120 ", now), Some(Duration::from_secs(120)));
        assert_eq!(retry_after("0", now), Some(Duration::ZERO));
        let later = httpdate::fmt_http_date(now + Duration::from_secs(60));
        assert_eq!(retry_after(&later, now), Some(Duration::from_secs(60)));
        let past = "Sun, 06 Nov 1994 08:49:00 GMT";
        assert_eq!(retry_after(past, now), Some(Duration::ZERO));
        assert_eq!(retry_after("soon", now), None);
        assert_eq!(retry_after("-1", now), None);
    }

    #[test]
    fn dotenv_lines() {
        let vars = parse_dotenv("# c\nexport A=1\nB = \"two\"\nC='3'\nbad\n");
        assert_eq!(vars.get("A").map(String::as_str), Some("1"));
        assert_eq!(vars.get("B").map(String::as_str), Some("two"));
        assert_eq!(vars.get("C").map(String::as_str), Some("3"));
        assert_eq!(vars.len(), 3);
    }
}
