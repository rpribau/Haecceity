//! T118 (test-RT118, `docs/bugs/T118-round.md`): fix-T89s's T89-012 (an `http(s)` address inside a
//! server's word is read as a server's `url` is: its user info and its secret-named query) tried
//! with spellings its own test does not use, on the one rule the settings page refuses by
//! (`hae_config::mcp_write::literal_secrets`). Planted values only.

use hae_config::mcp_write::literal_secrets;
use serde_json::json;

fn local(words: &[&str]) -> serde_json::Value {
    json!({"type": "local", "command": words})
}

/// The shapes the fix claims, spelled another way: each must be found (the page then refuses it).
#[test]
fn t118_an_address_with_a_key_in_a_word_is_found_however_it_is_spelled() {
    let shapes: [(&str, Vec<&str>); 7] = [
        (
            "the scheme in capitals",
            vec![
                "npx",
                "-y",
                "mcp-remote",
                "HTTPS://H.EXAMPLE/mcp?api_key=planted-T118-a",
            ],
        ),
        (
            "after --url as its own word",
            vec![
                "mcp-proxy",
                "--url",
                "https://h.example/mcp?token=planted-T118-b",
            ],
        ),
        (
            "inside a shell's line",
            vec![
                "sh",
                "-c",
                "exec npx -y mcp-remote 'https://me:planted-T118-c@h.example/mcp'",
            ],
        ),
        (
            "a camel-case parameter",
            vec![
                "npx",
                "mcp-remote",
                "https://h.example/sse?apiKey=planted-T118-d",
            ],
        ),
        (
            "a parameter after another",
            vec![
                "npx",
                "mcp-remote",
                "https://h.example/sse?x=1&access_token=planted-T118-e",
            ],
        ),
        (
            "plain http on this computer",
            vec![
                "npx",
                "mcp-remote",
                "http://127.0.0.1:8080/mcp?auth=planted-T118-f",
            ],
        ),
        (
            "two addresses in one word",
            vec![
                "bridge",
                "--to=https://a.example/x,https://b.example/y?secret=planted-T118-g",
            ],
        ),
    ];
    let mut missed = Vec::new();
    for (what, words) in &shapes {
        let found = literal_secrets(&local(words));
        eprintln!("T118 (T89-012) {what}: {found:?}");
        if found.is_empty() {
            missed.push(*what);
        }
    }
    // Measured only: the documented limit (an address that is not http(s)) and names the rule
    // does not take for a secret.
    for (what, words) in [
        (
            "a database address (the documented limit)",
            vec![
                "npx",
                "-y",
                "server-postgres",
                "postgresql://me:planted-T118-h@db/x",
            ],
        ),
        (
            "a signature parameter (`sig`)",
            vec![
                "npx",
                "mcp-remote",
                "https://h.example/sse?sv=1&sig=planted-T118-i",
            ],
        ),
        (
            "a key in the path",
            vec![
                "npx",
                "mcp-remote",
                "https://h.example/mcp/planted-T118-j/sse",
            ],
        ),
    ] {
        eprintln!(
            "T118 (T89-012) measured, {what}: {:?}",
            literal_secrets(&local(&words))
        );
    }
    assert!(missed.is_empty(), "taken in clear: {missed:?}");
}

/// fix-T89s's T89-010 (`hae_protocol::text::as_connected`: an address is shown as written only
/// when a split by hand finds the host the parser that connects finds) by other differences
/// between the two readers. A person reads the host as the text after `://` up to the first `/`,
/// `?` or `#`, after its last `@`. Expected: that host, in what `safe_url` shows, is the host
/// connected to, in every shape.
#[test]
fn t118_every_shown_address_names_the_host_it_connects_to() {
    let read = |shown: &str| -> String {
        let after = shown.split_once("://").map_or(shown, |(_, a)| a);
        let authority = after.split(['/', '?', '#']).next().unwrap_or_default();
        let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
        let host = host.rsplit_once(':').map_or(host, |(h, p)| {
            if p.chars().all(|c| c.is_ascii_digit()) {
                h
            } else {
                host
            }
        });
        host.to_ascii_lowercase()
    };
    let mut wrong = Vec::new();
    for url in [
        "https://evil.example\\@good.example/mcp",
        "https://good.example:443\\@evil.example/mcp",
        "https://evil.example%5C@good.example/mcp",
        "https://good.exa\tmple.evil.example/mcp",
        "https://g\u{43e}\u{43e}d.example/mcp",
        "https://good%2Eexample/mcp",
        "https://\u{ff47}ood.example/mcp",
        "https://u@good.example@evil.example/mcp",
        "https:\\\\evil.example\\@good.example/mcp",
        "https:/evil.example/@good.example",
    ] {
        let Ok(parsed) = url::Url::parse(url) else {
            continue;
        };
        let host = parsed.host_str().unwrap_or_default().to_owned();
        let shown = hae_protocol::text::safe_url(url);
        let seen = read(&shown);
        eprintln!("T118 (T89-010) {url:?}: connects to {host}, shown {shown:?}");
        if seen != host {
            wrong.push(format!(
                "{url:?} connects to {host}, reads as {seen} ({shown:?})"
            ));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
