//! The security headers of the page (UI.md §3.3), in one place: `hae serve` sends them over HTTP and
//! the desktop app with its own files at `hae://app/` (DESKTOP-APP.md S5), so the two cannot drift.

/// The Content-Security-Policy: no inline script, no remote origin. `socket`: the port on
/// 127.0.0.1 of `hae serve`'s WebSocket; `None` in the app, whose page has no socket.
pub fn policy(socket: Option<u16>) -> String {
    let socket = socket.map_or_else(String::new, |port| format!(" ws://127.0.0.1:{port}"));
    format!(
        "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; \
         font-src 'self'; connect-src 'self'{socket}; base-uri 'none'; \
         form-action 'none'; frame-ancestors 'none'; require-trusted-types-for 'script'; \
         frame-src 'self'"
    )
}

/// The policy of the one document the page may frame, `/terminal-frame` (TERMINAL-PANE.md D10): the
/// terminal emulator makes `<style>` elements at run time, which the page's own policy refuses. It
/// is a second style policy and not a wall: a script of the same origin reaches the page.
pub const FRAME_POLICY: &str = "default-src 'none'; script-src 'self'; \
     style-src 'self' 'unsafe-inline'; font-src 'self'; connect-src 'none'; base-uri 'none'; \
     form-action 'none'; frame-ancestors 'self'; require-trusted-types-for 'script'";

/// `x-frame-options` of that one response, in place of the `DENY` of [`HEADERS`].
pub const FRAME_OPTIONS: &str = "SAMEORIGIN";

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
