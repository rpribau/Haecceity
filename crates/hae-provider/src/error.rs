//! Typed provider errors. NVIDIA error bodies come in three shapes (`{status,title,detail}`,
//! `{message,type,code}`, plain text); `message` holds whichever text was found.

use std::time::Duration;

/// The key-missing line: the first variable to set, then everything consulted (an env file is a
/// path, not a variable to set) (PV4).
fn missing_key(tried: &[String]) -> String {
    let set = match tried.iter().find(|t| !t.contains(['/', '\\'])) {
        Some(name) => format!("no API key found: set {name}"),
        None => "no API key found: save one in the web page (Settings › Providers and keys) or with hae key set".into(),
    };
    if tried.is_empty() {
        set
    } else {
        format!("{set} (tried: {})", tried.join(", "))
    }
}

/// Failure talking to the API.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ProviderError {
    /// No key found; `tried` lists the env var names (and env file) consulted.
    #[error("{}", missing_key(tried))]
    MissingApiKey { tried: Vec<String> },
    /// A provider cannot be built from the config (no `base_url`, bad header). Never retried.
    #[error("provider {provider}: {message}")]
    Config { provider: String, message: String },
    /// The provider answered with a redirect. Provider requests never follow one: the next hop
    /// would get the key headers and the conversation (T43-002). `target` is the scheme, host
    /// and port of the `Location`. Never retried.
    #[error(
        "the provider redirected ({status}) to {target}; Haecceity does not follow provider \
         redirects, set the provider's base_url to the new address if you trust it"
    )]
    Redirected { status: u16, target: String },
    /// 401/403. Never retried.
    #[error("authentication failed ({status}): {message}")]
    Auth { status: u16, message: String },
    /// 404 for a listed-but-undeployed function or 410 for a retired model: try a fallback.
    #[error("model {model} unavailable ({status}): {message}")]
    ModelUnavailable {
        model: String,
        status: u16,
        message: String,
    },
    /// 400; the message is shown verbatim (it is informative).
    #[error("bad request: {message}")]
    BadRequest { message: String },
    /// 400 naming body fields the server does not accept (`Unsupported parameter(s): `x``), or
    /// the form of `thinking` the model refuses (`thinking.type.disabled`, T105-001).
    /// Core retries once without them ([`crate::ChatRequest::without_param`]).
    #[error("bad request: {message}")]
    UnsupportedParam { names: Vec<String>, message: String },
    /// The prompt exceeds the model's context; core compacts instead of retrying.
    #[error("context length exceeded: {message}")]
    ContextOverflow { message: String },
    /// 429, or 503 with `Retry-After`. `retry_after` is the server's wait, uncapped (core caps it).
    /// NVIDIA sends no `Retry-After`, so core falls back to backoff.
    #[error("rate limited: {message}")]
    RateLimited {
        message: String,
        retry_after: Option<Duration>,
    },
    /// FR2 (`[P5]`): 402 (the account cannot pay) and 407 (a proxy wants credentials), kept apart
    /// so the set-up's check can name them; shown as any other unexpected status. Never retried.
    #[error("bad request: HTTP {status}: {message}")]
    Refused { status: u16, message: String },
    /// 5xx.
    #[error("server error ({status}): {message}")]
    Server { status: u16, message: String },
    /// Connect/reset/TLS failures.
    #[error("transport error: {0}")]
    Transport(String),
    /// No response headers within `first_byte_timeout_ms` (slow queues answer after minutes).
    #[error("no response within {ms} ms")]
    FirstByteTimeout { ms: u64 },
    /// No SSE chunk within `stream_idle_timeout_ms`.
    #[error("stream idle for {ms} ms")]
    StreamIdle { ms: u64 },
    /// Malformed SSE/JSON from the server.
    #[error("cannot decode response: {0}")]
    Decode(String),
}

impl ProviderError {
    /// True for `RateLimited`, `Server`, `Transport`, `FirstByteTimeout` and `StreamIdle`.
    pub fn is_retryable(&self) -> bool {
        matches!(
            self,
            Self::RateLimited { .. }
                | Self::Server { .. }
                | Self::Transport(_)
                | Self::FirstByteTimeout { .. }
                | Self::StreamIdle { .. }
        )
    }

