//! The security headers of the page (UI.md §3.3), in one place: `hae serve` sends them over HTTP and
//! the desktop app with its own files at `hae://app/` (DESKTOP-APP.md S5), so the two cannot drift.

/// The Content-Security-Policy: no inline script, no remote origin. `socket`: the port on
/// 127.0.0.1 of `hae serve`'s WebSocket; `None` in the app, whose page has no socket.
pub fn policy(socket: Option<u16>) -> String {
    let socket = socket.map_or_else(String::new, |port| format!(" ws://127.0.0.1:{port}"));
    format!(
        "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; \
         font-src 'self'; connect-src 'self'{socket}; base-uri 'none'; \
         form-action 'none'; frame-ancestors 'none'; require-trusted-types-for 'script'"
    )
}

/// The other headers of every response, next to `content-security-policy` ([`policy`]).
pub const HEADERS: [(&str, &str); 6] = [
    ("x-frame-options", "DENY"),
    ("x-content-type-options", "nosniff"),
    ("referrer-policy", "no-referrer"),
    ("cross-origin-opener-policy", "same-origin"),
    ("cross-origin-resource-policy", "same-origin"),
    (
        "permissions-policy",
        "camera=(), microphone=(), geolocation=()",
    ),
];
