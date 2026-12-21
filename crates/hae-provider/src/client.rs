//! The HTTP implementation of [`Provider`].

use std::time::{Duration, SystemTime};

use futures::FutureExt;
use futures::future::BoxFuture;
use hae_config::ProviderConfig;
use tokio::time::Instant;

use crate::{ChatRequest, EventStream, Provider, ProviderError, looks_like_chat};

/// The API key. `Debug` is redacted; never log [`ApiKey::expose`].
#[derive(Clone)]
pub struct ApiKey(String);

impl ApiKey {
    /// Resolution order: `config.api_key` (already substituted), then each name in
    /// `config.api_key_env` from `env`, then the same names from `config.env_file`
    /// (resolved against `project_root`). Empty values are skipped.
    pub fn resolve(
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
            .find_map(|n| env.get(n).filter(|v| !v.is_empty()))
        {
            return Ok(Self(key.clone()));
        }
        let mut tried = names.clone();
        if let Some(file) = &config.env_file {
            let path = project_root.join(file);
            let vars = std::fs::read_to_string(&path)
                .map(|text| parse_dotenv(&text))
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
        for (k, v) in &config.headers {
            let name = reqwest::header::HeaderName::from_bytes(k.as_bytes())
                .map_err(|e| ProviderError::Transport(format!("invalid header {k}: {e}")))?;
            let value = reqwest::header::HeaderValue::from_str(v)
                .map_err(|e| ProviderError::Transport(format!("invalid header {k}: {e}")))?;
            headers.insert(name, value);
        }
        let http = crate::build_client(
            reqwest::Client::builder()
                .connect_timeout(Duration::from_millis(config.connect_timeout_ms))
                // No redirect is followed: the next hop would get the key headers (T43-002).
                .redirect(reqwest::redirect::Policy::none())
                .default_headers(headers),
        )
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
            .map_err(|e| ProviderError::Transport(e.without_url().to_string()))?;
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
                .await?;
            Ok(crate::sse::event_stream(
                response,
                self.idle,
                &request.model,
                request.reasoning.think_tags,
            ))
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
            let response = self.send(self.http.get(url), "", None).await?;
            let models: Models = response
                .json()
                .await
                .map_err(|e| ProviderError::Decode(e.to_string()))?;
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