    /// T56-004, T56-011: the text of the error with `key` cut out, once, for every caller. A
    /// provider's text is hostile: a 401 may echo the key it refused. A text that still holds the
    /// key in any form `hae_config::keys::echoes` knows is replaced by the fixed sentence; the
    /// status code stays.
    pub fn without_key(mut self, key: &str) -> Self {
        if key.is_empty() {
            return self;
        }
        let clean = |text: &mut String| {
            *text = text.replace(key, "[key]");
            if hae_config::keys::echoes(text, key) {
                *text = hae_config::keys::NOT_SHOWN.into();
            }
        };
        match &mut self {
            Self::Auth { message, .. }
            | Self::ModelUnavailable { message, .. }
            | Self::BadRequest { message }
            | Self::UnsupportedParam { message, .. }
            | Self::ContextOverflow { message }
            | Self::RateLimited { message, .. }
            | Self::Refused { message, .. }
            | Self::Server { message, .. }
            | Self::Config { message, .. } => clean(message),
            Self::Transport(text) | Self::Decode(text) => clean(text),
            Self::Redirected { target, .. } => clean(target),
            Self::MissingApiKey { .. }
            | Self::FirstByteTimeout { .. }
            | Self::StreamIdle { .. } => {}
        }
        self
    }

    /// Map a non-2xx response to an error. `model` is the requested id (for `ModelUnavailable`).
    pub(crate) fn from_status(
        status: u16,
        body: &str,
        model: &str,
        retry_after: Option<Duration>,
    ) -> Self {
        Self::from_message(status, error_message(body), model, retry_after)
    }

    /// An error event inside a 200 stream (`{"error": {...}}`, measured on NVIDIA, providers.md
    /// §1.1 H11), mapped like a status response. `code` (or `status`) gives the status; without
    /// one it is a server error.
    pub(crate) fn from_stream_error(error: &serde_json::Value, model: &str) -> Self {
        let status = ["code", "status"]
            .iter()
            .find_map(|k| match error.get(*k)? {
                serde_json::Value::Number(n) => n.as_u64(),
                serde_json::Value::String(s) => s.parse().ok(),
                _ => None,
            })
            .and_then(|n| u16::try_from(n).ok())
            .filter(|n| (400..600).contains(n))
            .unwrap_or(500);
        let message = match error {
            serde_json::Value::String(s) => s.clone(),
            v => error_message(&v.to_string()),
        };
        Self::from_message(status, message, model, None)
    }

    fn from_message(
        status: u16,
        message: String,
        model: &str,
        retry_after: Option<Duration>,
    ) -> Self {
        let message = cut(message);
        match status {
            401 | 403 => Self::Auth { status, message },
            404 | 410 => Self::ModelUnavailable {
                model: model.to_owned(),
                status,
                message,
            },
            429 => Self::RateLimited {
                message,
                retry_after,
            },
            503 if retry_after.is_some() => Self::RateLimited {
                message,
                retry_after,
            },
            500..=599 => Self::Server { status, message },
            400 if is_context_overflow(&message) => Self::ContextOverflow { message },
            400 => bad_request(message),
            402 | 407 => Self::Refused { status, message },
            _ => Self::BadRequest {
                message: format!("HTTP {status}: {message}"),
            },
        }
    }
}

/// The most of an error body that is read (T43-004).
pub(crate) const ERROR_BODY_CAP: usize = 64 * 1024;
/// The most of a server's error text kept in a `ProviderError` (characters).
pub(crate) const ERROR_TEXT_CAP: usize = 2_000;

/// `message` cut to [`ERROR_TEXT_CAP`] characters, marked when cut.
pub(crate) fn cut(message: String) -> String {
    match message.char_indices().nth(ERROR_TEXT_CAP) {
        Some((at, _)) => format!("{}… (cut)", &message[..at]),
        None => message,
    }
}

/// The body of an error response: at most [`ERROR_BODY_CAP`] bytes, and only what arrives
/// within `limit` (T43-004: a body that never ends must not hang the turn).
pub(crate) async fn error_body(mut response: reqwest::Response, limit: Duration) -> String {
    let mut body = Vec::new();
    let read = async {
        while body.len() < ERROR_BODY_CAP {
            match response.chunk().await {
                Ok(Some(chunk)) => body.extend_from_slice(&chunk),
                _ => break,
            }
        }
    };
    let _ = tokio::time::timeout(limit, read).await;
    body.truncate(ERROR_BODY_CAP);
    String::from_utf8_lossy(&body).into_owned()
}

/// The most of a model list that is read (FR2, `[P5]`): a larger answer is an error, never
/// held in memory.
pub const MODEL_LIST_CAP: usize = 2 * 1024 * 1024;

/// The body of a successful response, at most `cap` bytes; more is a `Decode` error.
pub(crate) async fn capped_body(
    mut response: reqwest::Response,
    cap: usize,
) -> Result<Vec<u8>, ProviderError> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(transport)? {
        if body.len() + chunk.len() > cap {
            return Err(ProviderError::Decode(format!(
                "the answer is larger than {} KiB",
                cap / 1024
            )));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// A request that failed before a status, with its causes (`invalid peer certificate`,
/// `connection refused`, `unsuccessful tunnel`): the set-up's check tells TLS, proxy and network
/// failures apart by them. The URL is never in the text.
pub(crate) fn transport(e: reqwest::Error) -> ProviderError {
    let e = e.without_url();
    let mut text = e.to_string();
    let mut cause = std::error::Error::source(&e);
    while let Some(next) = cause {
        text.push_str(": ");
        text.push_str(&next.to_string());
        cause = next.source();
    }
    ProviderError::Transport(text)
}

/// A redirect response as [`ProviderError::Redirected`] (scheme, host and port of its
/// `Location`, never its path or query); `None` for any other status.
pub(crate) fn redirected(response: &reqwest::Response) -> Option<ProviderError> {
    let status = response.status();
    if !status.is_redirection() {
        return None;
    }
    let target = response
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|l| response.url().join(l).ok())
        .map(|u| {
            let port = u.port().map(|p| format!(":{p}")).unwrap_or_default();
            format!("{}://{}{port}", u.scheme(), u.host_str().unwrap_or(""))
        })
        .unwrap_or_else(|| "an address it did not name".to_owned());
    Some(ProviderError::Redirected {
        status: status.as_u16(),
        target,
    })
}

/// `detail` / `message` / `error.message` / `title` from a JSON body, else the trimmed raw text.
fn error_message(body: &str) -> String {
    let json: Option<serde_json::Value> = serde_json::from_str(body).ok();
    json.as_ref()
        .and_then(|v| {
            ["/detail", "/message", "/error/message", "/title"]
                .iter()
                .find_map(|p| v.pointer(p)?.as_str())
        })
        .map(str::to_owned)
        .unwrap_or_else(|| body.trim().to_owned())
}

/// A 400: `UnsupportedParam` when it names what to leave out, so the caller retries without it.
pub(crate) fn bad_request(message: String) -> ProviderError {
    let names = match refused_thinking(&message) {
        Some(name) => vec![name.to_owned()],
        None => unsupported_params(&message),
    };
    if names.is_empty() {
        ProviderError::BadRequest { message }
    } else {
        ProviderError::UnsupportedParam { names, message }
    }
}

/// The form of `thinking` an Anthropic 400 refuses for the model, as `ChatRequest::without_param`
/// names it (T105-001). The texts are those of Anthropic's docs (thinking/turn-off/
/// troubleshooting, thinking-troubleshooting, extended-thinking/troubleshooting; 2026-12-27);
/// quotes are skipped, since Claude Code repeats the error as escaped JSON.
fn refused_thinking(message: &str) -> Option<&'static str> {
    let text: String = (message.chars())
        .filter(|c| !matches!(c, '"' | '\\'))
        .collect();
    [
        (
            "thinking.type.disabled is not supported",
            "thinking.type.disabled",
        ),
        // Sonnet 5.5's own answer, which offers `between_tools`.
        ("instead of {type: disabled}", "thinking.type.disabled"),
        (
            "thinking.type.enabled is not supported",
            "thinking.type.enabled",
        ),
        (
            "adaptive thinking is not supported",
            "thinking.type.adaptive",
        ),
    ]
    .into_iter()
    .find_map(|(said, name)| text.contains(said).then_some(name))
}

/// The backticked names after `Unsupported parameter` (NVIDIA: "Validation: Unsupported
/// parameter(s): `reasoning_budget`", measured on 5 models, providers.md §2.3).
fn unsupported_params(message: &str) -> Vec<String> {
    // Matches `Unsupported` and `unsupported` without lowercasing (byte offsets stay valid).
    let Some(at) = message.find("nsupported parameter") else {
        return Vec::new();
    };
    message[at..]
        .split('`')
        .skip(1)
        .step_by(2)
        .filter(|n| !n.is_empty())
        .map(str::to_owned)
        .collect()
}

// shortcut: no context-overflow 400 was observed live (nemotron.md §6), so match the usual
// vLLM/OpenAI phrasings; extend when a real NVIDIA body is captured.
fn is_context_overflow(message: &str) -> bool {
    let m = message.to_lowercase();
    [
        "context length",
        "context_length",
        "maximum context",
        "context window",
    ]
    .iter()
    .any(|p| m.contains(p))
}
